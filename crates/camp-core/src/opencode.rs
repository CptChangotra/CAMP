//! OpenCode: live sessions from its own background service, and Go limits
//! from the usage endpoint it publishes for other clients.

use crate::config::Config;
use crate::process;
use crate::record::{Limit, ProviderRecord, Session, SessionState, Status, epoch, fraction};
use crate::sessions::{one_line, project_name};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

const USAGE_URL: &str = "https://opencode.ai/inference/go/v1/usage";

// ---------------------------------------------------------------- Go limits

/// The key lives in the system's keychain, never in a file.
fn keychain() -> Result<keyring::Entry> {
    keyring::Entry::new("CAMP", "opencode-go").context("this system has no keychain CAMP can use")
}

/// Check the key with OpenCode before keeping it.
pub fn save_key(key: &str) -> Result<()> {
    let key = key.trim();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        bail!("that does not look like an OpenCode key");
    }
    match ask(key)? {
        (200, _) => {}
        (401, _) => bail!("OpenCode did not accept that key"),
        (403, _) => bail!("that key has no active OpenCode Go plan"),
        (code, _) => bail!("OpenCode answered with error {code}; try again later"),
    }
    keychain()?
        .set_password(key)
        .context("saving the key in the keychain")
}

pub fn forget_key() -> Result<()> {
    match keychain()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error).context("removing the key from the keychain"),
    }
}

fn ask(key: &str) -> Result<(u16, Value)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(concat!("camp/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let mut answer = agent
        .get(USAGE_URL)
        .header("Authorization", format!("Bearer {key}"))
        .call()
        .context("reaching opencode.ai")?;
    let body = answer.body_mut().read_to_string().unwrap_or_default();
    Ok((
        answer.status().as_u16(),
        serde_json::from_str(&body).unwrap_or_default(),
    ))
}

pub fn limits(record: ProviderRecord, config: &Config) -> ProviderRecord {
    if !config.opencode_go {
        return ProviderRecord {
            in_use: false,
            ..record.trouble(
                Status::NeedsSetup,
                "Add an OpenCode Go key to see its limits.",
            )
        };
    }
    let Ok(key) = keychain().and_then(|k| Ok(k.get_password()?)) else {
        return record.trouble(
            Status::WaitingForAuth,
            "CAMP could not read your OpenCode key. Add it again.",
        );
    };
    match ask(&key) {
        Ok((200, body)) => parse_limits(record, &body),
        Ok((401, _)) => record.trouble(
            Status::SignInExpired,
            "OpenCode no longer accepts this key. Add a new one.",
        ),
        Ok((403, _)) => record.trouble(
            Status::SignInExpired,
            "This key has no active OpenCode Go plan.",
        ),
        Ok(_) => record.trouble(
            Status::Unavailable,
            "OpenCode did not return its limits. CAMP will try again.",
        ),
        Err(_) => {
            let mut record = record.trouble(
                Status::Unavailable,
                "OpenCode could not be reached. CAMP will try again.",
            );
            record.retry_soon = true;
            record
        }
    }
}

fn parse_limits(mut record: ProviderRecord, body: &Value) -> ProviderRecord {
    for (field, key, title) in [
        ("rolling", "session", "Session"),
        ("weekly", "weekly", "Weekly"),
        ("monthly", "monthly", "Monthly"),
    ] {
        let meter = &body["usage"][field];
        let Some(used) = meter["percent"].as_f64().and_then(fraction) else {
            continue;
        };
        record.limits.push(Limit {
            key: key.into(),
            title: title.into(),
            scope: None,
            used,
            // An untouched 5-hour window always claims to end in five hours.
            resets_at: iso(&meter["resetsAt"]).filter(|_| key != "session" || used > 0.0),
        });
    }
    if record.limits.is_empty() {
        return record.trouble(Status::Unavailable, "OpenCode answered without any limits.");
    }
    record.plan = "Go".into();
    record.limits_fetched_at = Some(record.updated_at);
    record
}

pub fn iso(value: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
        .filter(|t| t.timestamp() > 0)
}

// ----------------------------------------------------------------- sessions

/// Sessions of the shared background service. Every other command would start
/// that service, so CAMP first asks whether it is already running.
pub fn sessions(config: &Config, now: DateTime<Utc>) -> Vec<Session> {
    let Some(program) = process::find(config, "opencode") else {
        return Vec::new();
    };
    let running = call(&program, &["service", "status"])
        .is_some_and(|out| out.trim_start().starts_with("http"));
    if !running {
        return Vec::new();
    }
    let api = |args: &[&str]| -> Value {
        let args: Vec<&str> = ["api"].iter().chain(args).copied().collect();
        call(&program, &args)
            .and_then(|out| serde_json::from_str(&out).ok())
            .unwrap_or_default()
    };
    let active = api(&["session.active"]);
    let list = api(&[
        "session.list",
        "--param",
        "limit=50",
        "--param",
        "archived=false",
    ]);
    let waiting = active["data"]
        .as_object()
        .into_iter()
        .flat_map(|active| active.keys())
        .take(10)
        .filter_map(|id| {
            let id_param = format!("sessionID={id}");
            let pending = |operation: &str| {
                api(&[operation, "--param", &id_param])["data"]
                    .as_array()
                    .is_some_and(|list| !list.is_empty())
            };
            if pending("session.permission.list") {
                Some((id.clone(), "approval"))
            } else if pending("session.form.list") {
                Some((id.clone(), "an answer"))
            } else {
                None
            }
        })
        .collect();
    parse_sessions(&active, &list, &waiting, now)
}

fn call(program: &PathBuf, args: &[&str]) -> Option<String> {
    let mut command = process::command(program);
    command.args(args).current_dir(std::env::temp_dir());
    process::run(command, std::time::Duration::from_secs(8))
        .ok()
        .filter(|out| out.success)
        .map(|out| out.stdout)
}

fn parse_sessions(
    active: &Value,
    list: &Value,
    waiting: &BTreeMap<String, &'static str>,
    now: DateTime<Utc>,
) -> Vec<Session> {
    let entries: Vec<&Value> = list["data"].as_array().into_iter().flatten().collect();
    // What a subagent does counts for the session that started it.
    let root = |id: &str| {
        let mut id = id.to_owned();
        for _ in 0..8 {
            match entries
                .iter()
                .find(|e| e["id"] == id.as_str())
                .and_then(|e| e["parentID"].as_str())
            {
                Some(parent) => id = parent.to_owned(),
                None => break,
            }
        }
        id
    };
    let working: Vec<String> = active["data"]
        .as_object()
        .into_iter()
        .flat_map(|active| active.keys())
        .map(|id| root(id))
        .collect();
    let waiting: BTreeMap<String, &str> = waiting.iter().map(|(id, w)| (root(id), *w)).collect();
    entries
        .iter()
        .filter(|e| e["parentID"].is_null())
        .filter_map(|e| {
            let id = e["id"].as_str()?;
            let waiting_for = waiting.get(id).map(|w| (*w).to_owned());
            let state = if waiting_for.is_some() {
                SessionState::NeedsYou
            } else if working.iter().any(|w| w == id) {
                SessionState::Working
            } else {
                SessionState::Idle
            };
            let last_activity = e["time"]["updated"]
                .as_i64()
                .and_then(|ms| epoch(ms / 1000));
            let recent = last_activity.is_some_and(|at| now - at < Duration::hours(24));
            (recent || state != SessionState::Idle).then(|| Session {
                id: id.into(),
                harness: "opencode".into(),
                title: e["title"].as_str().map(one_line).filter(|t| !t.is_empty()),
                project: e["location"]["directory"].as_str().map(project_name),
                state,
                waiting_for,
                last_activity,
                cwd: e["location"]["directory"].as_str().map(str::to_owned),
                pid: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::Source;
    use serde_json::json;

    #[test]
    fn go_limits_parse_and_skip_the_unstarted_window() {
        let blank = || ProviderRecord::new("opencode", "OpenCode", Source::Api, Utc::now());
        let r = parse_limits(
            blank(),
            &json!({"usage": {
                "rolling": {"status": "ok", "percent": 0, "resetsAt": "2026-11-21T15:00:00.000Z"},
                "weekly": {"status": "rate-limited", "percent": 100, "resetsAt": "2026-11-23T00:00:00.000Z"},
                "monthly": {"status": "ok", "percent": "x"}}}),
        );
        assert_eq!(r.limits.len(), 2);
        assert_eq!(r.limits[0].resets_at, None);
        assert_eq!(r.limits[1].used, 1.0);
        assert!(r.limits[1].resets_at.is_some());
        assert_eq!(
            parse_limits(blank(), &json!({})).status,
            Status::Unavailable
        );
    }

    #[test]
    fn subagents_count_for_their_session() {
        let now = Utc::now();
        let ms = now.timestamp_millis();
        let entry = |id: &str, parent: Value, updated: i64| json!({"id": id, "parentID": parent, "title": id, "time": {"updated": updated}, "location": {"directory": "/a/camp"}});
        let list = json!({"data": [
            entry("ses_a", Value::Null, ms), entry("ses_child", json!("ses_a"), ms),
            entry("ses_b", Value::Null, ms), entry("ses_c", Value::Null, ms),
            entry("ses_old", Value::Null, ms - 200_000_000)]});
        let active = json!({"data": {"ses_child": {}, "ses_b": {}}});
        let waiting = BTreeMap::from([("ses_child".to_owned(), "approval")]);
        let states: Vec<_> = parse_sessions(&active, &list, &waiting, now)
            .into_iter()
            .map(|s| (s.id, s.state))
            .collect();
        assert_eq!(
            states,
            [
                ("ses_a".into(), SessionState::NeedsYou),
                ("ses_b".into(), SessionState::Working),
                ("ses_c".into(), SessionState::Idle)
            ]
        );
    }
}
