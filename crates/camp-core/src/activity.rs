//! Whether a tool has been at work, told by the times on its own files; nothing
//! in them is read. Asking a tool anything means starting it, which costs far
//! more battery than looking, so CAMP looks first and asks when something moved.

use crate::config;
use crate::setup;
use crate::store::Store;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Changes whenever one of the tool's files does, comes or goes. `None` when it
/// keeps nothing where CAMP looks.
pub fn mark(store: &Store, id: &str) -> Option<u64> {
    let (home, needed, files): (PathBuf, &str, &[&str]) = match id {
        "claude" => (
            setup::claude_dir().ok()?,
            "sessions",
            &["sessions/*.json", "jobs/*/state.json"],
        ),
        "codex" => (
            setup::codex_dir().ok()?,
            "",
            &[
                "session_index.jsonl",
                "history.jsonl",
                "state_*.sqlite-wal",
                // Year, month and day: only the latest of each.
                "sessions/>/>/>/*",
            ],
        ),
        "copilot" => (
            setup::copilot_dir().ok()?,
            "",
            &["session-state/*/events.jsonl", "session-store.db*"],
        ),
        "agy" => (
            config::home().ok()?.join(".gemini/antigravity-cli"),
            "",
            &["history.jsonl", "conversations/*"],
        ),
        "opencode" => (
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .or_else(|| Some(config::home().ok()?.join(".local/share")))?
                .join("opencode"),
            "",
            &["opencode*.db", "opencode*.db-wal"],
        ),
        _ => return None,
    };
    if !home.join(needed).is_dir() {
        return None;
    }
    let mut found = Vec::new();
    for pattern in files {
        let parts: Vec<_> = pattern.split('/').collect();
        collect(&home, &parts, &mut found);
    }
    // What the tool's hooks told CAMP.
    collect(&store.inbox(&format!("{id}-sessions")), &["*"], &mut found);
    Some(hash(found))
}

fn hash(mut files: Vec<(PathBuf, SystemTime)>) -> u64 {
    files.sort();
    let mut hash = DefaultHasher::new();
    files.hash(&mut hash);
    hash.finish()
}

/// Files under `dir` matching the parts of a path. A part is a name, a name with
/// one `*` in it, or `>` for the last folder by name.
fn collect(dir: &Path, parts: &[&str], found: &mut Vec<(PathBuf, SystemTime)>) {
    let Some((part, rest)) = parts.split_first() else {
        return;
    };
    let mut visit = |path: PathBuf| {
        if !rest.is_empty() {
            collect(&path, rest, found);
        } else if let Ok(meta) = path.metadata()
            && meta.is_file()
            && let Ok(at) = meta.modified()
        {
            found.push((path, at));
        }
    };
    let names = || {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.file_name())
    };
    if *part == ">" {
        if let Some(last) = names().max() {
            visit(dir.join(last));
        }
    } else if let Some((start, end)) = part.split_once('*') {
        for name in names() {
            let text = name.to_string_lossy();
            if text.len() >= start.len() + end.len()
                && text.starts_with(start)
                && text.ends_with(end)
            {
                visit(dir.join(name));
            }
        }
    } else {
        visit(dir.join(part));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_comes_changes_or_goes_moves_the_mark() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        };
        let look = |pattern: &str| {
            let mut found = Vec::new();
            let parts: Vec<_> = pattern.split('/').collect();
            collect(dir.path(), &parts, &mut found);
            found
        };
        let empty = hash(look("s/*.json"));
        let file = write("s/1.json", "a");
        write("s/1.key", "ignored");
        let one = hash(look("s/*.json"));
        assert_ne!(one, empty);
        assert_eq!(look("s/*.json").len(), 1);

        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_ne!(hash(look("s/*.json")), one);
        std::fs::remove_file(file).unwrap();
        assert_eq!(hash(look("s/*.json")), empty);

        write("d/2025/12/31/old", "");
        write("d/2026/01/02/new", "");
        let latest = look("d/>/>/>/*");
        assert_eq!(latest.len(), 1);
        assert!(latest[0].0.ends_with("2026/01/02/new"));
    }
}
