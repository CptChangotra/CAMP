//! Data that tools push to CAMP through `camp ingest`. Only the few fields CAMP
//! shows are kept; prompts, commands and code in the input are dropped here.

use crate::record::{Limit, SessionState, epoch, fraction};
use crate::store::{Store, read_json, write_json};
use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CLAUDE_LIMITS: &str = "claude-limits.json";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClaudeWindow {
    pub key: String,
    pub title: String,
    pub used: f64,
    pub resets_at: Option<DateTime<Utc>>,
    /// The Claude Code session that reported this number.
    pub session: String,
}

impl ClaudeWindow {
    pub fn limit(&self) -> Limit {
        Limit {
            key: self.key.clone(),
            title: self.title.clone(),
            scope: None,
            used: self.used,
            resets_at: self.resets_at,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClaudeLimits {
    pub received_at: DateTime<Utc>,
    pub windows: Vec<ClaudeWindow>,
}

pub fn claude_statusline(store: &Store, input: &Value, now: DateTime<Utc>) -> Result<()> {
    let path = store.inbox(CLAUDE_LIMITS);
    if let Some(next) = merge_claude(read_json(&path), input, now) {
        write_json(&path, &next)?;
    }
    Ok(())
}

/// What `/usage` answered. It is the account's current number, so it replaces
/// what any session sent, even with a lower one.
pub fn claude_usage(store: &Store, limits: Vec<Limit>, now: DateTime<Utc>) -> Result<()> {
    if limits.is_empty() {
        return Ok(());
    }
    let path = store.inbox(CLAUDE_LIMITS);
    let next = merge_usage(read_json(&path), limits, now);
    write_json(&path, &next)
}

fn merge_usage(
    previous: Option<ClaudeLimits>,
    limits: Vec<Limit>,
    now: DateTime<Utc>,
) -> ClaudeLimits {
    let mut windows = previous.map(|p| p.windows).unwrap_or_default();
    for limit in limits {
        let old = windows.iter().position(|w| w.key == limit.key);
        let kept = old.and_then(|i| windows[i].resets_at.filter(|at| *at > now));
        let new = ClaudeWindow {
            key: limit.key,
            title: limit.title,
            used: limit.used,
            resets_at: limit.resets_at.or(kept),
            session: "usage".into(),
        };
        match old {
            Some(i) => windows[i] = new,
            None => windows.push(new),
        }
    }
    windows.sort_by_key(|w| w.key != "session");
    ClaudeLimits {
        received_at: now,
        windows,
    }
}

/// Every open session re-sends the numbers from its own last reply, so an idle
/// one can report older usage than CAMP already has. Within one cycle, only the
/// session behind the current number may lower it.
pub fn merge_claude(
    previous: Option<ClaudeLimits>,
    input: &Value,
    now: DateTime<Utc>,
) -> Option<ClaudeLimits> {
    let session = input["session_id"].as_str().unwrap_or_default();
    let mut windows = previous
        .as_ref()
        .map(|p| p.windows.clone())
        .unwrap_or_default();
    let mut accepted = false;
    for (field, key, title) in [
        ("five_hour", "session", "Session"),
        ("seven_day", "weekly", "Weekly"),
    ] {
        let window = &input["rate_limits"][field];
        let Some(used) = window["used_percentage"].as_f64().and_then(fraction) else {
            continue;
        };
        let resets_at = window["resets_at"].as_i64().and_then(epoch);
        if resets_at.is_some_and(|at| at <= now) {
            continue;
        }
        let new = ClaudeWindow {
            key: key.into(),
            title: title.into(),
            used,
            resets_at,
            session: session.into(),
        };
        match windows.iter_mut().find(|w| w.key == key) {
            None => windows.push(new),
            Some(old) => {
                let shift = match (new.resets_at, old.resets_at) {
                    (Some(new), Some(old)) => new - old,
                    _ => Duration::zero(),
                };
                let older_cycle = shift < -Duration::minutes(2);
                let same_cycle = shift.abs() <= Duration::minutes(2);
                if older_cycle || (same_cycle && new.used < old.used && old.session != session) {
                    continue;
                }
                *old = new;
            }
        }
        accepted = true;
    }
    accepted.then_some(ClaudeLimits {
        received_at: now,
        windows,
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HookSession {
    pub id: String,
    pub cwd: Option<String>,
    pub state: SessionState,
    #[serde(default)]
    pub waiting_for: Option<String>,
    pub at: DateTime<Utc>,
    /// The agent's process.
    #[serde(default)]
    pub pid: Option<u32>,
}

/// Tools whose hooks report what a session is doing.
pub const HOOKED: [&str; 3] = ["codex", "copilot", "agy"];

fn hook_dir(store: &Store, harness: &str) -> std::path::PathBuf {
    store.inbox(&format!("{harness}-sessions"))
}

pub fn hook(store: &Store, harness: &str, input: &Value, now: DateTime<Utc>) -> Result<()> {
    let Some(mut session) = parse_hook(harness, input, now) else {
        return Ok(());
    };
    session.pid = crate::process::calling_agent();
    write_json(
        &hook_dir(store, harness).join(format!("{}.json", session.id)),
        &session,
    )
}

fn parse_hook(harness: &str, input: &Value, now: DateTime<Utc>) -> Option<HookSession> {
    use SessionState::{Ended, Idle, NeedsYou, Working};
    let text = |keys: &[&str]| keys.iter().find_map(|k| input[*k].as_str());
    let id = text(&["session_id", "sessionId", "conversationId"])?;
    let root = text(&["rootConversationId"]).unwrap_or(id);
    let event = text(&["hook_event_name", "hookEventName"])?;
    let subagent = root != id || input["agent_id"].is_string() || input["agentId"].is_string();
    let (state, waiting_for) = match (harness, event) {
        // A subagent finishing says nothing about the session it works for.
        (_, "Stop" | "SessionStart" | "SessionEnd") if subagent => return None,
        (_, "PermissionRequest") if harness == "codex" => (NeedsYou, Some("approval")),
        ("copilot", "Notification") => match input["notification_type"].as_str()? {
            "permission_prompt" => (NeedsYou, Some("approval")),
            "elicitation_dialog" => (NeedsYou, Some("an answer")),
            _ => return None,
        },
        // CAMP only asks Antigravity about the tool that asks the user.
        ("agy", "PreToolUse") => (NeedsYou, Some("an answer")),
        (_, "UserPromptSubmit" | "PostToolUse" | "PostToolUseFailure" | "PreInvocation") => {
            (Working, None)
        }
        (_, "SessionStart" | "Stop") => (Idle, None),
        // Cut short, so not done either.
        (_, "Interrupt") => (SessionState::Unknown, None),
        (_, "SessionEnd") => (Ended, None),
        _ => return None,
    };
    // The id becomes a file name.
    let safe = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    if root.is_empty() || root.len() > 100 || !root.bytes().all(safe) {
        return None;
    }
    Some(HookSession {
        id: root.into(),
        cwd: text(&["cwd"]).filter(|c| !c.is_empty()).map(str::to_owned),
        state,
        waiting_for: waiting_for.map(str::to_owned),
        at: now,
        pid: None,
    })
}

pub fn hook_sessions(store: &Store, harness: &str, now: DateTime<Utc>) -> Vec<HookSession> {
    let Ok(entries) = std::fs::read_dir(hook_dir(store, harness)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let mut session: HookSession = read_json(&entry.path())?;
            let age = now - session.at;
            if age > Duration::days(2) {
                let _ = std::fs::remove_file(entry.path());
                return None;
            }
            // A killed agent never says goodbye.
            let patience = match session.state {
                SessionState::Working => Duration::minutes(30),
                SessionState::NeedsYou => Duration::hours(4),
                _ => Duration::days(2),
            };
            if age > patience {
                session.state = SessionState::Unknown;
                session.waiting_for = None;
            }
            Some(session)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn input(session: &str, used: f64, resets: i64) -> Value {
        json!({"session_id": session, "prompt": "secret", "rate_limits": {"five_hour": {"used_percentage": used, "resets_at": resets}}})
    }

    #[test]
    fn idle_sessions_cannot_roll_usage_back() {
        let now = Utc::now();
        let reset = now.timestamp() + 3600;
        let a = merge_claude(None, &input("a", 60.0, reset), now);
        // `/usage` replaces it, and no session may then lower that.
        let limit = Limit {
            key: "session".into(),
            title: "Session".into(),
            scope: None,
            used: 0.5,
            resets_at: None,
        };
        let asked = merge_usage(a.clone(), vec![limit], now);
        assert_eq!(asked.windows[0].used, 0.5);
        assert!(asked.windows[0].resets_at.is_some());
        assert_eq!(
            merge_claude(Some(asked), &input("a", 40.0, reset), now),
            None
        );
        assert_eq!(a.as_ref().unwrap().windows[0].used, 0.6);
        assert_eq!(merge_claude(a.clone(), &input("b", 40.0, reset), now), None);
        assert_eq!(
            merge_claude(a.clone(), &input("a", 40.0, reset), now)
                .unwrap()
                .windows[0]
                .used,
            0.4
        );
        assert_eq!(
            merge_claude(a.clone(), &input("b", 5.0, reset + 18_000), now)
                .unwrap()
                .windows[0]
                .used,
            0.05
        );
        assert_eq!(merge_claude(a, &input("b", 90.0, reset - 1800), now), None);
    }

    #[test]
    fn nothing_but_limits_is_kept() {
        let now = Utc::now();
        let kept = merge_claude(None, &input("a", 1.0, now.timestamp() + 60), now).unwrap();
        assert!(!serde_json::to_string(&kept).unwrap().contains("secret"));
        assert_eq!(merge_claude(None, &json!({"session_id": "a"}), now), None);
    }

    #[test]
    fn events_become_states() {
        let event = |harness: &str, input: Value| {
            parse_hook(harness, &input, Utc::now()).map(|s| (s.id, s.state))
        };
        let codex = |name: &str, id: &str| {
            event("codex", json!({"session_id": id, "hook_event_name": name}))
        };
        assert_eq!(
            codex("PermissionRequest", "a-1"),
            Some(("a-1".into(), SessionState::NeedsYou))
        );
        assert_eq!(codex("Stop", "a-1").unwrap().1, SessionState::Idle);
        assert!(codex("Stop", "../../etc/passwd").is_none());
        assert!(codex("Other", "a").is_none());

        let copilot = |kind: &str| {
            event(
                "copilot",
                json!({"sessionId": "c", "hook_event_name": "Notification", "notification_type": kind}),
            )
        };
        assert_eq!(
            copilot("permission_prompt").unwrap().1,
            SessionState::NeedsYou
        );
        assert!(copilot("shell_completed").is_none());
        assert!(
            event(
                "copilot",
                json!({"session_id": "c", "agent_id": "x", "hook_event_name": "Stop"})
            )
            .is_none()
        );

        let agy = |name: &str, id: &str| {
            event(
                "agy",
                json!({"conversationId": id, "rootConversationId": "top", "hookEventName": name}),
            )
        };
        assert_eq!(
            agy("PreInvocation", "child"),
            Some(("top".into(), SessionState::Working))
        );
        assert!(agy("Stop", "child").is_none());
        assert_eq!(agy("Stop", "top").unwrap().1, SessionState::Idle);
    }
}
