mod colour;
mod screen;
mod table;

use anyhow::{Context, Result, bail};
use camp_core::config::{Config, Resets};
use camp_core::engine::{self, Freshness, Reason, Snapshot, Watcher};
use camp_core::providers::{self, ALL};
use camp_core::record::{ProviderRecord, Session, SessionState, Status};
use camp_core::setup::{self, Tool};
use camp_core::store::Store;
use camp_core::{ingest, opencode, process, view};
use chrono::Utc;
use clap::builder::PossibleValuesParser;
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;
use screen::Screen;
use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;
use table::Align::{Left, Right};

const EXAMPLES: &str = "\
Examples:
  camp                        Limits, and the agents that are working or need you
  camp limits codex           One provider: claude, codex, copilot, opencode or agy
  camp limits --json          The same numbers for scripts
  camp sessions --all         Idle and recent sessions too
  camp resets at              Show resets as a clock time, in the app too
  camp setup claude           Connect Claude's limits; the change is shown first
  camp setup codex --remove   Disconnect again
  camp watch                  Keep checking and print alerts

Tab completion, for ~/.zshrc after compinit:
  eval \"$(camp completions zsh)\"";

/// Your coding agents at a glance: limits and sessions.
///
/// Without a command, camp prints both.
#[derive(Parser)]
#[command(name = "camp", version, after_help = EXAMPLES)]
struct Cli {
    #[command(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show how much of each limit is used
    Limits {
        /// Only this provider
        #[arg(value_parser = PossibleValuesParser::new(ALL.map(|(id, _)| id)))]
        provider: Option<String>,
        /// Print JSON for scripts
        #[arg(long)]
        json: bool,
        /// Ask the providers now instead of using recent numbers
        #[arg(long)]
        refresh: bool,
    },
    /// Show the agents that are working or need you
    Sessions {
        /// Idle and recent sessions too
        #[arg(long)]
        all: bool,
        /// Print JSON for scripts, always with every session
        #[arg(long)]
        json: bool,
    },
    /// Keep checking and print alerts as they happen
    Watch,
    /// Connect CAMP to a tool, or disconnect it
    Setup {
        tool: ToolArg,
        /// Undo what setup added
        #[arg(long)]
        remove: bool,
        /// Do not ask for confirmation
        #[arg(long)]
        yes: bool,
    },
    /// Show resets as time left (in) or as a clock time (at), here and in the app
    Resets { style: ResetsArg },
    /// Explain what CAMP found and what is missing
    Doctor,
    /// Print a completion script for your shell
    Completions { shell: Shell },
}

#[derive(Clone, Copy, ValueEnum)]
enum ResetsArg {
    /// Time left, such as 2h 10m
    In,
    /// Local clock time, such as 14:30
    At,
}

#[derive(Clone, Copy, ValueEnum)]
enum ToolArg {
    /// Limits, through Claude Code's status line
    Claude,
    /// Live sessions, through hooks
    Codex,
    /// Live sessions, through hooks
    Copilot,
    /// Live sessions, through hooks
    Agy,
    /// Go limits, with an API key kept in your keychain
    Opencode,
}

fn main() -> ExitCode {
    // For the hooks CAMP installs. Kept out of clap, so out of help and completions.
    let args: Vec<_> = std::env::args().skip(1).take(2).collect();
    if let [command, source] = &args[..]
        && command == "ingest"
    {
        return ingest(source);
    }
    let cli = Cli::parse();
    // Needs no settings, so a broken file cannot break the user's shell.
    if let Some(Cmd::Completions { shell }) = cli.command {
        clap_complete::generate(shell, &mut Cli::command(), "camp", &mut std::io::stdout());
        return ExitCode::SUCCESS;
    }
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        // The reader went away, as in `camp | head`.
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("camp: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let mut config = Config::load()?;
    let store = Store::open_default()?;
    let mut out = std::io::stdout().lock();
    match cli.command {
        None => {
            refresh(&store, &config, None, false);
            let now = Utc::now();
            let snapshot = Watcher::new(store).snapshot(&config, now, true);
            let screen = Screen::find();
            let text = overview(&snapshot, &config, screen, colour::wanted());
            write!(out, "{text}")?;
        }
        Some(Cmd::Limits {
            provider,
            json,
            refresh: force,
        }) => {
            refresh(&store, &config, provider.as_deref(), force);
            let records = config
                .providers()
                .into_iter()
                .filter(|id| provider.as_deref().is_none_or(|p| p == *id))
                .filter_map(|id| {
                    if !providers::pushes(id) {
                        store.record(id)
                    } else {
                        Some(providers::check(id, &store, &config, Utc::now()))
                    }
                })
                .map(|mut r| {
                    r.roll_over(Utc::now());
                    r
                })
                .filter(|r| r.in_use)
                .collect();
            let snapshot = Snapshot {
                records,
                sessions: Vec::new(),
            };
            if json {
                writeln!(out, "{}", serde_json::to_string_pretty(&snapshot.records)?)?;
            } else {
                let (table, notes) = limits_table(&snapshot.records, &config, Screen::find());
                write!(out, "{table}{notes}")?;
            }
        }
        Some(Cmd::Sessions { all, json }) => {
            let snapshot = Watcher::new(store).snapshot(&config, Utc::now(), true);
            if json {
                let value = serde_json::json!({"schemaVersion": camp_core::record::SCHEMA_VERSION, "sessions": snapshot.sessions});
                writeln!(out, "{}", serde_json::to_string_pretty(&value)?)?;
            } else {
                let mut table = sessions_table(&snapshot.sessions, all, Screen::find());
                if colour::wanted() {
                    table = colour::ticks(&table);
                }
                write!(out, "{table}")?;
            }
        }
        Some(Cmd::Watch) => {
            drop(out);
            watch(store)?;
        }
        Some(Cmd::Setup { tool, remove, yes }) => {
            drop(out);
            let tool = match tool {
                ToolArg::Claude => Tool::Claude,
                ToolArg::Codex => Tool::Codex,
                ToolArg::Copilot => Tool::Copilot,
                ToolArg::Agy => Tool::Agy,
                ToolArg::Opencode => return opencode_key(config, remove),
            };
            connect(&store, tool, remove, yes)?;
        }
        Some(Cmd::Resets { style }) => {
            let (resets, example) = match style {
                ResetsArg::In => (Resets::In, "Resets in 2h 10m"),
                ResetsArg::At => (Resets::At, "Resets at 14:30"),
            };
            config.resets = resets;
            config.save()?;
            writeln!(
                out,
                "Limits now read like \"{example}\", here and in the app."
            )?;
        }
        Some(Cmd::Doctor) => write!(out, "{}", doctor(&store, &config))?,
        Some(Cmd::Completions { .. }) => {
            unreachable!("handled before the config is read")
        }
    }
    Ok(())
}

/// Ask providers that are due, unless the app is already doing so.
fn refresh(store: &Store, config: &Config, only: Option<&str>, force: bool) {
    let Some(_lock) = store.try_lock() else {
        if force {
            eprintln!(
                "The CAMP app is running and keeps these numbers fresh; use its refresh button to ask now."
            );
        }
        return;
    };
    let mut due = if force {
        ALL.map(|(id, _)| id).to_vec()
    } else {
        Freshness::default().stale(store, config, Utc::now(), |_| Some(Reason::Look))
    };
    due.retain(|id| only.is_none_or(|o| o == *id));
    engine::poll(store, config, &due);
}

/// How much detail the limits table has room for.
#[derive(Clone, Copy)]
struct Detail {
    /// Cells in the usage bar; without one the percentage has to do.
    bar: Option<usize>,
    /// `5h` and `7d` for Session and Weekly.
    short: bool,
    resets: bool,
    /// Longest provider name.
    name: usize,
}

const USUAL_BAR: usize = 20;
const WIDEST_BAR: usize = 40;
const NARROWEST_BAR: usize = 8;

impl Detail {
    const USUAL: Self = Self {
        bar: Some(USUAL_BAR),
        short: false,
        resets: true,
        name: usize::MAX,
    };

    /// From roomy to cramped. The first that fits is used.
    fn choices() -> impl Iterator<Item = Self> {
        let bars = |max: usize, short| {
            (NARROWEST_BAR..=max).rev().map(move |cells| Self {
                bar: Some(cells),
                short,
                ..Self::USUAL
            })
        };
        let plain = Self {
            bar: None,
            short: true,
            ..Self::USUAL
        };
        let no_resets = Self {
            resets: false,
            ..plain
        };
        bars(WIDEST_BAR, false)
            .chain(bars(USUAL_BAR, true))
            .chain([plain, no_resets])
            .chain((4..11).rev().map(move |name| Self { name, ..no_resets }))
    }
}

/// The table and the notes below it.
fn limits_table(
    records: &[ProviderRecord],
    config: &Config,
    screen: Option<Screen>,
) -> (String, String) {
    if records.is_empty() {
        let text = "No agents found. Run `camp doctor` to see what CAMP looked for.\n";
        return (String::new(), text.into());
    }
    let mut notes = String::new();
    for record in records.iter().filter(|r| !r.help.is_empty()) {
        notes += &format!("{}: {}\n", record.name, record.help);
        if record.status == Status::NeedsSetup {
            notes += &format!("  Run: camp setup {}\n", record.id);
        }
    }
    let Some(screen) = screen else {
        return (draw_limits(records, config, Detail::USUAL), notes);
    };
    let mut table = String::new();
    for detail in Detail::choices() {
        table = draw_limits(records, config, detail);
        if table::width(&table) <= screen.width {
            break;
        }
    }
    (table, notes)
}

fn draw_limits(records: &[ProviderRecord], config: &Config, detail: Detail) -> String {
    let now = Utc::now();
    let mut rows = Vec::new();
    for record in records {
        if !rows.is_empty() {
            rows.push(Vec::new());
        }
        let name = table::shorten(&record.name, detail.name);
        for (i, limit) in record.limits.iter().enumerate() {
            let first = |text: String| if i == 0 { text } else { String::new() };
            rows.push(vec![
                first(name.clone()),
                if detail.short {
                    view::short_window(limit)
                } else {
                    match &limit.scope {
                        Some(scope) => format!("{} ({scope})", limit.title),
                        None => limit.title.clone(),
                    }
                },
                table::meter(limit.used, detail.bar.unwrap_or(0)),
                format!("{}%", (limit.used * 100.0).round()),
                limit
                    .resets_at
                    .map_or("-".into(), |at| view::resets(at, now, config.resets)),
                first(view::note(record, now)),
            ]);
        }
        if record.limits.is_empty() {
            let why = match (record.status, detail.short) {
                (Status::Ok, _) => "none",
                (_, true) => "-",
                (_, false) => "no data yet",
            };
            let mut row = vec![name, why.into()];
            row.resize(6, "-".into());
            row[5].clear();
            rows.push(row);
        }
    }
    let resets = match (detail.bar, config.resets) {
        (None, _) => "Resets",
        (_, Resets::In) => "Resets in",
        (_, Resets::At) => "Resets at",
    };
    let noted = rows.iter().any(|r| r.get(5).is_some_and(|n| !n.is_empty()));
    let columns = [
        (true, ("Provider", Left)),
        (true, (if detail.short { "Per" } else { "Window" }, Left)),
        (detail.bar.is_some(), ("Usage", Left)),
        (true, ("Used", Right)),
        (detail.resets, (resets, Right)),
        (detail.resets && noted, ("Note", Left)),
    ];
    pick(&columns, rows)
}

/// Draw only the columns that are wanted.
fn pick(columns: &[(bool, (&str, table::Align))], rows: Vec<Vec<String>>) -> String {
    let rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .zip(columns)
                .filter(|(_, (wanted, _))| *wanted)
                .map(|(cell, _)| cell)
                .collect()
        })
        .collect();
    let columns: Vec<_> = columns.iter().filter(|c| c.0).map(|c| c.1).collect();
    table::render(&columns, &rows)
}

const USUAL_TASK: usize = 44;
const WIDEST_TASK: usize = 72;

fn sessions_table(sessions: &[Session], all: bool, screen: Option<Screen>) -> String {
    let sessions: Vec<_> = sessions.iter().filter(|s| all || s.is_active()).collect();
    if sessions.is_empty() {
        let what = if all {
            "recent sessions"
        } else {
            "agents working"
        };
        return format!("No {what}.\n");
    }
    let Some(screen) = screen else {
        return draw_sessions(&sessions, USUAL_TASK, 3);
    };
    // The task gives way first, then the agent, the time and the project's tail.
    let choices = (8..=WIDEST_TASK)
        .rev()
        .map(|task| (task, 3))
        .chain((0..3).rev().map(|extras| (0, extras)));
    let mut table = String::new();
    for (task, extras) in choices {
        table = draw_sessions(&sessions, task, extras);
        if table::width(&table) <= screen.width {
            break;
        }
    }
    table
}

fn draw_sessions(sessions: &[&Session], task: usize, extras: usize) -> String {
    let now = Utc::now();
    let project = if extras == 0 { 12 } else { 24 };
    let rows = sessions
        .iter()
        .map(|s| {
            let text = s.waiting_for.as_ref().or(s.title.as_ref());
            let text: String = text
                .into_iter()
                .flat_map(|t| t.chars())
                .filter(|c| !c.is_control())
                .collect();
            vec![
                view::state(s).to_owned(),
                table::shorten(s.project.as_deref().unwrap_or_default(), project),
                providers::name(&s.harness).to_owned(),
                table::shorten(&text, task),
                match s.state {
                    SessionState::Done => String::new(),
                    _ => view::ago(s.last_activity, now),
                },
            ]
        })
        .collect();
    let columns = [
        (true, ("State", Left)),
        (true, ("Project", Left)),
        (extras >= 2, ("Agent", Left)),
        (extras >= 3, ("Task", Left)),
        (extras >= 1, ("Active", Right)),
    ];
    pick(&columns, rows)
}

/// Everything at once: what plain `camp` prints.
fn overview(snapshot: &Snapshot, config: &Config, screen: Option<Screen>, colour: bool) -> String {
    let (mut limits, notes) = limits_table(&snapshot.records, config, screen);
    let mut sessions = sessions_table(&snapshot.sessions, false, screen);
    if let Some(screen) = screen {
        // The robot keeps to the limits table's edge, unless that is too tight.
        // Short of room it goes quiet, and then moves below.
        let table = table::width(&limits).min(screen.width);
        let plain = sessions.clone();
        let own = plain.lines().map(|l| l.chars().count()).max().unwrap_or(0);
        for (speaks, room) in [(true, 38), (false, 18)] {
            let art = screen::robot(&snapshot.sessions, speaks);
            for edge in [table, (own + room).min(screen.width)] {
                if sessions == plain {
                    sessions = screen::beside(&plain, &art, edge);
                }
            }
        }
        if sessions == plain {
            let fits = |art: &Vec<String>| art.iter().all(|l| l.chars().count() <= screen.width);
            let art = Some(screen::robot(&snapshot.sessions, true))
                .filter(fits)
                .unwrap_or_else(|| screen::robot(&snapshot.sessions, false));
            sessions += &format!("\n{}\n", art.join("\n"));
        }
        // On a short terminal, lines between providers go before content does.
        let lines = |text: &str| text.lines().count();
        if lines(&limits) + lines(&notes) + lines(&sessions) + 3 > screen.height {
            limits = without_inner_rules(&limits);
        }
    }
    // Without a screen there is no robot to colour.
    if colour && screen.is_some() {
        sessions = paint_robot(&sessions, &snapshot.sessions);
    }
    if colour {
        sessions = colour::ticks(&sessions);
    }
    format!(
        "{}\n{limits}{notes}\n{sessions}",
        view::summary(&snapshot.sessions)
    )
}

/// The robot takes the colour of its mood, whether or not it has room to speak.
fn paint_robot(text: &str, sessions: &[Session]) -> String {
    let any = |state| sessions.iter().any(|s| s.state == state);
    let code = if any(SessionState::NeedsYou) {
        colour::ORANGE
    } else if any(SessionState::Working) || any(SessionState::Done) {
        colour::GREEN
    } else {
        colour::DIM
    };
    let spoken = screen::robot(sessions, true);
    let silent = screen::robot(sessions, false);
    let art = match spoken
        .iter()
        .all(|a| text.lines().any(|l| l.ends_with(a.trim_end())))
    {
        true => spoken,
        false => silent,
    };
    colour::art(text, &art, code)
}

fn without_inner_rules(table: &str) -> String {
    let lines: Vec<_> = table.lines().collect();
    let last = lines.len().saturating_sub(1);
    lines
        .iter()
        .enumerate()
        .filter(|(i, line)| *i <= 2 || *i == last || !line.starts_with('+'))
        .map(|(_, line)| format!("{line}\n"))
        .collect()
}

fn watch(store: Store) -> Result<()> {
    let _lock = store
        .try_lock()
        .context("CAMP is already watching in another process")?;
    let mut watcher = Watcher::new(store.clone());
    let mut limits = Freshness::default();
    // Everything once, then only the agents there is news about.
    let mut about: Vec<String> = ALL.map(|(id, _)| id.into()).to_vec();
    let mut reason = Reason::Look;
    eprintln!("Watching. Press Ctrl+C to stop.");
    loop {
        let config = Config::load()?;
        let due = limits.stale(&store, &config, Utc::now(), |id| {
            about.iter().any(|a| a == id).then_some(reason)
        });
        limits.poll(&store, &config, &due);
        reason = Reason::News;
        let now = Utc::now();
        let mut snapshot = watcher.snapshot(&config, now, false);
        let alerts = watcher.alerts(&mut snapshot, &config, now);
        about = alerts.iter().map(|a| a.provider.clone()).collect();
        for alert in alerts {
            println!(
                "{}  {}. {}",
                chrono::Local::now().format("%H:%M"),
                alert.title,
                alert.body
            );
        }
        std::thread::sleep(std::time::Duration::from_secs(15));
    }
}

fn connect(store: &Store, tool: Tool, remove: bool, yes: bool) -> Result<()> {
    let name = providers::name(tool.id());
    if remove {
        let done = setup::remove(tool, store)?;
        println!(
            "{}",
            if done {
                format!("Disconnected {name}. Your other settings are unchanged.")
            } else {
                format!("{name} was not connected.")
            }
        );
        return Ok(());
    }
    let plan = setup::plan_install(tool, &setup::camp_binary()?)?;
    writeln!(
        std::io::stdout(),
        "{}\n\nFile: {}\n{}\n",
        plan.summary,
        plan.path.display(),
        plan.change
    )?;
    if !yes {
        if !std::io::stdin().is_terminal() {
            bail!("nothing changed; pass --yes to confirm without a prompt");
        }
        print!("Make this change? [y/N] ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            println!("Nothing changed.");
            return Ok(());
        }
    }
    setup::apply(&plan, store)?;
    println!(
        "Connected {name}. Undo with: camp setup {} --remove",
        tool.id()
    );
    Ok(())
}

/// The key is read from stdin so it never lands in the shell's history.
fn opencode_key(mut config: Config, remove: bool) -> Result<()> {
    if remove {
        opencode::forget_key()?;
        config.opencode_go = false;
        config.save()?;
        println!("Removed the OpenCode key from your keychain.");
        return Ok(());
    }
    let mut key = String::new();
    if std::io::stdin().is_terminal() {
        println!(
            "CAMP keeps the key in your keychain and sends it only to opencode.ai.\nCreate one at https://opencode.ai/console"
        );
        key = rpassword::prompt_password("OpenCode Go key (hidden): ")?;
    } else {
        std::io::stdin().read_line(&mut key)?;
    }
    opencode::save_key(&key)?;
    config.opencode_go = true;
    config.save()?;
    println!("Connected OpenCode Go. Undo with: camp setup opencode --remove");
    Ok(())
}

fn doctor(store: &Store, config: &Config) -> String {
    let rows: Vec<_> = ALL
        .iter()
        .map(|(id, name)| {
            let found = process::find(config, id);
            let record = store.record(id);
            let connected = match Tool::from_id(id) {
                Some(tool) if setup::is_installed(tool) => "yes",
                Some(_) => "no",
                None if config.opencode_go => "yes",
                None => "no",
            };
            let status = match (&found, record) {
                (None, _) => "not installed".to_owned(),
                (_, None) => "not checked yet".to_owned(),
                (_, Some(r)) if r.help.is_empty() => "ok".to_owned(),
                (_, Some(r)) => r.help,
            };
            let path = found.map_or("-".into(), |p| p.display().to_string());
            vec![(*name).to_owned(), path, connected.to_owned(), status]
        })
        .collect();
    let table = table::render(
        &[
            ("Tool", Left),
            ("Found at", Left),
            ("Connected", Left),
            ("Limits", Left),
        ],
        &rows,
    );
    let config_path = Config::path()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    format!(
        "{table}Settings: {config_path}\nData:     {}\n",
        store.path("").display()
    )
}

/// Runs inside someone else's agent, so it never fails and never speaks up.
fn ingest(source: &str) -> ExitCode {
    let mut input = Vec::new();
    let _ = std::io::stdin()
        .take(16 * 1024 * 1024)
        .read_to_end(&mut input);
    if source == "agy-hook" {
        // Antigravity expects JSON back; an empty object changes nothing.
        println!("{{}}");
    }
    let Ok(store) = Store::open_default() else {
        return ExitCode::SUCCESS;
    };
    if let Ok(value) = serde_json::from_slice(&input) {
        let _ = match source {
            "claude-statusline" => ingest::claude_statusline(&store, &value, Utc::now()),
            _ => match source.strip_suffix("-hook") {
                Some(tool) if ingest::HOOKED.contains(&tool) => {
                    ingest::hook(&store, tool, &value, Utc::now())
                }
                _ => Ok(()),
            },
        };
    }
    if source == "claude-statusline"
        && let Some(original) = setup::original_statusline(&store)
        && let Some(command) = original["command"].as_str()
    {
        return run_original(command, &input);
    }
    ExitCode::SUCCESS
}

/// The user's own status line: same input, same output, same exit code.
fn run_original(command: &str, input: &[u8]) -> ExitCode {
    let (shell, flag) = if cfg!(windows) {
        ("cmd", "/C")
    } else {
        ("/bin/sh", "-c")
    };
    let child = std::process::Command::new(shell)
        .args([flag, command])
        .stdin(std::process::Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        return ExitCode::SUCCESS;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input);
    }
    let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(0);
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use camp_core::record::{Limit, SessionState, Source};

    fn snapshot() -> Snapshot {
        let mut record = ProviderRecord::new("agy", "Antigravity", Source::Api, Utc::now());
        record.limits = [
            ("session", "Session", None),
            ("weekly:x", "Weekly", Some("Claude & GPT")),
        ]
        .map(|(key, title, scope)| Limit {
            key: key.into(),
            title: title.into(),
            scope: scope.map(str::to_owned),
            used: 0.5,
            resets_at: Some(Utc::now() + chrono::Duration::hours(30)),
        })
        .into();
        let session = Session {
            id: "a".into(),
            harness: "agy".into(),
            title: Some("A rather long description of what the agent is doing right now".into()),
            project: Some("a-project-with-a-long-name".into()),
            state: SessionState::Working,
            waiting_for: None,
            last_activity: Some(Utc::now()),
            cwd: None,
            pid: None,
        };
        Snapshot {
            records: vec![record.clone(), record],
            sessions: vec![session],
        }
    }

    #[test]
    fn everything_fits_every_terminal() {
        let snapshot = snapshot();
        for width in 28..200 {
            let screen = Some(Screen { width, height: 50 });
            let text = overview(&snapshot, &Config::default(), screen, false);
            let widest = text.lines().map(|l| l.chars().count()).max().unwrap();
            assert!(widest <= width, "{widest} > {width}\n{text}");
            assert!(text.contains("[| o o |]"), "no robot at {width}\n{text}");
        }
    }

    #[test]
    fn detail_follows_the_room() {
        let draw = |width, height| {
            let screen = Some(Screen { width, height });
            overview(&snapshot(), &Config::default(), screen, false)
        };
        let narrow = draw(44, 50);
        assert!(narrow.contains("| 5h ") && narrow.contains("50%") && !narrow.contains('#'));
        let wide = draw(300, 50);
        assert!(wide.contains(&"#".repeat(WIDEST_BAR / 2)) && wide.contains("Session"));
        assert!(table::width(&draw(300, 50)) < 120);
        assert!(draw(100, 50).lines().count() > draw(100, 12).lines().count());
    }
}
