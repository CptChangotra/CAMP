//! What each agent is doing, from the vendors' own status interfaces.

use crate::config::Config;
use crate::ingest;
use crate::opencode::iso;
use crate::process;
use crate::record::{Session, SessionState, epoch};
use crate::rpc;
use crate::store::{Store, read_json};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use std::path::Path;

/// What `claude agents` would list, read from the file Claude Code keeps for
/// each open session in `dir`, its settings folder, which saves starting it.
/// These files are not documented, so `None` whenever one is not as expected,
/// and for background agents, which only the command can speak for.
pub fn claude_files(dir: &Path, now: DateTime<Utc>) -> Option<Value> {
    only_old_jobs(&dir.join("jobs"), now)?;
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir.join("sessions")).ok()? {
        let path = entry.ok()?.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let file: Value = read_json(&path)?;
        let pid = u32::try_from(file["pid"].as_u64()?).ok()?;
        let updated = file["updatedAt"].as_u64()? / 1000;
        let known = ["busy", "idle", "waiting"];
        let as_expected = file["kind"] == "interactive"
            && file["status"].as_str().is_some_and(|s| known.contains(&s))
            && file["sessionId"].is_string()
            && file["cwd"].is_string();
        if !as_expected {
            return None;
        }
        files.push((pid, updated, file));
    }
    let pids: Vec<_> = files.iter().map(|(pid, ..)| *pid).collect();
    let started = process::started(&pids)?;
    // A killed session leaves its file, and its number may be in use again.
    let open = files.into_iter().filter(|(pid, updated, _)| {
        let start = started.get(pid);
        start.is_some_and(|start| *start <= updated + 1)
    });
    Some(open.map(|(.., file)| file).collect())
}

/// `None` unless every background agent finished more than a day ago.
fn only_old_jobs(jobs: &Path, now: DateTime<Utc>) -> Option<()> {
    let Ok(entries) = std::fs::read_dir(jobs) else {
        return Some(());
    };
    for entry in entries {
        let path = entry.ok()?.path().join("state.json");
        if !path.exists() {
            continue;
        }
        let job: Value = read_json(&path)?;
        let finished = matches!(job["state"].as_str(), Some("done" | "failed" | "stopped"));
        if !finished || now - iso(&job["updatedAt"])? < Duration::days(1) {
            return None;
        }
    }
    Some(())
}

/// What `claude agents` lists. `None` when it did not answer.
pub fn ask_claude_agents(config: &Config) -> Option<Value> {
    let Some(program) = process::find(config, "claude") else {
        return Some(Value::Null);
    };
    let mut command = process::command(&program);
    command.args(["agents", "--json", "--all"]);
    let out = process::run(command, std::time::Duration::from_secs(10)).ok()?;
    serde_json::from_str(&out.stdout)
        .ok()
        .filter(Value::is_array)
}

pub fn claude(entries: &Value, now: DateTime<Utc>) -> Vec<Session> {
    parse_claude(entries, now, claude_activity)
}

pub fn parse_claude(
    entries: &Value,
    now: DateTime<Utc>,
    activity: impl Fn(&str, &str) -> Option<DateTime<Utc>>,
) -> Vec<Session> {
    let mut sessions = Vec::new();
    for entry in entries.as_array().into_iter().flatten() {
        let cwd = entry["cwd"].as_str();
        let Some(id) = entry["sessionId"].as_str().or_else(|| entry["id"].as_str()) else {
            continue;
        };
        let state = match (entry["state"].as_str(), entry["status"].as_str()) {
            (Some("blocked"), _) | (_, Some("waiting")) => SessionState::NeedsYou,
            (Some("working"), _) | (_, Some("busy")) => SessionState::Working,
            (Some("failed" | "stopped"), _) => SessionState::Ended,
            (Some("done"), _) | (_, Some("idle")) => SessionState::Idle,
            _ => SessionState::Unknown,
        };
        let last_activity = cwd
            .and_then(|cwd| activity(cwd, id))
            .or_else(|| entry["startedAt"].as_i64().and_then(|ms| epoch(ms / 1000)));
        let running = entry["pid"].is_u64();
        if !running
            && last_activity.is_none_or(|at| now - at > Duration::hours(24))
            && state != SessionState::NeedsYou
        {
            continue;
        }
        sessions.push(Session {
            id: id.into(),
            harness: "claude".into(),
            title: entry["name"].as_str().map(str::to_owned),
            project: cwd.map(project_name),
            state,
            waiting_for: entry["waitingFor"].as_str().map(str::to_owned),
            last_activity,
            cwd: cwd.map(str::to_owned),
            pid: entry["pid"].as_u64().and_then(|p| u32::try_from(p).ok()),
        });
    }
    sessions
}

/// When the transcript last grew. Its content is never read.
fn claude_activity(cwd: &str, id: &str) -> Option<DateTime<Utc>> {
    let folder: String = cwd
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let path = crate::setup::claude_dir()
        .ok()?
        .join("projects")
        .join(folder)
        .join(format!("{id}.jsonl"));
    Some(std::fs::metadata(path).ok()?.modified().ok()?.into())
}

/// Recent sessions of the hooked tools, for titles. Slow enough to be asked
/// rarely. Tools that do not answer are left out.
pub fn history(config: &Config, ids: &[&'static str]) -> Vec<(&'static str, Vec<Session>)> {
    std::thread::scope(|scope| {
        let asked: Vec<_> = ids
            .iter()
            .copied()
            .filter_map(|id| Some((id, process::find(config, id)?)))
            .map(|(id, program)| {
                scope.spawn(move || {
                    let list = match id {
                        "codex" => rpc::Client::codex(&program)
                            .and_then(|mut c| c.request("thread/list", json!({"limit": 25})))
                            .map(|v| parse_codex_threads(&v)),
                        "copilot" => rpc::Client::copilot(&program)
                            .and_then(|mut c| c.request("session.list", json!({})))
                            .map(|v| parse_copilot_sessions(&v)),
                        _ => agy_conversations(&program),
                    };
                    Some((id, list.ok()?))
                })
            })
            .collect();
        asked
            .into_iter()
            .filter_map(|thread| thread.join().ok().flatten())
            .collect()
    })
}

pub fn parse_copilot_sessions(answer: &Value) -> Vec<Session> {
    answer["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["isRemote"] != true)
        .filter_map(|s| {
            Some(Session {
                id: s["sessionId"].as_str()?.into(),
                harness: "copilot".into(),
                title: s["name"]
                    .as_str()
                    .or_else(|| s["summary"].as_str())
                    .map(one_line)
                    .filter(|t| !t.is_empty()),
                project: s["context"]["cwd"].as_str().map(project_name),
                state: SessionState::Unknown,
                waiting_for: None,
                last_activity: iso(&s["modifiedTime"]),
                cwd: s["context"]["cwd"].as_str().map(str::to_owned),
                pid: None,
            })
        })
        .collect()
}

fn agy_conversations(program: &std::path::PathBuf) -> anyhow::Result<Vec<Session>> {
    let mut command = process::command(program);
    command
        .args(["conversations", "list", "--limit", "0"])
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .current_dir(std::env::temp_dir());
    let out = process::run(command, std::time::Duration::from_secs(10))?;
    Ok(parse_agy_conversations(&out.stdout))
}

/// There is no JSON form of this list. A row is an id, a size with its unit, a
/// local date and time, a status and a title; anything else is skipped.
pub fn parse_agy_conversations(text: &str) -> Vec<Session> {
    text.lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let [id, _, _, date, time, status, title @ ..] = words.as_slice() else {
                return None;
            };
            if id.len() != 36 || id.bytes().filter(|b| *b == b'-').count() != 4 {
                return None;
            }
            let modified =
                chrono::NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M")
                    .ok()?
                    .and_local_timezone(chrono::Local)
                    .earliest()?;
            let title = title.join(" ");
            Some(Session {
                id: (*id).into(),
                harness: "agy".into(),
                title: Some(one_line(&title)).filter(|t| !t.is_empty() && t != "(untitled)"),
                project: None,
                // "active" means open somewhere, which is all it says.
                state: if *status == "active" {
                    SessionState::Idle
                } else {
                    SessionState::Unknown
                },
                waiting_for: None,
                last_activity: Some(modified.with_timezone(&Utc)),
                cwd: None,
                pid: None,
            })
        })
        .collect()
}

pub fn parse_codex_threads(answer: &Value) -> Vec<Session> {
    answer["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["parentThreadId"].is_null() && t["ephemeral"] != true)
        .filter_map(|t| {
            let title = t["name"]
                .as_str()
                .or_else(|| t["preview"].as_str())
                .map(one_line)
                .filter(|t| !t.is_empty());
            Some(Session {
                id: t["id"].as_str()?.into(),
                harness: "codex".into(),
                title,
                project: t["cwd"].as_str().map(project_name),
                state: SessionState::Unknown,
                waiting_for: None,
                last_activity: t["updatedAt"].as_i64().and_then(epoch),
                cwd: t["cwd"].as_str().map(str::to_owned),
                pid: None,
            })
        })
        .collect()
}

/// History gives the titles, hooks give the live state.
pub fn hooked(
    store: &Store,
    harness: &str,
    history: &[Session],
    now: DateTime<Utc>,
) -> Vec<Session> {
    let mut sessions = history.to_vec();
    for hook in ingest::hook_sessions(store, harness, now) {
        let project = hook.cwd.as_deref().map(project_name);
        match sessions.iter_mut().find(|s| s.id == hook.id) {
            Some(session) => {
                session.state = hook.state;
                session.waiting_for = hook.waiting_for;
                session.project = session.project.take().or(project);
                session.last_activity = session.last_activity.max(Some(hook.at));
                session.cwd = hook.cwd.or(session.cwd.take());
                session.pid = hook.pid;
            }
            None => sessions.push(Session {
                id: hook.id,
                harness: harness.into(),
                title: None,
                project,
                state: hook.state,
                waiting_for: hook.waiting_for,
                last_activity: Some(hook.at),
                cwd: hook.cwd,
                pid: hook.pid,
            }),
        }
    }
    sessions.retain(|s| {
        s.last_activity
            .is_some_and(|at| now - at < Duration::hours(24))
    });
    sessions
}

/// Those that need the user first, then the busy ones, newest first.
pub fn sort(sessions: &mut Vec<Session>) {
    sessions.retain(|s| s.state != SessionState::Ended);
    sessions.sort_by_key(|s| (s.state, std::cmp::Reverse(s.last_activity)));
}

pub fn project_name(cwd: &str) -> String {
    Path::new(cwd)
        .file_name()
        .map_or_else(|| cwd.to_owned(), |n| n.to_string_lossy().into_owned())
}

pub fn one_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 60 {
        line
    } else {
        line.chars().take(59).chain(['…']).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_files_answer_only_when_as_expected() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, value: Value| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, value.to_string()).unwrap();
        };
        let now = Utc::now();
        assert_eq!(claude_files(dir.path(), now), None);

        let session = |pid: u32, status: &str, kind: &str| {
            json!({"pid": pid, "sessionId": "a", "cwd": "/a/camp", "name": "Fix it", "kind": kind,
                "status": status, "waitingFor": "permission prompt", "startedAt": 0,
                "updatedAt": now.timestamp_millis()})
        };
        let here = std::process::id();
        write("sessions/1.json", session(here, "waiting", "interactive"));
        write(
            "sessions/2.json",
            session(u32::MAX - 1, "busy", "interactive"),
        );
        write("sessions/1.key", json!("never read"));
        let listed = claude_files(dir.path(), now).unwrap();
        let read = parse_claude(&listed, now, |_, _| None);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].state, SessionState::NeedsYou);
        assert_eq!(read[0].waiting_for.as_deref(), Some("permission prompt"));
        assert_eq!(read[0].pid, Some(here));

        // Anything unfamiliar is for the command to answer.
        for odd in [
            session(here, "dreaming", "interactive"),
            session(here, "busy", "background"),
            json!({"pid": here}),
        ] {
            write("sessions/3.json", odd);
            assert_eq!(claude_files(dir.path(), now), None);
        }
        std::fs::remove_file(dir.path().join("sessions/3.json")).unwrap();

        let job =
            |state: &str, at: DateTime<Utc>| json!({"state": state, "updatedAt": at.to_rfc3339()});
        write("jobs/x/state.json", job("done", now - Duration::days(2)));
        assert!(claude_files(dir.path(), now).is_some());
        for recent in [
            job("done", now - Duration::hours(1)),
            job("blocked", now - Duration::days(2)),
        ] {
            write("jobs/x/state.json", recent);
            assert_eq!(claude_files(dir.path(), now), None);
        }
    }

    #[test]
    fn claude_states_map_and_sort() {
        let now = Utc::now();
        let ms = now.timestamp_millis();
        let entries = json!([
            {"sessionId": "idle", "cwd": "/a/site", "pid": 1, "status": "idle", "startedAt": ms},
            {"sessionId": "busy", "cwd": "/a/camp", "pid": 2, "status": "busy", "startedAt": ms},
            {"sessionId": "ask", "cwd": "/a/api", "pid": 3, "status": "waiting", "waitingFor": "permission prompt", "startedAt": ms},
            {"id": "gone", "cwd": "/a/x", "state": "stopped", "startedAt": ms},
            {"id": "old", "cwd": "/a/x", "state": "done", "startedAt": ms - 200_000_000i64},
            {"cwd": "/no/id"}
        ]);
        let mut sessions = parse_claude(&entries, now, |_, _| None);
        sort(&mut sessions);
        let ids: Vec<_> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["ask", "busy", "idle"]);
        assert_eq!(sessions[0].project.as_deref(), Some("api"));
        assert!(parse_claude(&Value::Null, now, |_, _| None).is_empty());
    }

    #[test]
    fn codex_hooks_add_state_to_threads() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).unwrap();
        let now = Utc::now();
        let threads = parse_codex_threads(&json!({"data": [
            {"id": "t1", "name": "Fix\n tests", "cwd": "/a/camp", "updatedAt": now.timestamp()},
            {"id": "child", "parentThreadId": "t1", "updatedAt": now.timestamp()}]}));
        assert_eq!(threads.len(), 1);
        for (id, event) in [("t1", "PermissionRequest"), ("t2", "UserPromptSubmit")] {
            ingest::hook(
                &store,
                "codex",
                &json!({"session_id": id, "hook_event_name": event, "cwd": "/a/web"}),
                now,
            )
            .unwrap();
        }
        let mut sessions = hooked(&store, "codex", &threads, now);
        sort(&mut sessions);
        assert_eq!(sessions[0].title.as_deref(), Some("Fix tests"));
        assert_eq!(sessions[0].state, SessionState::NeedsYou);
        assert_eq!(sessions[1].state, SessionState::Working);
        assert_eq!(
            hooked(&store, "codex", &threads, now + Duration::minutes(31))[1].state,
            SessionState::Unknown
        );
    }

    #[test]
    fn agy_rows_parse_and_noise_is_skipped() {
        let text = "Saved conversations: 2 (total 1 MB)\n\nID  SIZE  MODIFIED  STATUS  TITLE\n\
            ab037793-67c5-434e-a1fd-4f0bb8acb47e  992.0 KB  2026-11-26 13:45  idle    API cleanup job\n\
            265aa09b-4cc8-42e5-8d3a-4a8fb9287641  768.0 KB  2026-11-26 13:51  active  (untitled)\n\
            Showing 2 of 36 conversations (use --limit 0 to show all).\n";
        let list = parse_agy_conversations(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].title.as_deref(), Some("API cleanup job"));
        assert_eq!(
            (list[1].title.as_ref(), list[1].state),
            (None, SessionState::Idle)
        );
    }

    #[test]
    fn copilot_sessions_parse() {
        let list = parse_copilot_sessions(&json!({"sessions": [
            {"sessionId": "a", "name": "Fix CI", "modifiedTime": "2026-12-19T15:07:05.247Z", "isRemote": false, "context": {"cwd": "/a/site"}},
            {"sessionId": "b", "isRemote": true}, {"name": "no id"}]}));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].project.as_deref(), Some("site"));
        assert!(list[0].last_activity.is_some());
    }
}
