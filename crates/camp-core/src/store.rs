//! Files CAMP owns: one JSON record per provider, replaced atomically.

use crate::record::{ProviderRecord, SCHEMA_VERSION};
use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

/// Held for as long as this process is the one that polls and notifies.
pub struct PollLock(#[allow(dead_code)] File);

impl Store {
    pub fn open_default() -> Result<Self> {
        Self::open(crate::config::state_dir()?)
    }

    pub fn open(root: PathBuf) -> Result<Self> {
        for dir in ["records", "inbox"] {
            fs::create_dir_all(root.join(dir))
                .with_context(|| format!("creating {}", root.display()))?;
        }
        Ok(Self { root })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub fn record(&self, id: &str) -> Option<ProviderRecord> {
        let record: ProviderRecord =
            read_json(&self.root.join("records").join(format!("{id}.json")))?;
        (record.schema_version == SCHEMA_VERSION).then_some(record)
    }

    pub fn save_record(&self, record: &ProviderRecord) -> Result<()> {
        write_json(
            &self
                .root
                .join("records")
                .join(format!("{}.json", record.id)),
            record,
        )
    }

    pub fn inbox(&self, name: &str) -> PathBuf {
        self.root.join("inbox").join(name)
    }

    /// `None` when another CAMP process is already polling.
    pub fn try_lock(&self) -> Option<PollLock> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("poll.lock"))
            .ok()?;
        file.try_lock().ok()?;
        Some(PollLock(file))
    }
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    // Follow a symlinked settings file rather than replacing the link.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().context("path has no parent")?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(
        ".camp-{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> Result<()> {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        if let Ok(meta) = fs::metadata(&path) {
            file.set_permissions(meta.permissions())?;
        }
        file.sync_all()?;
        fs::rename(&temp, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.with_context(|| format!("writing {}", path.display()))
}
