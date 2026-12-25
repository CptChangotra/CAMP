//! Launch at login, using each system's own per-user mechanism. The system's
//! entry is the only record, so removing it there also turns the switch off.

use anyhow::{Context, Result};
#[cfg(not(windows))]
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
fn entry() -> Result<PathBuf> {
    Ok(camp_core::config::home()?.join("Library/LaunchAgents/dev.camp.CAMP.plist"))
}

#[cfg(target_os = "macos")]
fn contents(exe: &Path) -> Result<String> {
    // …/CAMP.app/Contents/MacOS/camp-app
    let app = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .context("launch at login needs CAMP.app")?;
    let app = escape(&app.display().to_string());
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>dev.camp.CAMP</string>
  <key>AssociatedBundleIdentifiers</key><string>dev.camp.CAMP</string>
  <key>ProgramArguments</key>
  <array><string>/usr/bin/open</string><string>-g</string><string>{app}</string></array>
  <key>RunAtLoad</key><true/>
</dict>
</plist>
"#
    ))
}

#[cfg(target_os = "macos")]
fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(all(unix, not(target_os = "macos")))]
fn entry() -> Result<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let config = match config {
        Some(dir) => dir,
        None => camp_core::config::home()?.join(".config"),
    };
    Ok(config.join("autostart/camp.desktop"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn contents(exe: &Path) -> Result<String> {
    // Quoted as the desktop entry specification asks.
    let mut quoted = String::new();
    for c in exe.display().to_string().chars() {
        match c {
            '"' | '`' | '$' => quoted.extend(["\\\\", &c.to_string()]),
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName=CAMP\nComment=Coding agent limits and sessions\nExec=\"{quoted}\"\nTerminal=false\n"
    ))
}

#[cfg(not(windows))]
pub fn is_on() -> bool {
    entry().is_ok_and(|path| path.exists())
}

#[cfg(not(windows))]
pub fn set(on: bool) -> Result<()> {
    let path = entry()?;
    if on {
        let text = contents(&std::env::current_exe()?)?;
        return camp_core::store::write_atomic(&path, text.as_bytes());
    }
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
pub fn is_on() -> bool {
    winreg::HKCU
        .open_subkey(RUN_KEY)
        .and_then(|key| key.get_value::<String, _>("CAMP"))
        .is_ok()
}

#[cfg(windows)]
pub fn set(on: bool) -> Result<()> {
    let (key, _) = winreg::HKCU
        .create_subkey(RUN_KEY)
        .context("opening the startup list")?;
    if on {
        let exe = std::env::current_exe()?;
        return key
            .set_value("CAMP", &format!("\"{}\"", exe.display()))
            .context("adding CAMP to the startup list");
    }
    match key.delete_value("CAMP") {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).context("removing CAMP from the startup list")
        }
        _ => Ok(()),
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;

    #[test]
    fn the_entry_starts_this_app() {
        let text = contents(Path::new("/Apps/C & D/CAMP.app/Contents/MacOS/camp-app")).unwrap();
        if cfg!(target_os = "macos") {
            assert!(text.contains("<string>/Apps/C &amp; D/CAMP.app</string>"));
            assert!(contents(Path::new("/target/debug/camp-app")).is_err());
            let file = std::env::temp_dir().join(format!("camp-{}.plist", std::process::id()));
            std::fs::write(&file, &text).unwrap();
            let lint = std::process::Command::new("plutil")
                .arg("-lint")
                .arg(&file)
                .output();
            let _ = std::fs::remove_file(&file);
            assert!(lint.unwrap().status.success());
        } else {
            assert!(text.contains("Exec=\"/Apps/C & D/CAMP.app/Contents/MacOS/camp-app\"\n"));
        }
    }
}
