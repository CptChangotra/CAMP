//! Looks for a newer release, and installs it where CAMP can replace itself.

use crate::{Popover, Shared};
use anyhow::{Context, Result, ensure};
use camp_core::store::{Store, read_json, write_json};
use camp_core::update::{self, Release};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, SystemTime};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);
/// How often to see whether a check is due, or the settings have changed.
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// The file CAMP last tried to install by itself, so it tries each one once.
const TRIED: &str = "update.json";

/// How this copy of CAMP can be replaced.
#[derive(Debug, PartialEq)]
// Each system builds only its own.
#[allow(dead_code)]
enum Method {
    /// Swap the app bundle.
    Mac(PathBuf),
    /// Run the new installer.
    Windows,
    /// Run the new archive's install.sh with this prefix.
    Linux(PathBuf),
    /// Installed by a package manager or built by hand: only say so.
    Manual,
}

impl Method {
    fn detect() -> Self {
        // A build made while developing is not replaced by a release.
        if cfg!(debug_assertions) {
            return Self::Manual;
        }
        let Ok(exe) = std::env::current_exe().and_then(|exe| exe.canonicalize()) else {
            return Self::Manual;
        };
        Self::of(&exe)
    }

    #[cfg(target_os = "macos")]
    fn of(exe: &Path) -> Self {
        // …/CAMP.app/Contents/MacOS/camp-app, and not a pull request's build.
        match exe.ancestors().nth(3) {
            Some(app) if plist(app, "CFBundleIdentifier").is_ok_and(|id| id == "dev.camp.CAMP") => {
                Self::Mac(app.into())
            }
            _ => Self::Manual,
        }
    }

    #[cfg(windows)]
    fn of(exe: &Path) -> Self {
        // The installer leaves its uninstaller beside the program.
        match exe.parent() {
            Some(folder) if folder.join("unins000.exe").exists() => Self::Windows,
            _ => Self::Manual,
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn of(exe: &Path) -> Self {
        // PREFIX/bin/camp-app from install.sh. The .deb in /usr needs root.
        match exe.ancestors().nth(2) {
            Some(prefix)
                if prefix != Path::new("/usr")
                    && exe.parent().is_some_and(|bin| bin.ends_with("bin"))
                    && prefix.join("share/applications/camp.desktop").exists() =>
            {
                Self::Linux(prefix.into())
            }
            _ => Self::Manual,
        }
    }

    fn suffix(&self) -> Option<String> {
        match self {
            Self::Mac(_) => Some("-macos.zip".into()),
            Self::Windows => Some("-windows-x86_64-setup.exe".into()),
            Self::Linux(_) => Some(format!("-linux-{}.tar.gz", std::env::consts::ARCH)),
            Self::Manual => None,
        }
    }
}

/// Runs for as long as the app does. A message on `asked` is the button.
pub fn run(shared: &Shared, store: &Store, asked: &Receiver<()>, popover: &slint::Weak<Popover>) {
    let method = Method::detect();
    let build: u64 = env!("CAMP_BUILD").parse().unwrap_or(1);
    let mut release: Option<Release> = None;
    // Wall clock, which keeps counting while the computer sleeps.
    let mut next = SystemTime::now();
    let mut clicked = false;
    // What the last update left behind.
    let _ = std::fs::remove_dir_all(store.path("update"));
    loop {
        let (check, auto) = {
            let config = shared.config.lock().unwrap();
            (config.check_updates, config.auto_update)
        };
        if !check {
            release = None;
            next = SystemTime::now();
        } else if SystemTime::now() >= next {
            let wait = match update::latest(method.suffix().as_deref()) {
                Ok(found) => {
                    release = Some(found).filter(|r| r.newer_than(VERSION, build));
                    EVERY
                }
                // Offline is ordinary; keep what is known.
                Err(_) => RETRY,
            };
            next = SystemTime::now() + wait;
        }

        let file = release.as_ref().and_then(|r| r.file.as_ref());
        show(popover, release.as_ref(), file.is_some(), false);
        if let Some(found) = &release {
            // By itself only while nobody is looking, and once per file.
            let tried = store.path(TRIED);
            let unasked = auto
                && !shared.visible.load(Relaxed)
                && file.is_some_and(|f| read_json::<String>(&tried).as_ref() != Some(&f.sha256));
            if clicked && file.is_none() {
                open_page();
            } else if let Some(file) = file
                && (clicked || unasked)
            {
                show(popover, release.as_ref(), true, true);
                let result = write_json(&tried, &file.sha256)
                    .and_then(|()| install(&method, found, file, store));
                match result {
                    Ok(()) => {
                        let _ = slint::invoke_from_event_loop(|| drop(slint::quit_event_loop()));
                        return;
                    }
                    Err(error) => {
                        show(popover, release.as_ref(), true, false);
                        let text = format!("CAMP could not update itself. {error:#}");
                        let _ = popover.upgrade_in_event_loop(move |p| p.set_error(text.into()));
                    }
                }
            }
        }

        clicked = match asked.recv_timeout(PAUSE) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
    }
}

fn show(popover: &slint::Weak<Popover>, release: Option<&Release>, installs: bool, busy: bool) {
    let label = release.map(Release::label).unwrap_or_default();
    let _ = popover.upgrade_in_event_loop(move |p| {
        p.set_update_version(label.into());
        p.set_update_installs(installs);
        p.set_updating(busy);
    });
}

fn open_page() {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = Command::new(opener).arg(update::PAGE).spawn();
}

/// Put the new version in place and arrange for it to start when this one quits.
fn install(method: &Method, release: &Release, file: &update::File, store: &Store) -> Result<()> {
    let folder = store.path("update");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let download = update::download(file, &folder)?;
    match method {
        Method::Mac(app) => {
            replace_app(&download, app, release)?;
            start_after_quit("exec /usr/bin/open \"$2\"", app)
        }
        Method::Windows => {
            // The installer closes CAMP, replaces it and opens it again.
            Command::new(&download)
                .args([
                    "/VERYSILENT",
                    "/SUPPRESSMSGBOXES",
                    "/NORESTART",
                    "/relaunch=1",
                ])
                .spawn()
                .context("starting the installer")?;
            Ok(())
        }
        Method::Linux(prefix) => {
            run_command(
                Command::new("tar")
                    .arg("-xzf")
                    .arg(&download)
                    .arg("-C")
                    .arg(&folder),
            )?;
            let name = file.name.trim_end_matches(".tar.gz");
            run_command(
                Command::new("sh")
                    .arg(folder.join(name).join("install.sh"))
                    .env("PREFIX", prefix),
            )?;
            start_after_quit("exec \"$2\"", &prefix.join("bin/camp-app"))
        }
        Method::Manual => anyhow::bail!("this copy is updated by hand"),
    }
}

fn run_command(command: &mut Command) -> Result<()> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .output()
        .with_context(|| format!("running {program}"))?;
    ensure!(
        output.status.success(),
        "{program} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

/// The new copy cannot start while this one holds the lock.
fn start_after_quit(then: &str, target: &Path) -> Result<()> {
    let script = format!("while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; {then}");
    Command::new("sh")
        .args(["-c", &script, "sh", &std::process::id().to_string()])
        .arg(target)
        .spawn()
        .context("arranging the restart")?;
    Ok(())
}

fn plist(app: &Path, key: &str) -> Result<String> {
    let output = Command::new("/usr/bin/plutil")
        .args(["-extract", key, "raw"])
        .arg(app.join("Contents/Info.plist"))
        .output()?;
    ensure!(output.status.success(), "no {key} in {}", app.display());
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

/// Unpack beside the installed app, check it, and swap the two.
fn replace_app(zip: &Path, app: &Path, release: &Release) -> Result<()> {
    let staging = app.with_file_name(format!(".camp-update-{}", std::process::id()));
    std::fs::create_dir(&staging)
        .with_context(|| format!("{} cannot be written to", app.display()))?;
    let result = (|| {
        run_command(
            Command::new("/usr/bin/ditto")
                .args(["-x", "-k"])
                .arg(zip)
                .arg(&staging),
        )?;
        let new = staging.join("CAMP.app");
        ensure!(
            plist(&new, "CFBundleIdentifier")? == "dev.camp.CAMP",
            "it is not CAMP"
        );
        let (a, b, c) = release.version;
        ensure!(
            plist(&new, "CFBundleShortVersionString")? == format!("{a}.{b}.{c}")
                && plist(&new, "CFBundleVersion")? == release.build.to_string(),
            "the download is not version {}",
            release.label()
        );
        run_command(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(&new),
        )?;
        let old = staging.join("old.app");
        std::fs::rename(app, &old).context("moving the old app aside")?;
        if let Err(error) = std::fs::rename(&new, app) {
            std::fs::rename(&old, app).context("putting the old app back")?;
            return Err(error).context("moving the new app into place");
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}
