//! Limits, from each vendor's own CLI, API or status interface only (SPEC section 6).

use crate::config::Config;
use crate::ingest::{self, ClaudeLimits};
use crate::opencode::{self, iso};
use crate::process;
use crate::record::{Limit, ProviderRecord, ResetCredits, Source, Status, epoch, fraction};
use crate::rpc;
use crate::store::{Store, read_json};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::time::Duration;

/// Display order.
pub const ALL: [(&str, &str); 5] = [
    ("claude", "Claude"),
    ("codex", "Codex"),
    ("copilot", "Copilot"),
    ("opencode", "OpenCode"),
    ("agy", "Antigravity"),
];

/// Providers that are asked; Claude pushes its numbers instead.
pub const POLLED: [&str; 4] = ["codex", "copilot", "opencode", "agy"];

pub fn name(id: &str) -> &str {
    ALL.iter().find(|(i, _)| *i == id).map_or(id, |(_, n)| n)
}

/// Check one provider. Failure is a status on the record, never an error.
pub fn check(id: &str, store: &Store, config: &Config, now: DateTime<Utc>) -> ProviderRecord {
    let source = match id {
        "claude" => Source::Hook,
        "opencode" => Source::Api,
        _ => Source::Cli,
    };
    let blank = ProviderRecord::new(id, name(id), source, now);
    let Some(program) = process::find(config, id) else {
        return ProviderRecord {
            in_use: false,
            ..blank
        };
    };
    let mut record = match id {
        "claude" => claude(blank, store),
        "codex" => codex(blank, &program),
        "copilot" => copilot(blank, &program),
        "opencode" => opencode::limits(blank, config),
        "agy" => agy(blank, &program, store),
        _ => blank.trouble(Status::Unavailable, "Unknown provider."),
    };
    if let Some(previous) = store.record(id) {
        record.keep_from(&previous);
    }
    record.roll_over(now);
    record
}

// ---------------------------------------------------------------- Claude

fn claude(record: ProviderRecord, store: &Store) -> ProviderRecord {
    if let Some(data) = read_json::<ClaudeLimits>(&store.inbox(ingest::CLAUDE_LIMITS)) {
        return ProviderRecord {
            limits: data
                .windows
                .iter()
                .map(ingest::ClaudeWindow::limit)
                .collect(),
            limits_fetched_at: Some(data.received_at),
            ..record
        };
    }
    if crate::setup::is_installed(crate::setup::Tool::Claude) {
        record.trouble(Status::WaitingForData, "Send a message in Claude Code. Limits arrive with its first reply (Pro, Max and Ultra plans).")
    } else {
        record.trouble(
            Status::NeedsSetup,
            "Connect Claude Code's status line to see its limits.",
        )
    }
}

// ----------------------------------------------------------------- Codex

fn codex(record: ProviderRecord, program: &std::path::PathBuf) -> ProviderRecord {
    let answer = rpc::Client::codex(program)
        .and_then(|mut s| s.request("account/rateLimits/read", json!({})));
    match answer {
        Ok(result) => parse_codex(record, &result),
        Err(error) => {
            let text = error.to_string().to_lowercase();
            if text.contains("auth") || text.contains("login") {
                record.trouble(
                    Status::WaitingForAuth,
                    "Run `codex login` with a ChatGPT plan to see limits.",
                )
            } else {
                let mut record = record.trouble(
                    Status::Unavailable,
                    "Codex did not return its limits. CAMP will try again.",
                );
                record.retry_soon = text.contains("no answer");
                record
            }
        }
    }
}

pub fn parse_codex(mut record: ProviderRecord, result: &Value) -> ProviderRecord {
    let single = json!({"codex": result["rateLimits"]});
    let buckets = result["rateLimitsByLimitId"]
        .as_object()
        .filter(|b| !b.is_empty())
        .or_else(|| single.as_object());
    for (id, bucket) in buckets.into_iter().flatten() {
        let general = id == "codex";
        let scope = (!general).then(|| bucket["limitName"].as_str().unwrap_or(id).to_owned());
        for slot in ["primary", "secondary"] {
            let window = &bucket[slot];
            let Some(used) = window["usedPercent"].as_f64().and_then(fraction) else {
                continue;
            };
            let title = window_title(window["windowDurationMins"].as_i64().unwrap_or(0));
            let base = title.to_lowercase();
            record.limits.push(Limit {
                key: if general {
                    base
                } else {
                    format!("{base}:{id}")
                },
                title,
                scope: scope.clone(),
                used,
                resets_at: window["resetsAt"].as_i64().and_then(epoch),
            });
        }
        if let Some(plan) = bucket["planType"]
            .as_str()
            .filter(|_| general || record.plan.is_empty())
        {
            record.plan = capitalize(plan);
        }
    }
    record.limits.sort_by_key(|l| l.scope.is_some());
    record.account = result["accountId"].as_str().map(short_hash);
    let credits = &result["rateLimitResetCredits"];
    if let Some(available) = credits["availableCount"].as_u64() {
        let next_expires_at = credits["credits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["status"] == "available")
            .filter_map(|c| c["expiresAt"].as_i64().and_then(epoch))
            .min();
        record.reset_credits = Some(ResetCredits {
            available: available.min(999) as u32,
            next_expires_at,
        });
    }
    if record.limits.is_empty() {
        return record.trouble(Status::Unavailable, "Codex answered without any limits.");
    }
    record.limits_fetched_at = Some(record.updated_at);
    record
}

fn window_title(minutes: i64) -> String {
    match minutes {
        300 => "Session".into(),
        10_080 => "Weekly".into(),
        40_000..=45_000 => "Monthly".into(),
        m if m > 0 && m % 1440 == 0 => format!("{} days", m / 1440),
        m if m > 0 && m % 60 == 0 => format!("{} hours", m / 60),
        m if m > 0 => format!("{m} min"),
        _ => "Limit".into(),
    }
}

// --------------------------------------------------------------- Copilot

fn copilot(record: ProviderRecord, program: &std::path::PathBuf) -> ProviderRecord {
    let answer =
        rpc::Client::copilot(program).and_then(|mut c| c.request("account.getQuota", json!({})));
    match answer {
        Ok(result) => parse_copilot(record, &result),
        Err(error) => {
            let text = error.to_string().to_lowercase();
            if ["auth", "login", "log in", "sign in", "signed in"]
                .iter()
                .any(|w| text.contains(w))
            {
                record.trouble(
                    Status::WaitingForAuth,
                    "Run `copilot login` to see its limits.",
                )
            } else {
                let mut record = record.trouble(
                    Status::Unavailable,
                    "Copilot did not return its limits. CAMP will try again.",
                );
                record.retry_soon = text.contains("no answer");
                record
            }
        }
    }
}

/// Newer versions answer with meters, older ones with monthly snapshots.
pub fn parse_copilot(mut record: ProviderRecord, result: &Value) -> ProviderRecord {
    let mut add = |id: &str, title: &str, left: Option<f64>, unlimited: bool, resets: &Value| {
        let Some(left) = left.filter(|l| l.is_finite() && !unlimited) else {
            return;
        };
        let scope = match id {
            "premium_interactions" => None,
            "chat" => Some("Chat".to_owned()),
            "completions" => Some("Completions".to_owned()),
            other => Some(capitalize(&other.replace('_', " "))),
        };
        let base = title.to_lowercase();
        record.limits.push(Limit {
            key: match &scope {
                None => base,
                Some(_) => format!("{base}:{id}"),
            },
            title: title.into(),
            scope,
            used: (1.0 - left / 100.0).clamp(0.0, 1.0),
            resets_at: iso(resets),
        });
    };
    let meters = result["meters"].as_array().filter(|m| !m.is_empty());
    if let Some(meters) = meters {
        for meter in meters {
            add(
                meter["id"].as_str().unwrap_or("other"),
                meter["windowDisplayName"].as_str().unwrap_or("Monthly"),
                meter["percentRemaining"].as_f64(),
                meter["unlimited"] == true,
                &meter["resetsAt"],
            );
        }
    } else {
        for (id, quota) in result["quotaSnapshots"].as_object().into_iter().flatten() {
            let unlimited =
                quota["isUnlimitedEntitlement"] == true || quota["entitlementRequests"] == -1;
            add(
                id,
                "Monthly",
                quota["remainingPercentage"].as_f64(),
                unlimited,
                &quota["resetDate"],
            );
        }
    }
    let answered = meters.is_some() || result["quotaSnapshots"].is_object();
    record.limits.sort_by_key(|l| l.scope.is_some());
    if !answered {
        return record.trouble(Status::Unavailable, "Copilot answered without any limits.");
    }
    record.limits_fetched_at = Some(record.updated_at);
    record
}

// ------------------------------------------------------------------- agy

fn agy(record: ProviderRecord, program: &std::path::PathBuf, store: &Store) -> ProviderRecord {
    let mut command = process::command(program);
    command
        .args(["usage", "--json"])
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .current_dir(store.path("inbox"));
    // A signed-out agy opens a browser; a background check must not.
    if let Some(path) = without_browser(store) {
        command.env("PATH", path).env("BROWSER", "/usr/bin/true");
    }
    let out = match process::run(command, Duration::from_secs(60)) {
        Ok(out) => out,
        Err(_) => {
            let mut record = record.trouble(
                Status::Unavailable,
                "agy did not answer. CAMP will try again.",
            );
            record.retry_soon = true;
            return record;
        }
    };
    match serde_json::from_str::<Value>(&out.stdout) {
        Ok(value) if out.success && value["status"] == "SUCCESS" => parse_agy(record, &value),
        _ => {
            let text = format!("{}{}", out.stdout, out.stderr).to_lowercase();
            if [
                "authentication",
                "sign in",
                "log in",
                "login",
                "unauthenticated",
            ]
            .iter()
            .any(|w| text.contains(w))
            {
                record.trouble(Status::WaitingForAuth, "Run `agy login` to sign in.")
            } else {
                record.trouble(
                    Status::Unavailable,
                    "agy could not report usage. Version 1.5.22 or later is needed.",
                )
            }
        }
    }
}

#[cfg(unix)]
fn without_browser(store: &Store) -> Option<std::ffi::OsString> {
    let dir = store.path("no-browser");
    std::fs::create_dir_all(&dir).ok()?;
    for name in ["open", "xdg-open"] {
        let link = dir.join(name);
        if !link.exists() {
            std::os::unix::fs::symlink("/usr/bin/true", link).ok()?;
        }
    }
    let dirs = std::iter::once(dir).chain(std::env::split_paths(process::search_path()));
    std::env::join_paths(dirs).ok()
}

#[cfg(not(unix))]
fn without_browser(_: &Store) -> Option<std::ffi::OsString> {
    None
}

pub fn parse_agy(mut record: ProviderRecord, value: &Value) -> ProviderRecord {
    for group in value["command"]["data"]["groups"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let name = group["name"].as_str().unwrap_or("Models");
        let short = name.trim_end_matches(" Models").trim_end_matches(" models");
        let scope = (!name.starts_with("Gemini")).then(|| short.replace(" and ", " & "));
        for bucket in group["buckets"].as_array().into_iter().flatten() {
            let Some(left) = bucket["remaining_fraction"]
                .as_f64()
                .filter(|f| f.is_finite())
            else {
                continue;
            };
            let (key, title) = match bucket["window"].as_str() {
                Some("5h") => ("session", "Session"),
                Some("weekly") => ("weekly", "Weekly"),
                _ => continue,
            };
            let suffix = if scope.is_some() { ":other" } else { "" };
            record.limits.push(Limit {
                key: format!("{key}{suffix}"),
                title: title.into(),
                scope: scope.clone(),
                used: (1.0 - left).clamp(0.0, 1.0),
                resets_at: iso(&bucket["reset_time"]),
            });
        }
    }
    record
        .limits
        .sort_by_key(|l| (l.scope.is_some(), l.key.starts_with("weekly")));
    if record.limits.is_empty() {
        return record.trouble(Status::Unavailable, "agy answered without any limits.");
    }
    record.limits_fetched_at = Some(record.updated_at);
    record
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// FNV-1a: tells accounts apart without storing who they are.
fn short_hash(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank(id: &str) -> ProviderRecord {
        ProviderRecord::new(id, name(id), Source::Cli, Utc::now())
    }

    #[test]
    fn codex_reads_every_bucket_and_credit() {
        let value = json!({
            "accountId": "acct",
            "rateLimits": {"primary": {"usedPercent": 99, "windowDurationMins": 300}},
            "rateLimitsByLimitId": {
                "codex_other": {"limitName": "Mini", "primary": {"usedPercent": 42, "windowDurationMins": 60, "resetsAt": 1798235787}},
                "codex": {"planType": "plus",
                    "primary": {"usedPercent": 1, "windowDurationMins": 300, "resetsAt": 1798235787},
                    "secondary": {"usedPercent": 47, "windowDurationMins": 10080, "resetsAt": 1798342366}}
            },
            "rateLimitResetCredits": {"availableCount": 2, "credits": [
                {"status": "available", "expiresAt": 1784246400}, {"status": "available", "expiresAt": null}]}
        });
        let r = parse_codex(blank("codex"), &value);
        let keys: Vec<_> = r.limits.iter().map(|l| l.key.as_str()).collect();
        assert_eq!(keys, ["session", "weekly", "1 hours:codex_other"]);
        assert_eq!(r.limits[1].used, 0.47);
        assert_eq!(r.plan, "Plus");
        assert_eq!(r.reset_credits.unwrap().available, 2);
        assert!(!r.account.unwrap().contains("acct"));
    }

    #[test]
    fn codex_skips_bad_numbers_not_the_record() {
        let value = json!({"rateLimits": {"primary": {"usedPercent": "x"}, "secondary": {"usedPercent": 250, "windowDurationMins": 10080}}});
        let r = parse_codex(blank("codex"), &value);
        assert_eq!(r.limits.len(), 1);
        assert_eq!(r.limits[0].used, 1.0);
        assert_eq!(
            parse_codex(blank("codex"), &json!({})).status,
            Status::Unavailable
        );
    }

    #[test]
    fn copilot_reads_snapshots_and_meters() {
        let old = json!({"quotaSnapshots": {
            "chat": {"isUnlimitedEntitlement": true, "remainingPercentage": 100},
            "premium_interactions": {"isUnlimitedEntitlement": false, "entitlementRequests": 200, "remainingPercentage": 25, "resetDate": "2027-01-01T00:00:00.000Z"}}});
        let r = parse_copilot(blank("copilot"), &old);
        assert_eq!(r.limits.len(), 1);
        assert_eq!(
            (r.limits[0].key.as_str(), r.limits[0].used),
            ("monthly", 0.75)
        );
        let new = json!({"meters": [
            {"id": "premium_interactions", "percentRemaining": 90, "unlimited": false, "windowDisplayName": "Weekly"},
            {"id": "chat", "percentRemaining": null, "unlimited": false}], "quotaSnapshots": {}});
        let r = parse_copilot(blank("copilot"), &new);
        assert_eq!(r.limits.len(), 1);
        assert_eq!(r.limits[0].title, "Weekly");
        assert_eq!(
            parse_copilot(blank("copilot"), &json!({})).status,
            Status::Unavailable
        );
    }

    #[test]
    fn agy_turns_remaining_into_used() {
        let value = json!({"command": {"data": {"groups": [
            {"name": "Claude and GPT models", "buckets": [{"window": "weekly", "remaining_fraction": 0.5, "reset_time": "2026-12-26T10:42:00Z"}]},
            {"name": "Gemini Models", "buckets": [{"window": "weekly", "remaining_fraction": 1}, {"window": "5h", "remaining_fraction": 0.75}]}
        ]}}});
        let r = parse_agy(blank("agy"), &value);
        assert_eq!(r.limits[0].key, "session");
        assert_eq!(r.limits[0].used, 0.25);
        assert_eq!(r.limits[1].resets_at, None);
        assert_eq!(r.limits[2].scope.as_deref(), Some("Claude & GPT"));
    }

    #[test]
    fn a_failed_check_keeps_old_numbers_and_elapsed_windows_empty() {
        let now = Utc::now();
        let mut old = blank("codex");
        old.limits_fetched_at = Some(now);
        old.limits.push(Limit {
            key: "session".into(),
            title: "Session".into(),
            scope: None,
            used: 0.9,
            resets_at: Some(now),
        });
        let mut new = blank("codex").trouble(Status::Unavailable, "down");
        new.keep_from(&old);
        assert!(new.limits_stale);
        assert_eq!(new.limits[0].used, 0.9);
        new.roll_over(now);
        assert_eq!((new.limits[0].used, new.limits[0].resets_at), (0.0, None));

        let mut other = blank("codex").trouble(Status::Unavailable, "down");
        other.account = Some("someone else".into());
        other.keep_from(&old);
        assert!(other.limits.is_empty());
    }
}
