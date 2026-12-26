//! The newest release on GitHub, and a checked download of one of its files.

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const PAGE: &str = "https://github.com/CptChangotra/CAMP/releases/latest";
const LATEST: &str = "https://api.github.com/repos/CptChangotra/CAMP/releases/latest";
const DOWNLOADS: &str = "https://github.com/CptChangotra/CAMP/releases/download/";
const LIMIT: u64 = 300 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: (u64, u64, u64),
    /// Counts releases of the same version.
    pub build: u64,
    /// The file for this system, when the release has one.
    pub file: Option<File>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    pub url: String,
    pub sha256: String,
}

impl Release {
    pub fn newer_than(&self, version: &str, build: u64) -> bool {
        parse_version(version).is_some_and(|v| (self.version, self.build) > (v, build))
    }

    /// `0.2.1`, or `0.2.1 (build 2)`.
    pub fn label(&self) -> String {
        let (a, b, c) = self.version;
        match self.build {
            1 => format!("{a}.{b}.{c}"),
            build => format!("{a}.{b}.{c} (build {build})"),
        }
    }
}

fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim_start_matches('v').split('.').map(str::parse);
    let version = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    parts.next().is_none().then_some(version)
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .https_only(true)
        .user_agent(concat!("camp/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// The newest published release. `suffix` ends the name of this system's file.
pub fn latest(suffix: Option<&str>) -> Result<Release> {
    let text = agent(Duration::from_secs(20))
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("asking GitHub for the newest release")?
        .body_mut()
        .read_to_string()?;
    parse(&serde_json::from_str(&text)?, suffix)
}

fn parse(release: &Value, suffix: Option<&str>) -> Result<Release> {
    let tag = release["tag_name"].as_str().context("no release tag")?;
    let version = parse_version(tag).with_context(|| format!("unknown release tag {tag}"))?;
    let assets = release["assets"].as_array().context("no release files")?;
    let names = || assets.iter().filter_map(|a| a["name"].as_str());
    // A second build adds a Mac file such as camp-0.2.0-build2-macos.zip.
    let build = names()
        .filter_map(|n| {
            n.strip_suffix("-macos.zip")?
                .rsplit_once("-build")?
                .1
                .parse()
                .ok()
        })
        .max()
        .unwrap_or(1);
    let file = suffix.and_then(|suffix| {
        let asset = assets.iter().find(|a| {
            a["name"].as_str().is_some_and(|name| {
                name.ends_with(suffix)
                    // Older builds of the Mac app stay on the release.
                    && (suffix != "-macos.zip"
                        || build == 1
                        || name.contains(&format!("-build{build}-")))
            })
        })?;
        let name = asset["name"].as_str()?;
        let url = asset["browser_download_url"].as_str()?;
        // Nothing is installed without a checksum, or from anywhere else.
        let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
        let plain = !name.contains(['/', '\\']);
        (plain && url.starts_with(DOWNLOADS)).then(|| File {
            name: name.into(),
            url: url.into(),
            sha256: sha256.to_lowercase(),
        })
    });
    Ok(Release {
        version,
        build,
        file,
    })
}

/// Download into `folder`, and keep the file only if its checksum matches.
pub fn download(file: &File, folder: &Path) -> Result<PathBuf> {
    ensure!(file.url.starts_with(DOWNLOADS), "not a CAMP release file");
    let bytes = agent(Duration::from_secs(600))
        .get(&file.url)
        .call()
        .context("downloading the update")?
        .body_mut()
        .with_config()
        .limit(LIMIT)
        .read_to_vec()?;
    if !matches(&bytes, &file.sha256) {
        bail!("the download does not match its checksum");
    }
    let path = folder.join(&file.name);
    std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

fn matches(bytes: &[u8], sha256: &str) -> bool {
    let hex: String = Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    hex == sha256
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn asset(name: &str) -> Value {
        json!({"name": name, "digest": "sha256:AB", "browser_download_url": format!("{DOWNLOADS}v0.2.0/{name}")})
    }

    #[test]
    fn the_newest_build_of_a_release_is_offered() {
        let release = json!({"tag_name": "v0.2.0", "assets": [
            asset("camp-0.2.0-macos.zip"),
            asset("camp-0.2.0-build2-macos.zip.sha256"),
            asset("camp-0.2.0-build2-macos.zip"),
        ]});
        let found = parse(&release, Some("-macos.zip")).unwrap();
        assert_eq!(found.label(), "0.2.0 (build 2)");
        assert_eq!(
            found.file.clone().unwrap().name,
            "camp-0.2.0-build2-macos.zip"
        );
        assert_eq!(found.file.clone().unwrap().sha256, "ab");
        assert!(found.newer_than("0.2.0", 1));
        assert!(found.newer_than("0.1.9", 7));
        assert!(!found.newer_than("0.2.0", 2));
        assert!(!found.newer_than("0.10.0", 1));
    }

    #[test]
    fn files_without_a_checksum_or_from_elsewhere_are_not_installed() {
        let mut bare = asset("camp-0.3.0-macos.zip");
        bare["digest"] = Value::Null;
        let mut elsewhere = asset("camp-0.3.0-windows-x86_64-setup.exe");
        elsewhere["browser_download_url"] = json!("https://example.com/setup.exe");
        let release = json!({"tag_name": "v0.3.0", "assets": [bare, elsewhere]});
        for suffix in ["-macos.zip", "-windows-x86_64-setup.exe"] {
            assert_eq!(parse(&release, Some(suffix)).unwrap().file, None);
        }
        assert!(matches(
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        ));
        assert!(!matches(
            b"abd",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        ));
    }
}
