//! The normalized, display-ready records every front end reads.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    #[default]
    Ok,
    WaitingForAuth,
    NeedsSetup,
    WaitingForData,
    SignInExpired,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    #[default]
    Cli,
    Hook,
    Api,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limit {
    /// Stable within a provider, e.g. `session` or `weekly:gpt`.
    pub key: String,
    pub title: String,
    /// Set when the window covers only some models.
    pub scope: Option<String>,
    /// 0 to 1.
    pub used: f64,
    pub resets_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetCredits {
    pub available: u32,
    pub next_expires_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRecord {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub in_use: bool,
    pub plan: String,
    pub account: Option<String>,
    pub source: Source,
    pub status: Status,
    pub help: String,
    pub updated_at: DateTime<Utc>,
    pub limits_fetched_at: Option<DateTime<Utc>>,
    pub limits_stale: bool,
    pub retry_soon: bool,
    pub limits: Vec<Limit>,
    pub reset_credits: Option<ResetCredits>,
}

impl Session {
    /// Working, or waiting for the user.
    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            SessionState::Working | SessionState::NeedsYou | SessionState::Done
        )
    }
}

impl ProviderRecord {
    pub fn new(id: &str, name: &str, source: Source, now: DateTime<Utc>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: id.into(),
            name: name.into(),
            in_use: true,
            plan: String::new(),
            account: None,
            source,
            status: Status::Ok,
            help: String::new(),
            updated_at: now,
            limits_fetched_at: None,
            limits_stale: false,
            retry_soon: false,
            limits: Vec::new(),
            reset_credits: None,
        }
    }

    pub fn trouble(mut self, status: Status, help: impl Into<String>) -> Self {
        self.status = status;
        self.help = help.into();
        self
    }

    /// A window whose reset time has passed is untouched, not unknown.
    pub fn roll_over(&mut self, now: DateTime<Utc>) {
        for limit in &mut self.limits {
            if limit.resets_at.is_some_and(|at| at <= now) {
                limit.used = 0.0;
                limit.resets_at = None;
            }
        }
    }

    /// Keep the last good numbers when a check of the same account fails.
    pub fn keep_from(&mut self, previous: &ProviderRecord) {
        let another_account = self.account.is_some() && self.account != previous.account;
        if self.limits_fetched_at.is_some() || previous.limits.is_empty() || another_account {
            return;
        }
        self.limits = previous.limits.clone();
        self.limits_fetched_at = previous.limits_fetched_at;
        self.reset_credits = previous.reset_credits.clone();
        self.account = previous.account.clone();
        self.plan = previous.plan.clone();
        self.limits_stale = true;
        if self.status == Status::Unavailable {
            self.status = Status::Ok;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionState {
    NeedsYou,
    Working,
    /// Idle, having just finished some work.
    Done,
    Idle,
    Unknown,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub harness: String,
    pub title: Option<String>,
    pub project: Option<String>,
    pub state: SessionState,
    /// What a session that needs you is waiting for.
    pub waiting_for: Option<String>,
    pub last_activity: Option<DateTime<Utc>>,
    /// Where it runs, so a front end can bring its window forward.
    pub cwd: Option<String>,
    pub pid: Option<u32>,
}

/// Untrusted percentages: skip anything that is not a sensible number.
pub fn fraction(percent: f64) -> Option<f64> {
    (percent.is_finite() && percent >= 0.0).then(|| (percent / 100.0).min(1.0))
}

pub fn epoch(seconds: i64) -> Option<DateTime<Utc>> {
    (seconds > 0)
        .then(|| DateTime::from_timestamp(seconds, 0))
        .flatten()
}
