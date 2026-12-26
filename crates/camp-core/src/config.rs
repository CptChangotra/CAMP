use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// How reset times read, in the app and in the terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Resets {
    /// The time left: `2h 10m`.
    #[default]
    In,
    /// The local time: `14:30`, `Mon 09:00`.
    At,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    /// Usage percentages to warn at.
    pub caps: Vec<u8>,
    pub notify_caps: bool,
    pub notify_resets: bool,
    pub notify_gifts: bool,
    pub notify_needs_you: bool,
    pub notify_done: bool,
    /// Sound names from the app's list, or `none`.
    pub limit_sound: String,
    pub reset_sound: String,
    pub needs_you_sound: String,
    pub done_sound: String,
    /// Confetti over the screen on a reset, a robot by the tray when an agent waits.
    /// Unset, confetti plays unless the system asks for less motion or is Windows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confetti: Option<bool>,
    pub exclamation: bool,
    /// Local hours, e.g. `[22, 8]`.
    pub quiet_hours: Option<[u8; 2]>,
    pub refresh_minutes: u32,
    pub disabled: Vec<String>,
    /// The number beside the tray icon: `closest`, `icon` for none, `average`
    /// for all weekly limits together, or a provider id for its weekly limit.
    pub menu_bar: String,
    /// Write the percentage beside the gauge.
    pub menu_bar_percent: bool,
    pub resets: Resets,
    /// Provider ids in the user's order; the rest follow in CAMP's.
    pub order: Vec<String>,
    /// Caps for `provider` or `provider.window`, e.g. `"codex.weekly" = [60, 90]`.
    pub provider_caps: BTreeMap<String, Vec<u8>>,
    /// An OpenCode Go key is in the keychain.
    pub opencode_go: bool,
    /// Ask GitHub for a newer release a few times a day.
    pub check_updates: bool,
    /// Install it too, where CAMP can replace itself.
    pub auto_update: bool,
    /// Paths to CLIs CAMP cannot find by itself.
    pub paths: BTreeMap<String, PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            caps: vec![80, 95],
            notify_caps: true,
            notify_resets: true,
            notify_gifts: true,
            notify_needs_you: true,
            notify_done: true,
            limit_sound: "dusk".into(),
            reset_sound: "sunrise".into(),
            needs_you_sound: "nudge".into(),
            done_sound: "chime".into(),
            confetti: None,
            exclamation: true,
            quiet_hours: None,
            refresh_minutes: 15,
            disabled: Vec::new(),
            menu_bar: "closest".into(),
            menu_bar_percent: true,
            resets: Resets::In,
            order: Vec::new(),
            provider_caps: BTreeMap::new(),
            opencode_go: false,
            check_updates: true,
            auto_update: true,
            paths: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        Ok(config_dir()?.join("config.toml"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                toml::from_str(&text).with_context(|| format!("reading {}", path.display()))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        crate::store::write_atomic(&Self::path()?, toml::to_string_pretty(self)?.as_bytes())
    }

    /// Enabled providers in the order the user put them.
    pub fn providers(&self) -> Vec<&'static str> {
        let mut ids: Vec<_> = crate::providers::ALL
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| self.enabled(id))
            .collect();
        ids.sort_by_key(|id| {
            self.order
                .iter()
                .position(|o| o == id)
                .unwrap_or(usize::MAX)
        });
        ids
    }

    /// Put `id` where `target` is now, moving the others along.
    pub fn move_provider(&mut self, id: &str, target: &str) {
        let mut order = self.providers();
        let at = |id: &str, order: &[&str]| order.iter().position(|o| *o == id);
        if let (Some(from), Some(to)) = (at(id, &order), at(target, &order)) {
            let moved = order.remove(from);
            order.insert(to, moved);
            self.order = order.into_iter().map(str::to_owned).collect();
        }
    }

    pub fn enabled(&self, id: &str) -> bool {
        !self.disabled.iter().any(|d| d == id)
    }

    /// The most specific caps for a window, as fractions, ascending.
    pub fn caps_for(&self, provider: &str, window: &str) -> Vec<f64> {
        let caps = self
            .provider_caps
            .get(&format!("{provider}.{window}"))
            .or_else(|| self.provider_caps.get(provider))
            .unwrap_or(&self.caps);
        let mut caps: Vec<u8> = caps
            .iter()
            .copied()
            .filter(|c| (1..=100).contains(c))
            .collect();
        caps.sort_unstable();
        caps.dedup();
        caps.into_iter().map(|c| f64::from(c) / 100.0).collect()
    }

    pub fn is_quiet(&self, hour: u8) -> bool {
        match self.quiet_hours {
            Some([from, to]) if from <= to => (from..to).contains(&hour),
            Some([from, to]) => hour >= from || hour < to,
            None => false,
        }
    }
}

pub fn home() -> Result<PathBuf> {
    std::env::home_dir().context("no home directory")
}

fn base(override_var: &str, mac: &str, windows: &str, xdg: &str, unix: &str) -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(override_var) {
        return Ok(dir.into());
    }
    if cfg!(target_os = "macos") {
        return Ok(home()?.join(mac));
    }
    if cfg!(windows) {
        let dir = std::env::var_os(windows).context("no application data directory")?;
        return Ok(PathBuf::from(dir).join("CAMP"));
    }
    match std::env::var_os(xdg)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        Some(dir) => Ok(dir.join("camp")),
        None => Ok(home()?.join(unix)),
    }
}

pub fn state_dir() -> Result<PathBuf> {
    base(
        "CAMP_STATE_DIR",
        "Library/Application Support/CAMP",
        "LOCALAPPDATA",
        "XDG_STATE_HOME",
        ".local/state/camp",
    )
}

pub fn config_dir() -> Result<PathBuf> {
    base(
        "CAMP_CONFIG_DIR",
        ".config/camp",
        "APPDATA",
        "XDG_CONFIG_HOME",
        ".config/camp",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_move_both_ways_and_new_ones_come_last() {
        let mut config = Config::default();
        config.move_provider("agy", "claude");
        assert_eq!(config.providers()[..2], ["agy", "claude"]);
        config.move_provider("agy", "codex");
        assert_eq!(config.providers()[..3], ["claude", "codex", "agy"]);
        config.order = vec!["codex".into()];
        config.disabled = vec!["claude".into()];
        assert_eq!(config.providers()[..2], ["codex", "copilot"]);
    }
}
