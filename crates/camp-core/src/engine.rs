//! The two loops behind the app: one asks providers when told to, one watches
//! everything else. Both only touch the store, so front ends stay displays.

use crate::activity;
use crate::alerts::{Alert, AlertState};
use crate::config::Config;
use crate::ingest;
use crate::opencode;
use crate::providers::{self, ALL};
use crate::record::{ProviderRecord, Session, Status};
use crate::sessions;
use crate::setup;
use crate::store::{Store, read_json, write_json};
use chrono::{DateTime, Duration, Timelike, Utc};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

const ALERT_STATE: &str = "alerts.json";

#[derive(Clone, Debug, Default, PartialEq)]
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

/// Limits are asked for when someone is about to read them, on a look or a
/// notification, and never on a timer: every ask starts a tool.
#[derive(Default)]
pub struct Freshness {
    asked: BTreeMap<&'static str, Asked>,
}

#[derive(Clone, Copy)]
struct Asked {
    at: DateTime<Utc>,
    /// The tool's files just before.
    mark: Option<u64>,
}

/// Why a provider's limits are wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Someone is about to read them.
    Look,
    /// A notification went out about this agent.
    News,
}

/// Numbers younger than this are not asked for again.
const FRESH: Duration = Duration::minutes(3);
/// The same, when asking would hardly tell anything new.
const RESTED: Duration = Duration::minutes(15);
/// This close to a cap, a notification asks as soon as a look does.
const NEAR: f64 = 0.15;
/// The same, after the provider could not be reached.
const RETRY: Duration = Duration::seconds(30);

impl Freshness {
    /// Those of the wanted providers whose numbers have aged.
    pub fn stale(
        &self,
        store: &Store,
        config: &Config,
        now: DateTime<Utc>,
        wanted: impl Fn(&str) -> Option<Reason>,
    ) -> Vec<&'static str> {
        ALL.into_iter()
            .map(|(id, _)| id)
            .filter(|id| {
                wanted(id).is_some_and(|reason| {
                    let record = store.record(id);
                    let wait = self.wait(store, config, id, record.as_ref(), reason);
                    self.is_stale(id, record.as_ref(), now, wait)
                })
            })
            .collect()
    }

    /// How old the numbers may get before they are asked for again.
    fn wait(
        &self,
        store: &Store,
        config: &Config,
        id: &str,
        record: Option<&ProviderRecord>,
        reason: Reason,
    ) -> Duration {
        let Some(record) = record else {
            return FRESH;
        };
        if record.retry_soon {
            return RETRY;
        }
        // Without numbers there is something to wait for, such as a sign-in.
        if record.status != Status::Ok || record.limits.is_empty() {
            return FRESH;
        }
        let rested = match reason {
            Reason::News => !near_cap(record, config),
            // Claude's files stay as they are through a long turn.
            Reason::Look => !providers::pushes(id) && self.unused(store, id),
        };
        if rested { RESTED } else { FRESH }
    }

    /// Whether the tool has done nothing on this machine since it was asked.
    fn unused(&self, store: &Store, id: &str) -> bool {
        let before = self.asked.get(id).and_then(|asked| asked.mark);
        before.is_some() && before == activity::mark(store, id)
    }

    fn is_stale(
        &self,
        id: &str,
        record: Option<&ProviderRecord>,
        now: DateTime<Utc>,
        wait: Duration,
    ) -> bool {
        let asked = self.asked.get(id).map(|asked| asked.at);
        let last = match record {
            None => asked,
            // Claude also pushes its numbers, and its record is saved whenever
            // it is read, so go by the age of the numbers.
            Some(r) if providers::pushes(id) => asked.max(r.limits_fetched_at),
            Some(r) => asked.or(Some(r.updated_at)),
        };
        // A clock that went back counts as aged.
        last.is_none_or(|at| now < at || now - at >= wait)
    }

    /// Ask these, and remember when.
    pub fn poll(&mut self, store: &Store, config: &Config, ids: &[&'static str]) {
        // Work done while the tool is being asked is news for the next time.
        let marks: Vec<_> = ids.iter().map(|id| activity::mark(store, id)).collect();
        poll(store, config, ids);
        let at = Utc::now();
        for (id, mark) in ids.iter().zip(marks) {
            self.asked.insert(id, Asked { at, mark });
        }
    }
}

/// Whether a limit may soon pass a cap the user wants to hear about.
fn near_cap(record: &ProviderRecord, config: &Config) -> bool {
    config.notify_caps
        && record.limits.iter().any(|limit| {
            let caps = config.caps_for(&record.id, &limit.key);
            caps.iter()
                .any(|cap| limit.used < *cap && cap - limit.used <= NEAR)
        })
}

/// Everything there is to show, plus what is worth interrupting for.
pub struct Watcher {
    store: Store,
    alerts: AlertState,
    history: Arc<Mutex<History>>,
    history_at: Option<DateTime<Utc>>,
    /// Each tool's files when its history was asked for.
    history_marks: BTreeMap<&'static str, u64>,
    claude: Kept<Value>,
    opencode: Kept<Vec<Session>>,
}

/// What a tool last said, kept until its files move.
struct Kept<T> {
    answer: Option<T>,
    /// The tool's files when it was asked.
    mark: Option<u64>,
    at: DateTime<Utc>,
    /// Ask next time, whatever the files say.
    again: bool,
    failures: u8,
}

/// While someone is looking, an answer or history this old is asked for anew: a
/// tool can change without writing anything, as when it is killed.
const WATCHED: Duration = Duration::minutes(1);
/// A tool that keeps failing is left alone until its files move.
const TRIES: u8 = 3;

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            answer: None,
            mark: None,
            at: DateTime::<Utc>::MIN_UTC,
            again: true,
            failures: 0,
        }
    }
}

impl<T> Kept<T> {
    /// Asks only if there is reason to. `ask` gives `None` when the tool did
    /// not answer, and the last answer stays. With `settle`, a change is
    /// followed by a second ask, for a tool that writes a moment before it knows
    /// the outcome.
    fn get(
        &mut self,
        mark: Option<u64>,
        now: DateTime<Utc>,
        watched: bool,
        settle: bool,
        ask: impl FnOnce() -> Option<T>,
    ) -> Option<&T> {
        let moved = mark != self.mark;
        let old = watched && (now < self.at || now - self.at >= WATCHED);
        if moved || old || self.again {
            self.mark = mark;
            self.at = now;
            match ask() {
                Some(answer) => {
                    self.answer = Some(answer);
                    self.again = settle && moved;
                    self.failures = 0;
                }
                None => {
                    self.failures = self.failures.saturating_add(1);
                    self.again = self.failures < TRIES;
                }
            }
        }
        self.answer.as_ref()
    }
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
            history_marks: BTreeMap::new(),
            claude: Kept::default(),
            opencode: Kept::default(),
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
            sessions.extend(self.claude_sessions(config, now, watched));
        }
        if config.enabled("opencode") {
            sessions.extend(self.opencode_sessions(config, now, watched));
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

    fn claude_sessions(
        &mut self,
        config: &Config,
        now: DateTime<Utc>,
        watched: bool,
    ) -> Vec<Session> {
        let read = setup::claude_dir()
            .ok()
            .and_then(|dir| sessions::claude_files(&dir, now));
        let entries = match &read {
            Some(entries) => Some(entries),
            None => {
                let mark = activity::mark(&self.store, "claude");
                let ask = || sessions::ask_claude_agents(config);
                self.claude.get(mark, now, watched, false, ask)
            }
        };
        let mut sessions = entries.map_or_else(Vec::new, |e| sessions::claude(e, now));
        // Not CAMP's own question about the limits, which is a session too.
        let own = self.store.path("inbox");
        sessions.retain(|s| s.cwd.as_deref().map(Path::new) != Some(own.as_path()));
        sessions
    }

    fn opencode_sessions(
        &mut self,
        config: &Config,
        now: DateTime<Utc>,
        watched: bool,
    ) -> Vec<Session> {
        let mark = activity::mark(&self.store, "opencode");
        let ask = || Some(opencode::sessions(config, now));
        self.opencode
            .get(mark, now, watched, true, ask)
            .cloned()
            .unwrap_or_default()
    }

    /// Titles are only read by someone looking. The first time the caller waits;
    /// later the old titles stay up meanwhile.
    fn refresh_history(&mut self, config: &Config, now: DateTime<Utc>, watched: bool) {
        let first = self.history_at.is_none();
        let recent = |at| now >= at && now - at < WATCHED;
        if !watched || self.history_at.is_some_and(recent) {
            return;
        }
        // Only tools that were used since have anything new to say.
        let mut ids = Vec::new();
        for id in ingest::HOOKED.into_iter().filter(|id| config.enabled(id)) {
            match activity::mark(&self.store, id) {
                Some(mark) if self.history_marks.get(id) == Some(&mark) => {}
                Some(mark) => {
                    self.history_marks.insert(id, mark);
                    ids.push(id);
                }
                None => ids.push(id),
            }
        }
        if ids.is_empty() {
            return;
        }
        self.history_at = Some(now);
        let (config, history) = (config.clone(), self.history.clone());
        let work = std::thread::spawn(move || {
            let fresh = sessions::history(&config, &ids);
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
    use crate::record::Source;

    #[test]
    fn limits_are_asked_again_only_once_they_have_aged() {
        let now = Utc::now();
        let mut limits = Freshness::default();
        let codex = ProviderRecord::new("codex", "Codex", Source::Cli, now);
        let stale = |limits: &Freshness, r: &ProviderRecord, secs| {
            limits.is_stale(&r.id, Some(r), now + Duration::seconds(secs), FRESH)
        };
        let asked = |at| Asked { at, mark: None };
        assert!(limits.is_stale("codex", None, now, FRESH));
        assert!(!stale(&limits, &codex, 179) && stale(&limits, &codex, 180));

        // Claude goes by the age of its numbers, however new the record is, and
        // what it pushed counts however long ago CAMP asked.
        let mut claude = ProviderRecord::new("claude", "Claude", Source::Hook, now);
        assert!(stale(&limits, &claude, 0));
        limits
            .asked
            .insert("claude", asked(now - Duration::hours(2)));
        claude.limits_fetched_at = Some(now);
        assert!(!stale(&limits, &claude, 0));
        claude.limits_fetched_at = Some(now - Duration::hours(1));
        assert!(stale(&limits, &claude, 0));
        limits.asked.insert("claude", asked(now));
        assert!(!stale(&limits, &claude, 0));
    }

    #[test]
    fn limits_rest_longer_when_there_is_little_to_learn() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        let mut config = Config::default();
        let now = Utc::now();
        let mut limits = Freshness::default();
        let mut record = ProviderRecord::new("claude", "Claude", Source::Hook, now);
        let wait = |limits: &Freshness, config: &Config, r: &ProviderRecord, reason| {
            limits.wait(&store, config, &r.id, Some(r), reason)
        };
        // Nothing to show yet: the next message or sign-in may change that.
        assert_eq!(wait(&limits, &config, &record, Reason::News), FRESH);

        record.limits.push(crate::record::Limit {
            key: "session".into(),
            title: "Session".into(),
            scope: None,
            used: 0.5,
            resets_at: None,
        });
        assert_eq!(wait(&limits, &config, &record, Reason::News), RESTED);
        assert_eq!(wait(&limits, &config, &record, Reason::Look), FRESH);
        // The default caps are 80% and 95%.
        for (used, expected) in [(0.64, RESTED), (0.66, FRESH), (0.9, FRESH), (0.96, RESTED)] {
            record.limits[0].used = used;
            assert_eq!(wait(&limits, &config, &record, Reason::News), expected);
        }
        record.limits[0].used = 0.9;
        config.notify_caps = false;
        assert_eq!(wait(&limits, &config, &record, Reason::News), RESTED);
        record.retry_soon = true;
        assert_eq!(wait(&limits, &config, &record, Reason::News), RETRY);

        // A look asks a tool sooner once it has been used. What its hooks told
        // CAMP counts, so this test needs no files of the tool itself.
        record.retry_soon = false;
        record.id = "codex".into();
        for (mark, expected) in [(None, FRESH), (Some(1), FRESH)] {
            limits.asked.insert("codex", Asked { at: now, mark });
            assert_eq!(wait(&limits, &config, &record, Reason::Look), expected);
        }
        if let mark @ Some(_) = activity::mark(&store, "codex") {
            limits.asked.insert("codex", Asked { at: now, mark });
            assert_eq!(wait(&limits, &config, &record, Reason::Look), RESTED);
            let inbox = store.inbox("codex-sessions");
            std::fs::create_dir_all(&inbox).unwrap();
            std::fs::write(inbox.join("a.json"), "{}").unwrap();
            assert_eq!(wait(&limits, &config, &record, Reason::Look), FRESH);
        }
    }

    #[test]
    fn a_tool_is_asked_again_only_when_there_is_reason_to() {
        let start = Utc::now();
        let mut kept = Kept::default();
        let asked = std::cell::Cell::new(0);
        let mut look = |mark, secs, watched, settle, answers: bool| {
            let now = start + Duration::seconds(secs);
            let got = kept.get(mark, now, watched, settle, || {
                asked.set(asked.get() + 1);
                answers.then_some(asked.get())
            });
            (asked.get(), got.copied())
        };
        assert_eq!(look(Some(1), 0, false, false, true), (1, Some(1)));
        // Time alone is no reason while nobody is looking.
        assert_eq!(look(Some(1), 3600, false, false, true), (1, Some(1)));
        assert_eq!(look(Some(1), 3600, true, false, true), (2, Some(2)));
        // A change that settles is asked about twice, then left alone.
        assert_eq!(look(Some(2), 3612, false, true, true), (3, Some(3)));
        assert_eq!(look(Some(2), 3624, false, true, true), (4, Some(4)));
        assert_eq!(look(Some(2), 3636, false, true, true), (4, Some(4)));
        // Silence keeps the last answer and is tried three times, no more.
        for tries in 5..=7 {
            assert_eq!(look(Some(3), 3650, false, false, false), (tries, Some(4)));
        }
        assert_eq!(look(Some(3), 3660, false, false, false), (7, Some(4)));
        assert_eq!(look(Some(4), 3672, false, false, true), (8, Some(8)));
    }
}
