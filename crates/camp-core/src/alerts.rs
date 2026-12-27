//! When to notify. Pure rules over records, so a fake clock can test them.

use crate::config::Config;
use crate::record::{ProviderRecord, Session, SessionState};
use crate::view::duration;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const EARLY_DROP: f64 = 0.10;
/// Shown as 100%, and always worth telling, whatever the caps are.
const USED_UP: f64 = 0.995;
/// Shorter work than this finishes while you are still looking.
const WORTH_TELLING: Duration = Duration::seconds(30);
/// How long a finished session keeps its tick.
const TICK: Duration = Duration::minutes(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Something runs out: a limit, or a free reset about to lapse.
    Limit,
    /// Quota came back.
    Reset,
    /// An agent waits for the user.
    NeedsYou,
    /// An agent finished its work.
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    /// The id of the agent it is about.
    pub provider: String,
    pub kind: Kind,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertState {
    windows: BTreeMap<String, Window>,
    credits: BTreeMap<String, Credits>,
    waiting: BTreeMap<String, Waiting>,
    working: BTreeMap<String, Working>,
    finished: BTreeMap<String, DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Working {
    since: DateTime<Utc>,
    /// It asked for the user since, who therefore knows how it went.
    asked: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Window {
    resets_at: Option<DateTime<Utc>>,
    /// Highest usage confirmed in this cycle.
    high: f64,
    /// Highest cap already announced in this cycle.
    announced: Option<f64>,
    /// A drop seen once, and the check that saw it.
    drop_seen: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Credits {
    available: u32,
    expiry_announced: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Waiting {
    since: DateTime<Utc>,
    announced: bool,
}

impl AlertState {
    pub fn limits(
        &mut self,
        record: &ProviderRecord,
        config: &Config,
        now: DateTime<Utc>,
    ) -> Vec<Alert> {
        let mut alerts = Vec::new();
        let account = record.account.as_deref().unwrap_or("-");
        for limit in &record.limits {
            let key = format!("{}|{account}|{}", record.id, limit.key);
            let name = match &limit.scope {
                Some(scope) => format!("{} {} ({scope})", record.name, limit.title.to_lowercase()),
                None => format!("{} {}", record.name, limit.title.to_lowercase()),
            };

            // A scheduled reset needs only the clock, not a successful check.
            if let Some(window) = self.windows.get(&key)
                && let Some(at) = window.resets_at.filter(|at| *at <= now)
            {
                if window.announced.is_some()
                    && config.notify_resets
                    && now - at < Duration::hours(6)
                {
                    alerts.push(Alert {
                        provider: record.id.clone(),
                        kind: Kind::Reset,
                        title: format!("{name} limit reset"),
                        body: "Your quota is fresh again.".into(),
                    });
                }
                self.windows.remove(&key);
            }

            let Some(fetched) = record.limits_fetched_at.filter(|_| !record.limits_stale) else {
                continue;
            };
            if limit.resets_at.is_some_and(|at| at <= now) {
                continue;
            }
            let window = self.windows.entry(key).or_insert(Window {
                resets_at: limit.resets_at,
                high: limit.used,
                announced: None,
                drop_seen: None,
            });

            if limit.used <= window.high - EARLY_DROP {
                match window.drop_seen {
                    Some(seen) if seen != fetched => {
                        if config.notify_gifts {
                            alerts.push(Alert {
                                provider: record.id.clone(),
                                kind: Kind::Reset,
                                title: format!("{name} reset early"),
                                body: format!(
                                    "Usage fell from {} to {} ahead of schedule.",
                                    pct(window.high),
                                    pct(limit.used)
                                ),
                            });
                        }
                        *window = Window {
                            resets_at: limit.resets_at,
                            high: limit.used,
                            announced: None,
                            drop_seen: None,
                        };
                    }
                    Some(_) => continue,
                    None => {
                        window.drop_seen = Some(fetched);
                        continue;
                    }
                }
            } else {
                window.drop_seen = None;
                window.high = window.high.max(limit.used);
                window.resets_at = limit.resets_at.or(window.resets_at);
            }

            let crossed = config
                .caps_for(&record.id, &limit.key)
                .into_iter()
                .filter(|cap| *cap < USED_UP)
                .chain([USED_UP])
                .rfind(|cap| limit.used >= *cap - 1e-9);
            if let Some(cap) =
                crossed.filter(|cap| window.announced.is_none_or(|a| *cap > a + 1e-9))
            {
                window.announced = Some(cap);
                if config.notify_caps {
                    let body = match limit.resets_at {
                        Some(at) => format!("Resets in {}.", duration(at - now)),
                        None => "No reset time was given.".into(),
                    };
                    alerts.push(Alert {
                        provider: record.id.clone(),
                        kind: Kind::Limit,
                        title: if cap >= USED_UP {
                            format!("{name} limit used up")
                        } else {
                            format!("{name} limit at {}", pct(limit.used))
                        },
                        body,
                    });
                }
            }
        }
        self.credits(record, account, config, now, &mut alerts);
        alerts
    }

    fn credits(
        &mut self,
        record: &ProviderRecord,
        account: &str,
        config: &Config,
        now: DateTime<Utc>,
        alerts: &mut Vec<Alert>,
    ) {
        let Some(credits) = record
            .reset_credits
            .as_ref()
            .filter(|_| !record.limits_stale)
        else {
            return;
        };
        let known = self
            .credits
            .entry(format!("{}|{account}", record.id))
            .or_default();
        if credits.available > known.available && config.notify_gifts {
            alerts.push(Alert {
                provider: record.id.clone(),
                kind: Kind::Reset,
                title: format!("{}: free reset received", record.name),
                body: format!("You have {} to use whenever you like.", credits.available),
            });
        }
        known.available = credits.available;
        if let Some(at) = credits
            .next_expires_at
            .filter(|at| credits.available > 0 && *at > now && *at - now < Duration::days(3))
            && known.expiry_announced != Some(at)
        {
            known.expiry_announced = Some(at);
            if config.notify_gifts {
                alerts.push(Alert {
                    provider: record.id.clone(),
                    kind: Kind::Limit,
                    title: format!("{}: free reset expires soon", record.name),
                    body: format!("Use it within {}.", duration(at - now)),
                });
            }
        }
    }

    /// Someone at the keyboard answers quickly; only a wait that lasts is news.
    pub fn sessions(
        &mut self,
        sessions: &[Session],
        config: &Config,
        now: DateTime<Utc>,
    ) -> Vec<Alert> {
        let mut alerts = self.done(sessions, config, now);
        self.waiting.retain(|id, _| {
            sessions
                .iter()
                .any(|s| s.id == *id && s.state == SessionState::NeedsYou)
        });
        for session in sessions
            .iter()
            .filter(|s| s.state == SessionState::NeedsYou)
        {
            let waiting = self.waiting.entry(session.id.clone()).or_insert(Waiting {
                since: now,
                announced: false,
            });
            if waiting.announced || now - waiting.since < Duration::seconds(20) {
                continue;
            }
            waiting.announced = true;
            if config.notify_needs_you {
                let project = session.project.as_deref().unwrap_or("An agent");
                alerts.push(Alert {
                    provider: session.harness.clone(),
                    kind: Kind::NeedsYou,
                    title: format!("{project} needs you"),
                    body: format!(
                        "{} is waiting: {}.",
                        crate::providers::name(&session.harness),
                        session.waiting_for.as_deref().unwrap_or("your input")
                    ),
                });
            }
        }
        alerts
    }
}

impl AlertState {
    /// Done is the step from working to idle; idle alone says nothing.
    fn done(&mut self, sessions: &[Session], config: &Config, now: DateTime<Utc>) -> Vec<Alert> {
        let mut alerts = Vec::new();
        self.finished.retain(|_, at| now - *at < TICK);
        self.working
            .retain(|id, _| sessions.iter().any(|s| s.id == *id));
        for session in sessions {
            let id = &session.id;
            match session.state {
                SessionState::Working => {
                    self.finished.remove(id);
                    let working = self.working.entry(id.clone()).or_insert(Working {
                        since: now,
                        asked: false,
                    });
                    working.asked = false;
                }
                SessionState::NeedsYou => {
                    self.finished.remove(id);
                    if let Some(working) = self.working.get_mut(id) {
                        working.asked = true;
                    }
                }
                SessionState::Idle | SessionState::Done => {
                    let Some(working) = self.working.remove(id) else {
                        continue;
                    };
                    if working.asked || now - working.since < WORTH_TELLING {
                        continue;
                    }
                    self.finished.insert(id.clone(), now);
                    if config.notify_done {
                        let project = session.project.as_deref().unwrap_or("An agent");
                        alerts.push(Alert {
                            provider: session.harness.clone(),
                            kind: Kind::Done,
                            title: format!("✓ {project}"),
                            body: format!("{} finished.", crate::providers::name(&session.harness)),
                        });
                    }
                }
                SessionState::Unknown | SessionState::Ended => {
                    self.working.remove(id);
                }
            }
        }
        alerts
    }

    /// Give recently finished sessions their tick.
    pub fn mark_done(&self, sessions: &mut [Session], now: DateTime<Utc>) {
        for session in sessions {
            if session.state == SessionState::Idle
                && self
                    .finished
                    .get(&session.id)
                    .is_some_and(|at| now - *at < TICK)
            {
                session.state = SessionState::Done;
            }
        }
    }
}

fn pct(used: f64) -> String {
    format!("{}%", (used * 100.0).round())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Limit, ResetCredits, Source};

    struct Sim {
        state: AlertState,
        now: DateTime<Utc>,
        config: Config,
    }

    impl Sim {
        fn new() -> Self {
            Self {
                state: AlertState::default(),
                now: Utc::now(),
                config: Config::default(),
            }
        }

        fn record(&self, used: f64, resets_at: DateTime<Utc>) -> ProviderRecord {
            let mut r = ProviderRecord::new("codex", "Codex", Source::Cli, self.now);
            r.limits_fetched_at = Some(self.now);
            r.limits.push(Limit {
                key: "session".into(),
                title: "Session".into(),
                scope: None,
                used,
                resets_at: Some(resets_at),
            });
            r
        }

        fn see(&mut self, used: f64, resets_at: DateTime<Utc>) -> Vec<String> {
            self.now += Duration::minutes(1);
            let mut r = self.record(used, resets_at);
            r.roll_over(self.now);
            // Restarting must not repeat anything.
            self.state =
                serde_json::from_str(&serde_json::to_string(&self.state).unwrap()).unwrap();
            self.state
                .limits(&r, &self.config, self.now)
                .into_iter()
                .map(|a| a.title)
                .collect()
        }
    }

    #[test]
    fn each_cap_once_per_cycle_and_then_the_reset() {
        let mut s = Sim::new();
        let reset = s.now + Duration::minutes(10);
        assert!(s.see(0.5, reset).is_empty());
        assert_eq!(s.see(0.81, reset), ["Codex session limit at 81%"]);
        assert!(s.see(0.85, reset).is_empty());
        assert_eq!(s.see(0.96, reset), ["Codex session limit at 96%"]);
        s.now = reset;
        assert_eq!(s.see(0.96, reset), ["Codex session limit reset"]);
        assert!(s.see(0.0, s.now + Duration::hours(5)).is_empty());
        assert_eq!(
            s.see(0.99, s.now + Duration::hours(5)),
            ["Codex session limit at 99%"]
        );
        assert_eq!(
            s.see(1.0, s.now + Duration::hours(5)),
            ["Codex session limit used up"]
        );
    }

    #[test]
    fn an_early_reset_needs_two_checks() {
        let mut s = Sim::new();
        let reset = s.now + Duration::hours(3);
        s.see(0.9, reset);
        assert!(s.see(0.0, reset).is_empty());
        assert!(s.see(0.9, reset).is_empty(), "a blip is not a reset");
        assert!(s.see(0.0, reset).is_empty());
        assert_eq!(s.see(0.0, reset), ["Codex session reset early"]);
        assert!(s.see(0.0, reset).is_empty());
    }

    #[test]
    fn stale_numbers_stay_silent() {
        let s = Sim::new();
        let mut r = s.record(0.99, s.now + Duration::hours(1));
        r.limits_stale = true;
        assert!(
            AlertState::default()
                .limits(&r, &s.config, s.now)
                .is_empty()
        );
    }

    #[test]
    fn free_resets_arrive_and_expire() {
        let s = Sim::new();
        let mut state = AlertState::default();
        let mut r = s.record(0.1, s.now + Duration::hours(1));
        r.reset_credits = Some(ResetCredits {
            available: 1,
            next_expires_at: Some(s.now + Duration::days(9)),
        });
        assert_eq!(state.limits(&r, &s.config, s.now).len(), 1);
        assert_eq!(
            state.limits(&r, &s.config, s.now + Duration::days(7)).len(),
            1
        );
        assert!(
            state
                .limits(&r, &s.config, s.now + Duration::days(7))
                .is_empty()
        );
    }

    #[test]
    fn only_a_lasting_wait_is_announced() {
        let s = Sim::new();
        let mut state = AlertState::default();
        let ask = Session {
            id: "a".into(),
            harness: "claude".into(),
            title: None,
            project: Some("api".into()),
            state: SessionState::NeedsYou,
            waiting_for: None,
            last_activity: None,
            cwd: None,
            pid: None,
        };
        let at = |secs| s.now + Duration::seconds(secs);
        assert!(
            state
                .sessions(std::slice::from_ref(&ask), &s.config, at(0))
                .is_empty()
        );
        assert_eq!(
            state
                .sessions(std::slice::from_ref(&ask), &s.config, at(25))
                .len(),
            1
        );
        assert!(
            state
                .sessions(std::slice::from_ref(&ask), &s.config, at(60))
                .is_empty()
        );
    }

    #[test]
    fn done_is_the_step_from_working_to_idle() {
        let config = Config::default();
        let start = Utc::now();
        let at = |secs| start + Duration::seconds(secs);
        let session = |state| Session {
            id: "a".into(),
            harness: "claude".into(),
            title: None,
            project: Some("api".into()),
            state,
            waiting_for: None,
            last_activity: None,
            cwd: None,
            pid: None,
        };
        let see = |state: &mut AlertState, s, secs| {
            // Restarting must not repeat anything.
            *state = serde_json::from_str(&serde_json::to_string(state).unwrap()).unwrap();
            let alerts = state.sessions(&[session(s)], &config, at(secs));
            alerts.into_iter().map(|a| a.title).collect::<Vec<_>>()
        };
        use SessionState::{Done, Idle, NeedsYou, Unknown, Working};

        let mut state = AlertState::default();
        assert!(see(&mut state, Idle, 0).is_empty(), "never seen working");
        see(&mut state, Working, 10);
        assert_eq!(see(&mut state, Idle, 50), ["✓ api"]);
        assert!(see(&mut state, Idle, 60).is_empty());
        let mut seen = [session(Idle)];
        state.mark_done(&mut seen, at(60));
        assert_eq!(seen[0].state, Done);
        let mut later = [session(Idle)];
        state.mark_done(&mut later, at(50) + TICK);
        assert_eq!(later[0].state, Idle);

        for (between, secs) in [(Working, 5), (NeedsYou, 100), (Unknown, 100)] {
            let mut state = AlertState::default();
            see(&mut state, Working, 0);
            see(&mut state, between, 1);
            assert!(see(&mut state, Idle, secs).is_empty(), "{between:?}");
        }
    }
}
