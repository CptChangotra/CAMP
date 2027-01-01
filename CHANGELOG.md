# Changelog

All notable changes to **CAMP** are documented in this file.

## [0.4.0] - 01-01-2027 (Build 4)

### Changed
- **Easier still on the battery**: CAMP starts your agents' tools less often. Moving the pointer across the menu bar icon no longer checks limits; resting on it does. An agent you haven't used since the last check is checked again after 15 minutes instead of 3.
- **Ready when you click on Windows too**: resting the pointer on the tray icon brings the numbers up to date, as on a Mac. Linux trays don't tell an app where the pointer is, so there opening the window does it.
- **Notifications check limits less often** while you are far from a cap: at most every 15 minutes for each agent. Within 15 points of a cap it stays at 3 minutes. The refresh button always checks.

## [0.4.0] - 28-12-2026 (Build 3)

### Fixed
- **Left click opens the window again** on a Mac. From the second opening on, the window could be built behind the app in front, where it stayed invisible. Build 2 did not fix this.

### Changed
- **The refresh button dims for half a second** after a press, not for as long as the numbers take to arrive.

## [0.4.0] - 28-12-2026 (Build 2)

### New
- **Right-click the menu bar icon** on a Mac, or Control-click it, to open CAMP or quit it.

### Fixed
- **The window opens again** on a Mac. Moving the pointer off the menu bar icon raised an error inside CAMP, after which the window stopped appearing and the refresh button could stay dimmed.

## [0.4.0] - 27-12-2026

### Changed
- **Much easier on the battery**: CAMP no longer checks limits on a timer, and reads what your Claude sessions are doing instead of starting `claude` to ask.
- **Limits are checked when you are about to read them**: when you open the window, press refresh, or CAMP notifies you about that agent. So a limit warning can arrive when an agent finishes rather than part-way through.
- **Ready when you click** on a Mac: pointing at the menu bar icon brings the numbers up to date.

## [0.3.0] - 26-12-2026 (Build 3)

### Fixed
- **Closing CAMP on a Mac gives the keyboard back** to the app you were using, which no longer stays greyed out.

## [0.3.0] - 26-12-2026 (Build 2)

### Fixed
- **Claude's limits no longer fall behind** when you use Claude Code in VS Code or elsewhere outside a terminal. CAMP now asks Claude Code for them on its usual schedule and when you press refresh.

## [0.3.0] - 26-12-2026

### New
- **Updates itself**: CAMP looks for a newer release, installs it and opens again. Turn off **Update automatically** to be asked first. Settings shows when an update is available.

### Changed
- **Shorter settings**: "Notify me when", "Alerts" and "Connections" now open and close, one at a time.

## [0.2.0] - 25-12-2026

### New
- **Know when it's done**: A happy robot, a notification and a sound when an agent finishes work that took 30 seconds or more. Chime is its sound; pick another or turn it off in Settings.
- **A green ✓** beside the finished session for 10 minutes, in the menu bar window and in `camp`.

### Changed
- A Codex reply you interrupt shows as "recent" rather than "idle".

## [0.1.1] - 25-12-2026 (Build 3)

### New
- **A sad red robot** on limit warnings, so you can tell them from an agent waiting for you.
- **A colourful robot in the terminal**: green while agents work, orange when one needs you.

## [0.1.1] - 25-12-2026 (Build 2)

### New
- **See who is busy**: A green dot next to each provider with an agent at work.

### Changed
- Your plan's name, such as "Plus" beside Codex, is gone from the menu bar window and the tables.

### Fixed
- **Every click counts**: After closing CAMP by clicking its menu bar icon, the next click could do nothing. Now it opens every time.
- The Mac install script no longer says that Claude Code is connected to a different copy of CAMP when it isn't.

## [0.1.0] - 25-12-2026

The first release. All your coding agents, one menu bar.

### See your limits
- **Five agents side by side**: Session, weekly and monthly usage for Claude, Codex, Copilot, OpenCode Go and Antigravity, and when each one resets.
- **Always in sight**: The menu bar shows the closest limit, one provider's, your weekly average, or just the robot.
- **Your way**: Drag providers into order, pick light or dark, and see resets as time left or time of day.

### Know when an agent needs you
- **It taps your shoulder**: A robot, a notification and a sound when an agent waits for you.
- **Before you run dry**: A warning at 80% and 95%, or at your own numbers.
- **Good news too**: An alert when a limit resets or you get a free reset, with confetti if you like.
- **Nine sounds**, made for CAMP and free to reuse. Pick one for each kind of alert, or none.

### Live sessions
- **Who is working**: Every active session in one list, with the ones waiting for you first.
- **Jump there**: Click a session to go to its window. Ghostty, iTerm2, Terminal and tmux land on the exact tab.

### `camp` in your terminal
- **The same numbers as tables** that fit the size of your terminal, next to a robot that tells you how things are going.
- `--json` for scripts, `camp doctor` when something is off, and completions for zsh, bash, fish and PowerShell.

### Private by design
- Only sources each vendor documents. CAMP never reads your sign-in tokens or browser cookies, and has no accounts, analytics or servers.
- Connecting a tool shows the exact change first, backs the file up, and can be undone with `--remove`.

### Good to know
- macOS 12 or newer, on Apple silicon and Intel. Linux on x86_64 and aarch64. Windows on x86_64.
- The Windows version has only been tested under Wine so far. Please [report](https://github.com/CptChangotra/CAMP/issues) what you see on a real PC.
- The builds are not signed by Apple or Microsoft. Homebrew clears the macOS quarantine flag for you, and Windows SmartScreen may show a warning.

[0.1.1]: https://github.com/CptChangotra/CAMP/releases/tag/v0.1.1
[0.1.0]: https://github.com/CptChangotra/CAMP/releases/tag/v0.1.0
