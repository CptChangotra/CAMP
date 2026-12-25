//! Bring the window of a session to the front.

use anyhow::{Result, bail};
use camp_core::process;
use camp_core::providers;
use camp_core::record::Session;

/// Looks through processes and may start helpers, so never on the main thread.
pub fn session(session: &Session) -> Result<()> {
    let chain = process::lineage(&session.harness, session.pid, session.cwd.as_deref());
    let name = providers::name(&session.harness);
    if chain.is_empty() {
        bail!("This {name} session has no window open right now.");
    }
    #[cfg(unix)]
    let chain = tmux(&chain).unwrap_or(chain);
    if imp::raise(&chain, session)? {
        return Ok(());
    }
    bail!("CAMP could not find the window of this {name} session.")
}

#[cfg(unix)]
fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// In tmux the window belongs to the attached client, not to the agent. Show
/// the agent's pane there and carry on from the client.
#[cfg(unix)]
fn tmux(chain: &[u32]) -> Option<Vec<u32>> {
    let bin = process::find_program("tmux")?;
    let tmux = |args: &[&str]| output(bin.to_str()?, args);
    let panes = tmux(&[
        "list-panes",
        "-a",
        "-F",
        "#{pane_pid} #{pane_id} #{session_id}",
    ])?;
    let (pane, session) = panes.lines().find_map(|line| {
        let mut parts = line.split(' ');
        let pid = parts.next()?.parse().ok()?;
        chain
            .contains(&pid)
            .then_some((parts.next()?, parts.next()?))
    })?;
    tmux(&["select-window", "-t", pane])?;
    tmux(&["select-pane", "-t", pane])?;
    let clients = tmux(&["list-clients", "-t", session, "-F", "#{client_pid}"])?;
    let client = clients.lines().next()?.parse().ok()?;
    Some(process::lineage("tmux", Some(client), None))
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use objc2_app_kit::{
        NSApplicationActivationOptions, NSApplicationActivationPolicy, NSRunningApplication,
    };

    pub fn raise(chain: &[u32], _: &Session) -> Result<bool> {
        let Some(app) = chain.iter().find_map(|pid| {
            NSRunningApplication::runningApplicationWithProcessIdentifier(*pid as i32)
                .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        }) else {
            return Ok(false);
        };
        let id = app
            .bundleIdentifier()
            .map(|id| id.to_string())
            .unwrap_or_default();
        // These three can say which of their tabs has the session's terminal.
        let script = match id.as_str() {
            "com.mitchellh.ghostty" => GHOSTTY,
            "com.googlecode.iterm2" => ITERM,
            "com.apple.Terminal" => TERMINAL,
            _ => "",
        };
        if !script.is_empty()
            && let Some(tty) = output("/bin/ps", &["-o", "tty=", "-p", &chain[0].to_string()])
            && tty.starts_with("tty")
            && output(
                "/usr/bin/osascript",
                &["-e", script, &format!("/dev/{tty}")],
            )
            .as_deref()
                == Some("found")
        {
            return Ok(true);
        }
        #[allow(deprecated)]
        let options = NSApplicationActivationOptions::ActivateIgnoringOtherApps;
        Ok(app.activateWithOptions(options))
    }

    const GHOSTTY: &str = r#"on run argv
  tell application "Ghostty"
    repeat with t in terminals
      if tty of t is (item 1 of argv) then
        focus t
        activate
        return "found"
      end if
    end repeat
  end tell
end run"#;

    const ITERM: &str = r#"on run argv
  tell application "iTerm2"
    repeat with w in windows
      repeat with t in tabs of w
        repeat with s in sessions of t
          if tty of s is (item 1 of argv) then
            select w
            select t
            select s
            activate
            return "found"
          end if
        end repeat
      end repeat
    end repeat
  end tell
end run"#;

    const TERMINAL: &str = r#"on run argv
  tell application "Terminal"
    repeat with w in windows
      repeat with t in tabs of w
        if tty of t is (item 1 of argv) then
          set selected of t to true
          set index of w to 1
          activate
          return "found"
        end if
      end repeat
    end repeat
  end tell
end run"#;
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, Window};

    pub fn raise(chain: &[u32], session: &Session) -> Result<bool> {
        // Wayland lets no program raise another's window, but these two
        // compositors offer it as a command.
        for pid in chain {
            if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
                && output(
                    "hyprctl",
                    &["dispatch", "focuswindow", &format!("pid:{pid}")],
                )
                .as_deref()
                    == Some("ok")
            {
                return Ok(true);
            }
            if std::env::var_os("SWAYSOCK").is_some()
                && output("swaymsg", &[&format!("[pid={pid}] focus")]).is_some()
            {
                return Ok(true);
            }
        }
        x11(chain, session)
    }

    fn x11(chain: &[u32], session: &Session) -> Result<bool> {
        let Ok((conn, screen)) = x11rb::connect(None) else {
            bail!("This desktop does not let CAMP switch windows.");
        };
        let root = conn.setup().roots[screen].root;
        let atom = |name: &str| -> Result<u32> {
            Ok(conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
        };
        let (list, pid_of, name_of, activate) = (
            atom("_NET_CLIENT_LIST")?,
            atom("_NET_WM_PID")?,
            atom("_NET_WM_NAME")?,
            atom("_NET_ACTIVE_WINDOW")?,
        );
        let windows: Vec<Window> = conn
            .get_property(false, root, list, AtomEnum::WINDOW, 0, 4096)?
            .reply()?
            .value32()
            .map(Iterator::collect)
            .unwrap_or_default();
        let mut found = Vec::new();
        for window in windows {
            let pid = conn
                .get_property(false, window, pid_of, AtomEnum::CARDINAL, 0, 1)?
                .reply()?
                .value32()
                .and_then(|mut v| v.next());
            if let Some(depth) = pid.and_then(|pid| chain.iter().position(|p| *p == pid)) {
                let title = conn
                    .get_property(false, window, name_of, AtomEnum::ANY, 0, 256)?
                    .reply()?
                    .value;
                found.push((depth, String::from_utf8_lossy(&title).into_owned(), window));
            }
        }
        let Some(window) = best(found, session) else {
            return Ok(false);
        };
        // Source 2 is a pager: a switch the user asked for.
        let event = ClientMessageEvent::new(32, window, activate, [2, 0, 0, 0, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        conn.send_event(false, root, mask, event)?;
        conn.flush()?;
        // Wait until the server has it before the connection closes.
        conn.get_input_focus()?.reply()?;
        Ok(true)
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> i32 {
        // SAFETY: `list` is the vector below, alive for the whole enumeration.
        let list = unsafe { &mut *(list as *mut Vec<(u32, String, HWND)>) };
        // SAFETY: plain queries about a window the system just handed over.
        unsafe {
            if IsWindowVisible(window) != 0 && GetWindow(window, GW_OWNER).is_null() {
                let mut pid = 0;
                GetWindowThreadProcessId(window, &mut pid);
                let mut title = [0u16; 256];
                let length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
                let title = String::from_utf16_lossy(&title[..length.max(0) as usize]);
                list.push((pid, title, window));
            }
        }
        1
    }

    pub fn raise(chain: &[u32], session: &Session) -> Result<bool> {
        let mut windows: Vec<(u32, String, HWND)> = Vec::new();
        // SAFETY: the callback only runs during this call.
        unsafe { EnumWindows(Some(collect), &raw mut windows as LPARAM) };
        let found = windows
            .into_iter()
            // Explorer starts most programs and owns the desktop itself.
            .filter(|(_, title, _)| !title.is_empty() && title != "Program Manager")
            .filter_map(|(pid, title, window)| {
                let depth = chain.iter().position(|p| *p == pid)?;
                Some((depth, title, window))
            })
            .collect();
        let Some(window) = best(found, session) else {
            return Ok(false);
        };
        // SAFETY: a stale handle makes these calls fail, nothing worse.
        unsafe {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            Ok(SetForegroundWindow(window) != 0)
        }
    }
}

/// The closest ancestor's window; of several, one that names the project.
#[cfg(any(test, not(target_os = "macos")))]
fn best<W>(mut found: Vec<(usize, String, W)>, session: &Session) -> Option<W> {
    let project = session
        .project
        .as_deref()
        .unwrap_or_default()
        .to_lowercase();
    found.sort_by_key(|(depth, title, _)| {
        let named = !project.is_empty() && title.to_lowercase().contains(&project);
        (*depth, !named)
    });
    found.into_iter().next().map(|(_, _, window)| window)
}

#[cfg(test)]
mod tests {
    use super::*;
    use camp_core::record::SessionState;

    #[test]
    fn the_nearest_window_that_names_the_project_wins() {
        let session = Session {
            id: "a".into(),
            harness: "codex".into(),
            title: None,
            project: Some("api".into()),
            state: SessionState::Working,
            waiting_for: None,
            last_activity: None,
            cwd: None,
            pid: None,
        };
        let found = vec![
            (3, "api".to_owned(), 'x'),
            (2, "notes".to_owned(), 'y'),
            (2, "API - editor".to_owned(), 'z'),
        ];
        assert_eq!(best(found, &session), Some('z'));
    }
}
