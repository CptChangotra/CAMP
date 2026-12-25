//! How much room there is, and the robot that lives in what is left over.

use camp_core::record::{Session, SessionState};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub width: usize,
    pub height: usize,
}

impl Screen {
    /// None when the output is a pipe or a file, which has no size.
    pub fn find() -> Option<Self> {
        if let Some((width, height)) = terminal_size::terminal_size() {
            return Some(Self {
                width: width.0.into(),
                height: height.0.into(),
            });
        }
        let env = |name| std::env::var(name).ok()?.parse().ok();
        Some(Self {
            width: env("COLUMNS")?,
            height: env("LINES").unwrap_or(usize::MAX),
        })
    }
}

/// CAMP's icon in five lines. It looks up when an agent needs you, and sleeps
/// when none is working.
pub fn robot(sessions: &[Session], speaks: bool) -> Vec<String> {
    let any = |state| sessions.iter().any(|s| s.state == state);
    let (art, words) = if any(SessionState::NeedsYou) {
        (
            include_str!("../../../assets/robots/alert.txt"),
            "BOSS! I NEED YOU!",
        )
    } else if any(SessionState::Working) {
        (
            include_str!("../../../assets/robots/working.txt"),
            "Working...",
        )
    } else if any(SessionState::Done) {
        (include_str!("../../../assets/robots/happy.txt"), "✓")
    } else {
        (
            include_str!("../../../assets/robots/asleep.txt"),
            "Just chilling haha!",
        )
    };
    let mut art: Vec<_> = art.lines().map(str::to_owned).collect();
    if speaks {
        // Level with the eyes.
        art[2] += &format!("  {words}");
    }
    art
}

/// Put `art` in the middle of the space right of `text`, up to `width`. Where
/// it does not fit, `text` comes back alone.
pub fn beside(text: &str, art: &[impl AsRef<str>], width: usize) -> String {
    let columns = |line: &str| line.chars().count();
    let left = text.lines().map(columns).max().unwrap_or(0);
    let art_width = art.iter().map(|l| columns(l.as_ref())).max().unwrap_or(0);
    let Some(spare) = width.checked_sub(left + art_width).filter(|s| *s >= 3) else {
        return text.to_owned();
    };
    let start = left + spare.div_ceil(2);
    let lines: Vec<_> = text.lines().collect();
    let mut out = String::new();
    for i in 0..lines.len().max(art.len()) {
        let line = lines.get(i).copied().unwrap_or_default();
        let art = art.get(i).map_or("", |a| a.as_ref().trim_end());
        let gap = if art.is_empty() {
            0
        } else {
            start - columns(line)
        };
        out += &format!("{line}{}{art}\n", " ".repeat(gap));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_stands_in_the_free_space_or_not_at_all() {
        assert_eq!(
            beside("ab\nc\n", &["x", "y", "z"], 9),
            "ab   x\nc    y\n     z\n"
        );
        assert_eq!(beside("ab\n", &["x"], 5), "ab\n");
    }
}
