<p align="center">
  <img src="assets/icon.svg" alt="CAMP app icon, a small robot" width="128" height="128" />
</p>

<h1 align="center">C.A.M.P.</h1>

<p align="center">
  <strong>Central Agent Management Platform</strong><br />
  <strong>All your coding agents. One menu bar.</strong>
</p>

<p align="center">
  See and get <strong>notified</strong> when an agent is waiting or done, a limit is running out or your quota is back.<br />
  Claude, Codex, Copilot, OpenCode and Antigravity, side by side.<br />
  Live in the <strong>terminal</strong>? There's a CLI: <code>camp</code>.<br />
  Fully <strong>native</strong>. Built in <strong>Rust</strong>. It comes with a robot.
</p>

<p align="center">
  <a href="https://github.com/CptChangotra/CAMP/actions/workflows/ci.yml"><img src="https://github.com/CptChangotra/CAMP/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue.svg" alt="License: GPL-3.0" /></a>
  <img src="https://img.shields.io/badge/macOS%20%C2%B7%20Linux%20%C2%B7%20Windows-lightgrey" alt="macOS, Linux and Windows" />
  <img src="https://img.shields.io/badge/Rust-1.95%2B-orange" alt="Rust 1.95 or newer" />
</p>

<p align="center">
  <strong><a href="https://cptchangotra.github.io/CAMP/">Website</a></strong> ·
  <strong>Install on <a href="#macos">macOS</a>, <a href="#linux">Linux</a> or <a href="#windows">Windows</a></strong>
</p>

<p align="center">
  <img src="assets/screenshots/macos.jpg" width="100%" alt="CAMP open under the macOS menu bar, next to a terminal showing the same limits with the camp command" />
</p>

## Why

Every coding agent has its own limits, its own reset times and its own command to check them. And when one stops to ask you something, it waits quietly in a tab you aren't looking at.

**CAMP** puts all of it in one place, and speaks up when something needs you, or is done:

```
     o   !
  .--+--.
 [| O O |]  BOSS! I NEED YOU!
  |  o  |
  '-----'
```

<table>
  <tr>
    <td align="center" valign="top" width="50%">
      <img src="assets/screenshots/needs-you.jpg" alt="A robot and a notification saying that api-server needs you" width="100%" /><br />
      <sub><strong>Needs you</strong>: a robot, a notification and a sound when an agent waits.</sub>
    </td>
    <td align="center" valign="top" width="50%">
      <img src="assets/screenshots/confetti.jpg" alt="Confetti falling over the desktop next to a notification that a limit reset" width="100%" /><br />
      <sub><strong>Resets</strong>: confetti when your quota comes back, if you like.</sub>
    </td>
  </tr>
  <tr>
    <td align="center" valign="top" width="50%">
      <img src="assets/screenshots/macos-light.jpg" alt="The light theme next to a narrow terminal" width="100%" /><br />
      <sub><strong>Fits anywhere</strong>: light or dark, wide terminal or narrow.</sub>
    </td>
    <td align="center" valign="top" width="50%">
      <img src="assets/screenshots/settings.jpg" alt="The settings page" width="100%" /><br />
      <sub><strong>Your way</strong>: sounds, warnings, and what the menu bar shows.</sub>
    </td>
  </tr>
</table>

## Install

### macOS

Paste this in Terminal (requires [Homebrew](https://brew.sh/)) and hit Return. It installs `CAMP.app` and the `camp` command:

```zsh
brew trust --cask cptchangotra/tap/camp
brew install --cask cptchangotra/tap/camp
```

- **Requires:** macOS 12 or newer, on Apple silicon or Intel.
- **Signing:** builds are ad-hoc signed, not notarized by Apple. The cask clears the macOS quarantine flag (`com.apple.quarantine`) for you.
- **Updates:** CAMP updates itself, see [Updates](#updates). `brew update && brew upgrade --cask camp` works too.

### Linux

Download from [Releases](https://github.com/CptChangotra/CAMP/releases), for x86_64 or aarch64:

```sh
sudo apt install ./camp-*-linux-*.deb         # Debian and Ubuntu
tar xzf camp-*.tar.gz && camp-*/install.sh    # anything else, into ~/.local
```

The tray icon needs a desktop with StatusNotifier support, such as KDE, Xfce or GNOME with the AppIndicator extension. Without one, CAMP opens as an ordinary window.

### Windows

Paste this in a terminal:

```powershell
winget install CptChangotra.CAMP
```

Or run the `setup.exe` from [Releases](https://github.com/CptChangotra/CAMP/releases). Either way, it installs for your user only, without an administrator prompt. If the Microsoft Visual C++ runtime is missing, it offers to download it. SmartScreen may warn about an unknown publisher, because the installer isn't signed.

> The Windows version has only been tested under Wine so far. If something looks off on a real PC, please [open an issue](https://github.com/CptChangotra/CAMP/issues).

### From source

You need [Rust](https://rustup.rs) 1.95 or newer. On macOS and Linux:

```sh
./scripts/install.sh
```

On Windows, with [Inno Setup](https://jrsoftware.org/isinfo.php), this builds the installer into `dist`:

```powershell
cargo build --release
iscc scripts\install\windows.iss
```

The installers for all three systems are in [`scripts/install`](scripts/install).

## Features

- **Limits:** session, weekly and monthly usage for Claude, Codex, Copilot, OpenCode Go and Antigravity, with the time until each resets.
- **Live sessions:** the agents that are working, with the ones waiting for you first. Click one to jump to its window. A finished one gets a ✓ for 10 minutes.
- **Alerts:** when a limit is close, used up or reset, when you get a free reset, when an agent needs you, and when it finishes work that took 30 seconds or more. Each kind has its own sound, or none: Chime says an agent is done.
- **Menu bar:** the closest limit, one provider's, your weekly average, or just the robot, with or without the percentage.
- **Make it yours:** drag providers into order, pick light or dark, and see resets as time left or time of day.
- **Official sources only:** CAMP never touches your sign-in tokens or browser cookies. [See where the numbers come from](#where-the-numbers-come-from).

## Connect your agents

Codex, Copilot and Antigravity limits work as soon as their command-line tools are signed in. The rest is one click under **Settings → Connections**, or one command:

| Command | Adds |
|---|---|
| `camp setup claude` | Claude limits, through Claude Code's status line |
| `camp setup codex` | Live Codex sessions |
| `camp setup copilot` | Live Copilot sessions |
| `camp setup agy` | Live Antigravity sessions |
| `camp setup opencode` | OpenCode Go limits, with your own API key |

CAMP shows the exact change first, backs the file up, and undoes it with `--remove`. Claude Code and OpenCode sessions need no setup.

## `camp` CLI

```zsh
camp                        # Limits, and the agents that are working or need you
camp limits [provider]      # Limits only
camp sessions [--all]       # Sessions only; --all adds idle and recent ones
camp watch                  # Keep checking and print alerts
camp resets in|at           # Show time left or time of day, here and in the app
camp setup <provider>       # Connect a tool; --remove undoes it
camp doctor                 # What was found, and what is wrong
camp completions <shell>    # Print a completion script
camp --help                 # Everything else
```

The tables fit themselves to your terminal. A narrow one gets `5h` and `7d` for the session and weekly limits, and percentages instead of bars. `limits` and `sessions` take `--json` for scripts.

<details>
<summary><strong>Tab completion and suggestions</strong></summary>

Homebrew and the `.deb` install completions for zsh, bash and fish. `scripts/install.sh` adds zsh on a Mac. For any other install, add this to `~/.zshrc`, after `compinit`:

```zsh
eval "$(camp completions zsh)"
```

`camp completions` also takes `bash`, `fish` and `powershell`. To see suggestions as you type, install [zsh-autosuggestions](https://github.com/zsh-users/zsh-autosuggestions) and let it use completions:

```zsh
ZSH_AUTOSUGGEST_STRATEGY=(history completion)
```

</details>

## Updates

CAMP asks GitHub for a newer release when it starts and every 6 hours. With **Update automatically** on, which is the default, it downloads the release, checks it, installs it while its window is closed and opens again. With it off, **Settings** shows that an update is available, with a button.

The `.deb` package and copies you built yourself can't replace themselves, so there the button opens the download page. To stop CAMP looking at all, set `check_updates = false`.

## Settings

**Menu bar** chooses between the closest limit, just the icon, the average of your weekly limits, or one provider's weekly limit. **Percentage** shows or hides the number beside it. **Show resets** switches between the time left and the time of day. It applies to the terminal too. Everything is stored in `~/.config/camp/config.toml` (on Windows, `%APPDATA%\CAMP\config.toml`), which also takes a few settings the page doesn't show:

```toml
caps = [80, 95]
disabled = ["agy"]
```

## Where the numbers come from

CAMP uses what each vendor documents: their own command-line tools, and one published API. The one exception saves battery: it reads the small status file Claude Code keeps for each session. It never reads another tool's sign-in tokens or your browser cookies. [docs/providers.md](docs/providers.md) lists every source and its limits.

Nothing leaves your computer except those requests. There are no accounts, analytics or servers.

## Good to know

- Claude's numbers update at once from a terminal, and otherwise when you open the window, press refresh or get a notification, so CAMP shows how old they are.
- Antigravity doesn't report when it waits for an approval, so that shows as working.
- Clicking a session lands on the exact tab in Ghostty, iTerm2, Terminal and tmux. In other apps it brings the app forward. Most Wayland desktops don't allow switching windows; Hyprland and Sway do.
- Confetti is off until you switch it on if you use Reduce Motion, and on Windows.

## Contributing

Free and open source. Fork it, fix it, open a pull request. Trying CAMP on a real Windows PC, or adding a provider with a documented source, helps most.

```sh
cargo test --workspace               # Run the tests
./scripts/install.sh --build-only    # Build into dist/ without installing
./scripts/install-pr.sh 12           # Try pull request 12 next to your own CAMP (macOS)
./scripts/release.sh 0.2.0           # Build a macOS release
```

Start with [CONTRIBUTING.md](CONTRIBUTING.md). [SPEC.md](SPEC.md) describes how CAMP is meant to work, and [docs/releasing.md](docs/releasing.md) covers making a release. Changes are in the [changelog](CHANGELOG.md). Report security problems [privately](SECURITY.md).

## License

[GPL-3.0](LICENSE). Fonts, logos and sounds are covered in [NOTICE.md](NOTICE.md). CAMP is not affiliated with the companies whose tools it shows.
