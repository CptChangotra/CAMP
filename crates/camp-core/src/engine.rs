//! The two loops behind the app: one asks providers, one watches everything
//! else. Both only touch the store, so front ends stay displays.

use crate::alerts::{Alert, AlertState};
use crate::config::Config;
use crate::ingest;
use crate::opencode;
use crate::providers::{self, ALL};
use crate::record::{ProviderRecord, Session};
use crate::sessions;
use crate::store::{Store, read_json, write_json};
use chrono::{DateTime, Duration, Timelike, Utc};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const ALERT_STATE: &str = "alerts.json";

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub records: Vec<ProviderRecord>,
    pub sessions: Vec<Session>,
}

/// Ask every listed provider that is enabled and save the answers.
pub fn poll(store: &Store, config: &Config, ids: &[&str]) {
    let ids: Vec<_> = ids.iter().filter(|id| config.enabled(id)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    // Two at a time, so a check never crowds out the agents themselves.
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                while let Some(id) =
                    ids.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    if providers::pushes(id) {
                        providers::ask_claude(store, config, Utc::now());
                    }
                    let _ = store.save_record(&providers::check(id, store, config, Utc::now()));
                }
            });
        }
    });
}

/// Decides when each provider is next due.
#[derive(Default)]
pub struct Schedule {
    failures: BTreeMap<&'static str, u32>,
    checked: BTreeMap<&'static str, DateTime<Utc>>,
}

impl Schedule {
    pub fn due(&self, store: &Store, config: &Config, now: DateTime<Utc>) -> Vec<&'static str> {
        ALL.into_iter()
            .map(|(id, _)| id)
            .filter(|id| self.is_due(id, store.record(id).as_ref(), config, now))
            .collect()
    }

    fn is_due(
        &self,
        id: &'static str,
        record: Option<&ProviderRecord>,
        config: &Config,
        now: DateTime<Utc>,
    ) -> bool {
        let Some(record) = record else {
            return self
                .checked
                .get(id)
                .is_none_or(|at| now - *at > Duration::minutes(1));
        };
        // Claude's record is saved whenever it is read, so go by its numbers.
        let saved = if providers::pushes(id) {
            record.limits_fetched_at
        } else {
            Some(record.updated_at)
        };
        let Some(last) = self.checked.get(id).copied().or(saved) else {
            return true;
        };
        let wait = if record.retry_soon {
            Duration::seconds(30 << self.failures.get(id).copied().unwrap_or(0).min(5))
        } else if near_cap(record, config) {
            Duration::minutes(3)
        } else {
            Duration::minutes(i64::from(config.refresh_minutes.max(3)))
        };
        // A clock that went back counts as due.
        now < last || now - last >= wait
    }

    pub fn checked(&mut self, id: &'static str, store: &Store, now: DateTime<Utc>) {
        self.checked.insert(id, now);
        let failed = store.record(id).is_some_and(|r| r.retry_soon);
        let failures = self.failures.entry(id).or_default();
        *failures = if failed { *failures + 1 } else { 0 };
    }
}

/// Within 15 points below a cap that has not been reached yet.
fn near_cap(record: &ProviderRecord, config: &Config) -> bool {
    record.limits.iter().any(|limit| {
        config
            .caps_for(&record.id, &limit.key)
            .into_iter()
            .any(|cap| limit.used < cap && limit.used >= cap - 0.15)
    })
}

/// Everything there is to show, plus what is worth interrupting for.
pub struct Watcher {
    store: Store,
    alerts: AlertState,
    history: Arc<Mutex<History>>,
    history_at: Option<DateTime<Utc>>,
}

type History = BTreeMap<&'static str, Vec<Session>>;

impl Watcher {
    pub fn new(store: Store) -> Self {
        let alerts = read_json(&store.path(ALERT_STATE)).unwrap_or_default();
        Self {
            store,
            alerts,
            history: Arc::default(),
            history_at: None,
        }
    }

    pub fn snapshot(&mut self, config: &Config, now: DateTime<Utc>, watched: bool) -> Snapshot {
        let mut records = Vec::new();
        for id in config.providers() {
            let record = if !providers::pushes(id) {
                self.store.record(id).map(|mut r| {
                    r.roll_over(now);
                    r
                })
            } else {
                let record = providers::check(id, &self.store, config, now);
                let saved = self.store.record(id);
                if saved.is_none_or(|old| {
                    ProviderRecord {
                        updated_at: record.updated_at,
                        ..old
                    } != record
                }) {
                    let _ = self.store.save_record(&record);
                }
                Some(record)
            };
            records.extend(record.filter(|r| r.in_use));
        }

        let mut sessions = Vec::new();
        if config.enabled("claude") {
            sessions.extend(sessions::claude(config, now));
        }
        if config.enabled("opencode") {
            sessions.extend(opencode::sessions(config, now));
        }
        self.refresh_history(config, now, watched);
        let history = self.history.lock().unwrap_or_else(|e| e.into_inner());
        for id in ingest::HOOKED.into_iter().filter(|id| config.enabled(id)) {
            let known = history.get(id).map_or(&[][..], Vec::as_slice);
            sessions.extend(sessions::hooked(&self.store, id, known, now));
        }
        drop(history);
        self.alerts.mark_done(&mut sessions, now);
        sessions::sort(&mut sessions);
        Snapshot { records, sessions }
    }

    /// The first time the caller waits; later the old titles stay up meanwhile.
    fn refresh_history(&mut self, config: &Config, now: DateTime<Utc>, watched: bool) {
        let max_age = Duration::minutes(if watched { 1 } else { 10 });
        let first = self.history_at.is_none();
        if self
            .history_at
            .is_some_and(|at| now >= at && now - at <= max_age)
        {
            return;
        }
        self.history_at = Some(now);
        let (config, history) = (config.clone(), self.history.clone());
        let work = std::thread::spawn(move || {
            let fresh = sessions::history(&config);
            history
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend(fresh);
        });
        if first {
            let _ = work.join();
        }
    }

    pub fn alerts(
        &mut self,
        snapshot: &mut Snapshot,
        config: &Config,
        now: DateTime<Utc>,
    ) -> Vec<Alert> {
        let before = self.alerts.clone();
        let mut alerts: Vec<Alert> = snapshot
            .records
            .iter()
            .flat_map(|r| self.alerts.limits(r, config, now))
            .collect();
        alerts.extend(self.alerts.sessions(&snapshot.sessions, config, now));
        self.alerts.mark_done(&mut snapshot.sessions, now);
        sessions::sort(&mut snapshot.sessions);
        // Saved before anything is shown, so a crash cannot cause a repeat.
        if self.alerts != before {
            let _ = write_json(&self.store.path(ALERT_STATE), &self.alerts);
        }
        if config.is_quiet(chrono::Local::now().hour() as u8) {
            alerts.clear();
        }
        alerts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{Limit, Source};

    #[test]
    fn polling_speeds_up_near_a_cap_and_backs_off_on_failure() {
        let now = Utc::now();
        let config = Config::default();
        let mut record = ProviderRecord::new("codex", "Codex", Source::Cli, now);
        record.limits.push(Limit {
            key: "session".into(),
            title: "Session".into(),
            scope: None,
            used: 0.2,
            resets_at: None,
        });
        let mut schedule = Schedule::default();
        let due = |s: &Schedule, r: &ProviderRecord, secs| {
            s.is_due("codex", Some(r), &config, now + Duration::seconds(secs))
        };
        assert!(!due(&schedule, &record, 600) && due(&schedule, &record, 900));
        record.limits[0].used = 0.7;
        assert!(!due(&schedule, &record, 170) && due(&schedule, &record, 180));
        record.retry_soon = true;
        assert!(due(&schedule, &record, 30));
        schedule.failures.insert("codex", 2);
        assert!(!due(&schedule, &record, 100) && due(&schedule, &record, 120));

        // Claude is asked once its numbers are old, however new the record is.
        let mut claude = ProviderRecord::new("claude", "Claude", Source::Hook, now);
        let claude_due =
            |r: &ProviderRecord| Schedule::default().is_due("claude", Some(r), &config, now);
        assert!(claude_due(&claude));
        claude.limits_fetched_at = Some(now);
        assert!(!claude_due(&claude));
        claude.limits_fetched_at = Some(now - Duration::hours(1));
        assert!(claude_due(&claude));
    }
}
