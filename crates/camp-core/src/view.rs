//! Wording shared by the app and the CLI.

use crate::config::Resets;
use crate::record::{Limit, ProviderRecord, Session, SessionState};
use chrono::{DateTime, Duration, TimeZone, Utc};

pub fn duration(d: Duration) -> String {
    let minutes = d.num_minutes().max(0);
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, 0) => "<1m".into(),
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// `5h`, `7d`, or `7d C&G` for a window that covers only some models.
pub fn short_window(limit: &Limit) -> String {
    let window = match limit.key.split(':').next() {
        Some("session") => "5h",
        Some("weekly") => "7d",
        Some("monthly") => "30d",
        _ => &limit.title,
    };
    match &limit.scope {
        Some(scope) => {
            let initials: String = scope
                .split_whitespace()
                .filter_map(|word| word.chars().next())
                .collect();
            format!("{window} {initials}")
        }
        None => window.to_owned(),
    }
}

/// When a limit resets, as the user prefers to read it.
pub fn resets(at: DateTime<Utc>, now: DateTime<Utc>, style: Resets) -> String {
    match style {
        Resets::In => duration(at - now),
        Resets::At => clock(at, now, &chrono::Local),
    }
}

fn clock<Z: TimeZone>(at: DateTime<Utc>, now: DateTime<Utc>, zone: &Z) -> String
where
    Z::Offset: std::fmt::Display,
{
    // Vendors report reset times a second either side of the minute.
    let at = (at + Duration::seconds(30)).with_timezone(zone);
    let days = (at.date_naive() - now.with_timezone(zone).date_naive()).num_days();
    let format = match days {
        ..=0 => "%H:%M",
        // A week on, the weekday alone would mean today.
        1..=6 => "%a %H:%M",
        _ => "%-d %b",
    };
    at.format(format).to_string()
}

pub fn ago(at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    match at.map(|at| now - at) {
        None => String::new(),
        Some(d) if d.num_seconds() < 60 => "now".into(),
        Some(d) if d.num_hours() < 1 => format!("{}m", d.num_minutes()),
        Some(d) if d.num_days() < 1 => format!("{}h", d.num_hours()),
        Some(d) => format!("{}d", d.num_days()),
    }
}

pub fn state(session: &Session) -> &'static str {
    match session.state {
        SessionState::NeedsYou => "needs you",
        SessionState::Working => "working",
        SessionState::Done => "✓",
        SessionState::Idle => "idle",
        SessionState::Unknown => "recent",
        SessionState::Ended => "ended",
    }
}

/// The note beside a provider: a free reset, or how old its numbers are.
pub fn note(record: &ProviderRecord, now: DateTime<Utc>) -> String {
    if let Some(credits) = record.reset_credits.as_ref().filter(|c| c.available > 0) {
        let plural = if credits.available == 1 { "" } else { "s" };
        return format!("{} free reset{plural}", credits.available);
    }
    match record.limits_fetched_at {
        Some(at) if record.limits_stale || now - at > Duration::minutes(20) => {
            format!("{} old", duration(now - at))
        }
        _ => String::new(),
    }
}

/// The weekly window that covers every model, or for a provider without one
/// its longest.
fn weekly(record: &ProviderRecord) -> Option<f64> {
    let general = || record.limits.iter().filter(|l| l.scope.is_none());
    general()
        .find(|l| l.key == "weekly")
        .or_else(|| general().find(|l| l.key == "monthly"))
        .or_else(|| general().next_back())
        .map(|l| l.used)
}

/// What the tray gauge shows, and whether as a number too.
pub fn menu_bar(
    choice: &str,
    records: &[ProviderRecord],
    now: DateTime<Utc>,
) -> (Option<f64>, bool) {
    let used = match choice {
        "closest" | "icon" => tightest(records, now),
        "average" => {
            // Only true weekly limits; a monthly one would skew the average.
            let all: Vec<_> = records
                .iter()
                .filter(|r| {
                    r.limits
                        .iter()
                        .any(|l| l.key == "weekly" && l.scope.is_none())
                })
                .filter_map(weekly)
                .collect();
            (!all.is_empty()).then(|| all.iter().sum::<f64>() / all.len() as f64)
        }
        id => records.iter().find(|r| r.id == id).and_then(weekly),
    };
    (used, choice != "icon")
}

/// Highest usage among windows that cover every model. A window that is spent
/// for days to come would hide all the others, so it only counts when alone.
pub fn tightest(records: &[ProviderRecord], now: DateTime<Utc>) -> Option<f64> {
    let limits: Vec<_> = records
        .iter()
        .filter(|r| r.in_use)
        .flat_map(|r| r.limits.iter().filter(|l| l.scope.is_none()))
        .collect();
    let spent = |l: &&&crate::record::Limit| {
        l.used >= 0.995 && l.resets_at.is_some_and(|at| at - now > Duration::days(1))
    };
    let highest = |used: &mut dyn Iterator<Item = f64>| used.max_by(f64::total_cmp);
    highest(&mut limits.iter().filter(|l| !spent(l)).map(|l| l.used))
        .or_else(|| highest(&mut limits.iter().map(|l| l.used)))
}

pub fn summary(sessions: &[Session]) -> String {
    let count = |state| sessions.iter().filter(|s| s.state == state).count();
    let parts: Vec<String> = [
        (count(SessionState::NeedsYou), "needs you", "need you"),
        (count(SessionState::Working), "working", "working"),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
    .collect();
    if parts.is_empty() {
        "All quiet".into()
    } else {
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::Source;

    #[test]
    fn reset_times_name_the_day_only_when_needed() {
        let zone = chrono::FixedOffset::east_opt(3600).unwrap();
        let time = |t: &str| t.parse::<DateTime<Utc>>().unwrap();
        let now = time("2026-12-25T19:00:00Z");
        let read = |t| clock(time(t), now, &zone);
        assert_eq!(read("2026-12-25T21:29:59Z"), "22:30");
        // Already tomorrow in this time zone.
        assert_eq!(read("2026-12-25T23:30:00Z"), "Sat 00:30");
        assert_eq!(read("2027-01-01T00:00:00Z"), "1 Jan");
    }

    #[test]
    fn durations_read_naturally() {
        let text = |m| duration(Duration::minutes(m));
        assert_eq!(
            [text(0), text(5), text(130), text(1440), text(6060)],
            ["<1m", "5m", "2h 10m", "1d", "4d 5h"]
        );
    }

    #[test]
    fn the_menu_bar_number_follows_the_choice() {
        let record = |id: &str, limits: &[(&str, f64)]| {
            let mut record = ProviderRecord::new(id, id, Source::Api, Utc::now());
            record.in_use = true;
            record.limits = limits
                .iter()
                .map(|(key, used)| Limit {
                    key: (*key).into(),
                    title: String::new(),
                    scope: None,
                    used: *used,
                    resets_at: None,
                })
                .collect();
            record
        };
        let records = [
            record("claude", &[("session", 0.9), ("weekly", 0.6)]),
            record("codex", &[("weekly", 0.4)]),
            record("copilot", &[("monthly", 0.7)]),
        ];
        let show = |choice| menu_bar(choice, &records, Utc::now());
        assert_eq!(show("closest"), (Some(0.9), true));
        assert_eq!(show("icon"), (Some(0.9), false));
        assert_eq!(show("average"), (Some(0.5), true));
        assert_eq!(show("claude"), (Some(0.6), true));
        assert_eq!(show("copilot"), (Some(0.7), true));
        assert_eq!(show("agy"), (None, true));
    }
}
