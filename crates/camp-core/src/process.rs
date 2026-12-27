//! Finding and running agent CLIs. Apps started from the desktop do not get
//! the shell's PATH, so CAMP rebuilds it.

use crate::config::Config;
use anyhow::{Context, Result, bail};
use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub fn search_path() -> &'static OsString {
    static PATH: OnceLock<OsString> = OnceLock::new();
    PATH.get_or_init(|| {
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        if let Some(path) = login_shell_path() {
            dirs.extend(std::env::split_paths(&path));
        }
        if let Some(home) = std::env::home_dir() {
            for dir in [
                ".local/bin",
                ".bun/bin",
                ".cargo/bin",
                ".volta/bin",
                ".npm-global/bin",
                ".local/share/mise/shims",
                ".opencode/bin",
            ] {
                dirs.push(home.join(dir));
            }
        }
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
        let mut seen = std::collections::HashSet::new();
        dirs.retain(|d| d.is_absolute() && seen.insert(d.clone()));
        std::env::join_paths(dirs).unwrap_or_default()
    })
}

fn login_shell_path() -> Option<String> {
    if cfg!(windows) {
        return None;
    }
    let shell = std::env::var_os("SHELL")?;
    let mut command = Command::new(shell);
    command.args(["-lc", "printf 'CAMP_PATH=%s\\n' \"$PATH\""]);
    let out = run(command, Duration::from_secs(4)).ok()?;
    out.stdout
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("CAMP_PATH="))
        .map(str::to_owned)
}

pub fn find(config: &Config, tool: &str) -> Option<PathBuf> {
    if let Some(path) = config.paths.get(tool) {
        return path.is_file().then(|| path.clone());
    }
    find_program(tool)
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    std::env::split_paths(search_path())
        .flat_map(|dir| {
            names
                .iter()
                .map(move |ext| dir.join(format!("{name}{ext}")))
        })
        .find(|path| path.is_file())
}

pub fn command(program: &PathBuf) -> Command {
    let mut command = Command::new(program);
    command.env("PATH", search_path());
    #[cfg(windows)]
    {
        // Without this every check would flash a console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    command
}

pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Ends the child however the caller leaves.
pub struct Reaper(pub Child);

impl Drop for Reaper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Run to completion with closed stdin, killing the child at the deadline.
pub fn run(mut command: Command, timeout: Duration) -> Result<Output> {
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting {}", command.get_program().display()))?;
    let mut child = Reaper(child);
    let stdout = drain(child.0.stdout.take());
    let stderr = drain(child.0.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.0.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            bail!("timed out");
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let grace = Duration::from_secs(1);
    Ok(Output {
        success: status.success(),
        stdout: stdout.recv_timeout(grace).unwrap_or_default(),
        stderr: stderr.recv_timeout(grace).unwrap_or_default(),
    })
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> std::sync::mpsc::Receiver<String> {
    const MAX_BYTES: u64 = 8 * 1024 * 1024;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MAX_BYTES).read_to_end(&mut bytes);
        }
        let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    rx
}

// ---------------------------------------------------------------- processes

const SHELLS: [&str; 11] = [
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "nu",
    "cmd",
    "powershell",
    "pwsh",
    "env",
    "camp",
];

/// When each of these processes started, in seconds since 1970, leaving out
/// those that no longer run.
pub fn started(pids: &[u32]) -> Option<std::collections::BTreeMap<u32, u64>> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut system = System::new().ok()?;
    let pids: Vec<_> = pids.iter().map(|p| Pid::from_u32(*p)).collect();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        false,
        ProcessRefreshKind::nothing(),
    );
    let running = pids
        .iter()
        .filter_map(|pid| Some((pid.as_u32(), system.process(*pid)?.start_time())));
    Some(running.collect())
}

/// The agent that ran this hook: the first caller that is not just a shell.
pub fn calling_agent() -> Option<u32> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut system = System::new().ok()?;
    let mut pid = Pid::from_u32(std::process::id());
    for _ in 0..8 {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            false,
            ProcessRefreshKind::nothing(),
        );
        let process = system.process(pid)?;
        if !SHELLS.contains(&base_name(process.name()).as_str()) {
            return Some(pid.as_u32()).filter(|p| *p > 1);
        }
        pid = process.parent()?;
    }
    None
}

fn base_name(name: &std::ffi::OsStr) -> String {
    let name = name.to_string_lossy().to_lowercase();
    let name = name.trim_start_matches('-');
    name.strip_suffix(".exe").unwrap_or(name).to_owned()
}

/// macOS hides the parent of root's processes, such as the `login` that every
/// terminal tab starts with, from everyone but `ps`.
fn parent_from_ps(pid: sysinfo::Pid) -> Option<sysinfo::Pid> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = Command::new("/bin/ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// The process of a session and everything above it, nearest first. Without a
/// known process, the tool running in the same folder is taken instead.
pub fn lineage(harness: &str, pid: Option<u32>, cwd: Option<&str>) -> Vec<u32> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(mut system) = System::new() else {
        return Vec::new();
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        false,
        ProcessRefreshKind::nothing()
            .with_cwd(UpdateKind::Always)
            .with_exe(UpdateKind::Always)
            .with_cmd(UpdateKind::Always),
    );
    let is_tool = |p: &sysinfo::Process| {
        base_name(p.name()) == harness
            || p.cmd().first().is_some_and(|n| base_name(n) == harness)
            || p.exe()
                .and_then(|e| e.file_name())
                .is_some_and(|n| base_name(n) == harness)
            // Installed as a script, the tool is an argument of its runtime.
            || ["node", "bun", "deno"].contains(&base_name(p.name()).as_str())
                && p.cmd().get(1).is_some_and(|arg| {
                    std::path::Path::new(arg)
                        .file_stem()
                        .is_some_and(|n| base_name(n) == harness)
                })
    };
    let known = pid
        .map(Pid::from_u32)
        .filter(|pid| system.process(*pid).is_some());
    let start = known.or_else(|| {
        let cwd = std::path::Path::new(cwd?);
        let matches: Vec<_> = system
            .processes()
            .values()
            .filter(|p| p.cwd() == Some(cwd) && is_tool(p))
            .collect();
        // Tools run helpers from their own binary; the session is the outermost.
        let nested = |p: &sysinfo::Process| {
            std::iter::successors(p.parent(), |pid| system.process(*pid)?.parent())
                .take(32)
                .any(|pid| matches.iter().any(|m| m.pid() == pid))
        };
        matches
            .iter()
            .filter(|p| !nested(p))
            .max_by_key(|p| p.start_time())
            .map(|p| p.pid())
    });
    let mut chain = Vec::new();
    let mut next = start;
    while let Some(pid) = next {
        if pid.as_u32() <= 1 || chain.contains(&pid.as_u32()) {
            break;
        }
        chain.push(pid.as_u32());
        next = system
            .process(pid)
            .and_then(sysinfo::Process::parent)
            .or_else(|| parent_from_ps(pid));
    }
    chain
}
