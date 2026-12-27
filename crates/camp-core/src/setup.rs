//! Connecting CAMP to a tool's settings: always previewed, backed up and
//! reversible, and never touching what the user already has there.

use crate::store::{Store, read_json, write_atomic, write_json};
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Claude,
    Codex,
    Copilot,
    Agy,
}

const CODEX_EVENTS: [&str; 7] = [
    "SessionStart",
    "UserPromptSubmit",
    "PermissionRequest",
    "PostToolUse",
    "Stop",
    "Interrupt",
    "SessionEnd",
];
const COPILOT_EVENTS: [&str; 7] = [
    "SessionStart",
    "UserPromptSubmit",
    "PostToolUse",
    "PostToolUseFailure",
    "Notification",
    "Stop",
    "SessionEnd",
];
/// The name of CAMP's entry in Antigravity's hooks file.
const AGY_HOOK: &str = "camp";
const ORIGINAL_STATUSLINE: &str = "claude-statusline-original.json";

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Claude, Tool::Codex, Tool::Copilot, Tool::Agy];

    pub fn id(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Codex => "codex",
            Tool::Copilot => "copilot",
            Tool::Agy => "agy",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id)
    }

    fn marker(self) -> &'static str {
        match self {
            Tool::Claude => "ingest claude-statusline",
            Tool::Codex => "ingest codex-hook",
            Tool::Copilot => "ingest copilot-hook",
            Tool::Agy => "ingest agy-hook",
        }
    }

    pub fn settings_path(self) -> Result<PathBuf> {
        Ok(match self {
            Tool::Claude => claude_dir()?.join("settings.json"),
            Tool::Codex => codex_dir()?.join("hooks.json"),
            // Copilot reads every file in this folder, so CAMP keeps its own.
            Tool::Copilot => copilot_dir()?.join("hooks").join("camp.json"),
            Tool::Agy => crate::config::home()?.join(".gemini/config/hooks.json"),
        })
    }
}

pub fn claude_dir() -> Result<PathBuf> {
    dir("CLAUDE_CONFIG_DIR", ".claude")
}

pub fn codex_dir() -> Result<PathBuf> {
    dir("CODEX_HOME", ".codex")
}

pub fn copilot_dir() -> Result<PathBuf> {
    dir("COPILOT_HOME", ".copilot")
}

fn dir(variable: &str, default: &str) -> Result<PathBuf> {
    match std::env::var_os(variable).filter(|v| !v.is_empty()) {
        Some(dir) => Ok(dir.into()),
        None => Ok(crate::config::home()?.join(default)),
    }
}

/// What will change, in words the user can check before agreeing.
pub struct Plan {
    pub tool: Tool,
    pub path: PathBuf,
    pub summary: String,
    pub change: String,
    settings: Value,
    original: Option<Value>,
}

pub fn is_installed(tool: Tool) -> bool {
    let Ok(path) = tool.settings_path() else {
        return false;
    };
    let Some(settings) = read_json::<Value>(&path) else {
        return false;
    };
    ours(tool, &settings)
}

fn ours(tool: Tool, settings: &Value) -> bool {
    commands(tool, settings)
        .iter()
        .any(|c| c.contains(tool.marker()))
}

/// Every command string in the part of the settings CAMP writes to.
fn commands(tool: Tool, settings: &Value) -> Vec<&str> {
    fn collect<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
        match value {
            Value::Object(map) => {
                for (key, value) in map {
                    match value.as_str() {
                        Some(text) if ["command", "bash"].contains(&key.as_str()) => {
                            found.push(text);
                        }
                        _ => collect(value, found),
                    }
                }
            }
            Value::Array(list) => list.iter().for_each(|v| collect(v, found)),
            _ => {}
        }
    }
    let part = match tool {
        Tool::Claude => &settings["statusLine"],
        Tool::Codex | Tool::Copilot => &settings["hooks"],
        Tool::Agy => &settings[AGY_HOOK],
    };
    let mut found = Vec::new();
    collect(part, &mut found);
    found
}

fn load(path: &Path) -> Result<Value> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let value: Value = serde_json::from_slice(&bytes).with_context(|| {
                format!(
                    "{} is not valid JSON, so CAMP left it alone",
                    path.display()
                )
            })?;
            if !value.is_object() {
                bail!(
                    "{} is not a JSON object, so CAMP left it alone",
                    path.display()
                );
            }
            Ok(value)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Map::new())),
        Err(error) => Err(error.into()),
    }
}

/// `camp` lives beside whichever CAMP program is running.
pub fn camp_binary() -> Result<PathBuf> {
    let name = if cfg!(windows) { "camp.exe" } else { "camp" };
    let path = std::env::current_exe()?.with_file_name(name);
    if !path.is_file() {
        bail!("the camp command is missing from {}", path.display());
    }
    Ok(path)
}

fn quote(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

pub fn plan_install(tool: Tool, camp: &Path) -> Result<Plan> {
    let path = tool.settings_path()?;
    let settings = load(&path)?;
    let command = format!("{} {}", quote(camp), tool.marker());
    match tool {
        Tool::Claude => plan_claude(path, settings, &command),
        Tool::Codex => plan_codex(path, settings, &command),
        Tool::Copilot => plan_copilot(path, &command),
        Tool::Agy => plan_agy(path, settings, &command),
    }
}

fn plan_copilot(path: PathBuf, command: &str) -> Result<Plan> {
    let hook = json!({"type": "command", "bash": command, "powershell": format!("& {command}"), "timeoutSec": 5});
    let hooks: Map<String, Value> = COPILOT_EVENTS
        .iter()
        .map(|event| ((*event).to_owned(), json!([hook])))
        .collect();
    let change = format!(
        "A new file, for {}:\n{}",
        COPILOT_EVENTS.join(", "),
        serde_json::to_string_pretty(&hook)?
    );
    Ok(Plan {
        tool: Tool::Copilot,
        path,
        summary: "Copilot will tell CAMP when a session starts, works, needs you or stops. This applies to sessions you start from now on.".into(),
        change,
        settings: json!({"version": 1, "hooks": hooks}),
        original: None,
    })
}

fn plan_agy(path: PathBuf, mut settings: Value, command: &str) -> Result<Plan> {
    if settings.get(AGY_HOOK).is_some() && !ours(Tool::Agy, &settings) {
        bail!(
            "{} already has a hook named \"{AGY_HOOK}\", so CAMP left it alone",
            path.display()
        );
    }
    let hook = json!({"type": "command", "command": command, "timeout": 5});
    // Antigravity has no event for approvals; its question tool is the one
    // moment it reports that it waits for the user.
    let question = json!([{"matcher": "ask_question", "hooks": [hook]}]);
    let entry = json!({
        "SessionStart": [hook], "PreInvocation": [hook],
        "PreToolUse": question, "PostToolUse": question,
        "Stop": [hook]
    });
    let change = format!(
        "Added as \"{AGY_HOOK}\", for SessionStart, PreInvocation, Stop and the ask_question tool:\n{}",
        serde_json::to_string_pretty(&hook)?
    );
    settings[AGY_HOOK] = entry;
    Ok(Plan {
        tool: Tool::Agy,
        path,
        summary: "Antigravity will tell CAMP when a conversation works, asks you a question or stops. It has no signal for approvals, so those show as working.".into(),
        change,
        settings,
        original: None,
    })
}

fn plan_claude(path: PathBuf, mut settings: Value, command: &str) -> Result<Plan> {
    let current = settings.get("statusLine").cloned().filter(|s| !s.is_null());
    let ours = current.as_ref().is_some_and(|s| {
        s["command"]
            .as_str()
            .is_some_and(|c| c.contains(Tool::Claude.marker()))
    });
    if current.as_ref().is_some_and(|s| !s["command"].is_string()) {
        bail!(
            "the status line in {} has a form CAMP does not know, so CAMP left it alone",
            path.display()
        );
    }
    let mut line = current
        .clone()
        .unwrap_or_else(|| json!({"type": "command"}));
    line["command"] = command.into();
    let change = format!("\"statusLine\": {}", serde_json::to_string_pretty(&line)?);
    settings["statusLine"] = line;
    let original = current.filter(|_| !ours);
    let summary = if original.is_some() {
        "Claude Code will hand its usage numbers to CAMP. Your own status line keeps working through it."
    } else {
        "Claude Code will hand its usage numbers to CAMP. Nothing new appears in your terminal."
    };
    Ok(Plan {
        tool: Tool::Claude,
        path,
        summary: summary.into(),
        change,
        settings,
        original,
    })
}

fn plan_codex(path: PathBuf, mut settings: Value, command: &str) -> Result<Plan> {
    strip_codex(&mut settings);
    let hooks = settings
        .as_object_mut()
        .context("not an object")?
        .entry("hooks")
        .or_insert_with(|| json!({}));
    let hooks = hooks.as_object_mut().with_context(|| {
        format!(
            "the hooks in {} have a form CAMP does not know",
            path.display()
        )
    })?;
    let group = json!({"hooks": [{"type": "command", "command": command, "timeout": 5}]});
    for event in CODEX_EVENTS {
        // Added last, so hooks already trusted keep their position.
        hooks
            .entry(event)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .with_context(|| format!("the {event} hooks have a form CAMP does not know"))?
            .push(group.clone());
    }
    let change = format!(
        "Added to {}:\n{}",
        CODEX_EVENTS.join(", "),
        serde_json::to_string_pretty(&group)?
    );
    let summary = "Codex will tell CAMP when a session starts, works, needs approval or stops. Codex asks you to trust the new hooks: run /hooks in Codex once.";
    Ok(Plan {
        tool: Tool::Codex,
        path,
        summary: summary.into(),
        change,
        settings,
        original: None,
    })
}

fn strip_codex(settings: &mut Value) {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return;
    };
    hooks.retain(|_, groups| {
        let Some(groups) = groups.as_array_mut() else {
            return true;
        };
        let before = groups.len();
        for group in groups.iter_mut() {
            if let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut)
                && list.iter().any(is_ours)
            {
                list.retain(|h| !is_ours(h));
                if list.is_empty() {
                    *group = Value::Null;
                }
            }
        }
        groups.retain(|g| !g.is_null());
        before == 0 || !groups.is_empty()
    });
}

fn is_ours(hook: &Value) -> bool {
    hook["command"]
        .as_str()
        .is_some_and(|c| c.contains(Tool::Codex.marker()))
}

pub fn apply(plan: &Plan, store: &Store) -> Result<()> {
    backup(store, plan.tool, &plan.path)?;
    if let Some(original) = &plan.original {
        write_json(&store.path(ORIGINAL_STATUSLINE), original)?;
    } else if plan.tool == Tool::Claude && !is_installed(Tool::Claude) {
        let _ = std::fs::remove_file(store.path(ORIGINAL_STATUSLINE));
    }
    write_settings(&plan.path, &plan.settings)
}

/// Undo exactly what `apply` added. Returns false when there was nothing to undo.
pub fn remove(tool: Tool, store: &Store) -> Result<bool> {
    if !is_installed(tool) {
        return Ok(false);
    }
    let path = tool.settings_path()?;
    let mut settings = load(&path)?;
    backup(store, tool, &path)?;
    match tool {
        Tool::Copilot => {
            std::fs::remove_file(&path)?;
            return Ok(true);
        }
        Tool::Agy => {
            settings
                .as_object_mut()
                .context("not an object")?
                .shift_remove(AGY_HOOK);
        }
        Tool::Codex => strip_codex(&mut settings),
        Tool::Claude => match original_statusline(store) {
            Some(original) => settings["statusLine"] = original,
            None => {
                settings
                    .as_object_mut()
                    .context("not an object")?
                    .shift_remove("statusLine");
            }
        },
    }
    write_settings(&path, &settings)?;
    if tool == Tool::Claude {
        let _ = std::fs::remove_file(store.path(ORIGINAL_STATUSLINE));
    }
    Ok(true)
}

pub fn original_statusline(store: &Store) -> Option<Value> {
    read_json(&store.path(ORIGINAL_STATUSLINE))
}

fn write_settings(path: &Path, settings: &Value) -> Result<()> {
    write_atomic(
        path,
        format!("{}\n", serde_json::to_string_pretty(settings)?).as_bytes(),
    )
}

fn backup(store: &Store, tool: Tool, path: &Path) -> Result<()> {
    if path.exists() {
        let dir = store.path("backups");
        std::fs::create_dir_all(&dir)?;
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%3f");
        std::fs::copy(path, dir.join(format!("{}-{stamp}.json", tool.id())))
            .context("backing up your settings")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_keeps_other_settings_and_an_existing_line() {
        let settings = json!({"theme": "dark", "statusLine": {"type": "command", "command": "mine.sh", "padding": 2}});
        let plan = plan_claude("x".into(), settings, "'/camp' ingest claude-statusline").unwrap();
        assert_eq!(plan.settings["theme"], "dark");
        assert_eq!(plan.settings["statusLine"]["padding"], 2);
        assert_eq!(plan.original.unwrap()["command"], "mine.sh");
        let again = plan_claude(
            "x".into(),
            plan.settings,
            "'/camp2' ingest claude-statusline",
        )
        .unwrap();
        assert!(again.original.is_none(), "CAMP must never wrap itself");
    }

    #[test]
    fn codex_adds_after_existing_hooks_and_removes_cleanly() {
        let settings = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "mine.sh"}]}], "Empty": []}});
        let once = plan_codex("x".into(), settings.clone(), "'/camp' ingest codex-hook")
            .unwrap()
            .settings;
        assert_eq!(once["hooks"]["Stop"][0]["hooks"][0]["command"], "mine.sh");
        assert_eq!(once["hooks"]["Stop"].as_array().unwrap().len(), 2);
        let mut twice = plan_codex("x".into(), once.clone(), "'/camp' ingest codex-hook")
            .unwrap()
            .settings;
        assert_eq!(once, twice);
        strip_codex(&mut twice);
        assert_eq!(twice, settings);
    }

    #[test]
    fn agy_and_copilot_add_only_their_own_entry() {
        let settings = json!({"mine": {"Stop": [{"command": "mine.sh"}]}});
        let plan = plan_agy("x".into(), settings.clone(), "'/camp' ingest agy-hook").unwrap();
        assert_eq!(plan.settings["mine"], settings["mine"]);
        assert!(ours(Tool::Agy, &plan.settings) && !ours(Tool::Agy, &settings));
        assert!(plan_agy("x".into(), plan.settings, "'/camp2' ingest agy-hook").is_ok());
        assert!(plan_agy("x".into(), json!({"camp": {"Stop": []}}), "c").is_err());

        let plan = plan_copilot("x".into(), "'/camp' ingest copilot-hook").unwrap();
        assert!(ours(Tool::Copilot, &plan.settings));
        assert_eq!(plan.settings["version"], 1);
    }
}
