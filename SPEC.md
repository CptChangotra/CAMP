# CAMP: Central Agent Management Platform

> One glance at every coding agent you run: how much quota is left, and what each one is working on.

CAMP is a menu bar / system tray app and a terminal command, written in Rust with Slint, for developers who use several coding agents at once.

**Status:** v0.5. Built for macOS, Linux and Windows; section 13 lists what is done and what is not.

## 0. How agents use this spec

- **MUST**, **SHOULD** and **MAY** mark how binding a requirement is.
- Requirements have IDs (`LIM-1`). Cite them in commits and pull requests.
- Build in the milestone order of section 13. A milestone is done when its exit criteria pass.
- **Never invent an endpoint, file path or response format.** Start from the sources in this spec, verify against a real install, and record the evidence in `docs/providers/<id>.md`.
- **Supported interfaces only.** Section 6 sets the rule. A working hack in another project is not permission to use it.
- If a requirement cannot be met, say so and propose an alternative. Do not silently weaken it.
- Items in section 15 are open. Use the stated default and keep it easy to change.

### Reference implementation

[Omarchy](https://github.com/basecamp/omarchy) (MIT) already reads limits for over 20 agents on Linux. References are to commit `fea278329ffaf72ca67fe2d3f967f874de1effc7`:

| Read | For |
|---|---|
| `docs/agent-usage-collectors.md` | The collector contract CAMP's is based on |
| `shell/plugins/agents/README.md` | Where each provider's credentials and data live |
| `bin/omarchy-agent-usage-<id>` | Working probe and parser per provider |
| `test/shell.d/agent-usage-*` | Edge cases worth porting as fixtures |

**Do not copy its Claude or Copilot limit probes.** They use undocumented endpoints; section 6 replaces them.

Port behaviour, not structure. Keep Omarchy's MIT notice with any code or fixture copied or closely translated. It targets Linux only, so re-verify every path, keyring and process detail on macOS and Windows.

**What CAMP takes from it:** one normalized record per provider, a display-only UI, honest stale states, slow polling that speeds up near a limit, and Codex reset credits.

**What CAMP adds:** a live session list (Omarchy's panel only counts sessions), user-defined caps, reset notifications, terminal tables, and macOS and Windows support.

**What CAMP leaves out:** launching agents, switching accounts, managing local models, theme and game studios.

## 1. Goals

| Goal | Success looks like |
|---|---|
| Know your limits | Usage and reset time for every configured provider, in one click |
| Know what is running | Agent sessions on this machine, with project and current state |
| Never be surprised | A notification before you hit a cap and when quota comes back |
| Work anywhere | The same information on macOS, Linux, Windows and in a terminal |

### Non-goals for v1

- Starting, stopping, signing in to or sending input to agents. CAMP observes only.
- Redeeming Codex reset credits. CAMP reports them; the user redeems them in Codex.
- Proxying or intercepting model traffic.
- Token totals, cost charts and usage history.
- Cloud sync, team dashboards, remote machines and mobile apps.

## 2. Terms

| Term | Meaning |
|---|---|
| **Provider** | A service that imposes limits (Claude, Codex, Copilot, ...) |
| **Harness** | The agent program running on your machine (Claude Code, Codex CLI, ...) |
| **Record** | The normalized, display-ready state of one provider |
| **Window** | One quota bucket with its own usage and reset: Session, Weekly, Monthly |
| **Scoped window** | A window that applies to one model only, such as a model's own weekly limit |
| **Session** | One conversation or thread inside a harness |
| **Cap** | A usage threshold the user chooses to be warned at |
| **Scheduled reset** | A window rolling over at its stated time |
| **Reset credit** | A free reset the provider grants, which the user redeems and which can expire. Codex reports these. |
| **Early reset** | Usage dropping before the stated reset time |
| **Gift reset** | Either of the last two |

## 3. Platforms

| ID | Requirement |
|---|---|
| PLT-1 | macOS: MUST run as a menu bar app with no Dock icon. |
| PLT-2 | Linux: MUST provide a StatusNotifierItem tray icon on X11 and Wayland. Where the desktop has no tray (stock GNOME), MUST explain this and still work as a normal window. |
| PLT-3 | Windows: MUST run as a system tray app. |
| PLT-4 | The CLI MUST work on all three, including over SSH and with no display. |
| PLT-5 | MUST find agent CLIs when launched from the desktop, where the shell's `PATH` is usually absent. A manual path override MUST exist. |

## 4. Architecture

```
 official CLIs, APIs ──> scheduler ──> records (JSON files) ──> app (menu bar / tray)
                            ^  │                           └──> camp (CLI tables)
 tool hooks ──> inbox ──────┘  └──> alert rules ──> notifications
```

```
crates/
  camp-core   records, config, providers, sessions, scheduling, alert rules, hook setup
  camp-app    menu bar / tray app (Slint)
  camp-cli    `camp` binary: ASCII tables, JSON, setup, doctor
```

| ID | Requirement |
|---|---|
| ARC-1 | Front ends MUST only display records. No provider-specific logic in `camp-app` or `camp-cli`, beyond the provider's name. |
| ARC-2 | `camp-core` MUST NOT depend on a GUI or terminal library, so the UI framework can be replaced. |
| ARC-3 | Each provider's record MUST be one JSON file in the platform's state directory, replaced atomically. Front ends watch the directory. |
| ARC-4 | Only one process at a time MUST poll and notify, held by a file lock. The CLI MUST still work when the app is not running. |
| ARC-5 | Adding a provider MUST only require a new module, its registration, fixtures and its doc. |
| ARC-6 | At most two provider checks run at once, each with a timeout. One failure or hang MUST NOT delay the rest. |
| ARC-7 | No database in v1. Alert state is a small JSON file beside the records. |
| ARC-8 | Tools push data through `camp ingest <source>`, which writes one inbox file atomically. It MUST make no network calls, print nothing of its own, finish within 100 ms and always exit 0, so it can never block or alter an agent. |

## 5. The provider record

This is the contract between the core and everything that displays it. `camp limits --json` prints the same shape.

```json
{
  "schemaVersion": 1,
  "id": "codex",
  "name": "Codex",
  "inUse": true,
  "plan": "Pro",
  "account": "a1b2c3",
  "source": "cli",
  "status": "ok",
  "help": "",
  "updatedAt": "2026-12-25T10:00:00Z",
  "limitsFetchedAt": "2026-12-25T10:00:00Z",
  "limitsStale": false,
  "retrySoon": false,
  "limits": [
    { "key": "session", "title": "Session", "model": null, "used": 0.72, "resetsAt": "2026-12-25T12:00:00Z" }
  ],
  "resetCredits": { "available": 1, "nextExpiresAt": "2027-01-10T00:00:00Z" },
  "balance": null
}
```

*Values are illustrative.*

| ID | Requirement |
|---|---|
| REC-1 | `used` is 0 to 1. `resetsAt` is the provider's own time or `null`. Never compute or guess one. |
| REC-2 | `account` is a short hash of the signed-in identity, or `null` when the tool does not report one. Cached data MUST be keyed by it, so one account never shows another's numbers. |
| REC-3 | `source` is `cli`, `api`, `hook` or `localEstimate`. |
| REC-4 | A provider not used on this machine has `inUse: false` and is hidden. That is not an error. |
| REC-5 | `plan` is the provider's name for it, or empty. Never a guess. |
| REC-6 | `balance` covers prepaid providers: remaining, funded (if known) and currency. |

### Status vocabulary

Providers MUST use only these, so the same situation reads the same everywhere. `help` says what happened and the one thing to do about it.

| Status | When | User action |
|---|---|---|
| `ok` | Healthy, or a failed check that kept older numbers (`limitsStale`) | None |
| `waitingForAuth` | In use, but no credential found | Sign in with the tool |
| `needsSetup` | A hook CAMP relies on is not installed or not trusted | Turn it on in settings |
| `waitingForData` | Set up, but the tool has not reported limits yet | Use the tool once |
| `signInExpired` | The tool or API refused the sign-in | Sign in again with the tool |
| `unavailable` | The check failed and nothing older is kept | Wait or see `camp doctor` |
| `outOfCredits` | A prepaid balance is spent | Top up |

A plan with no limits, such as an API key login, is `ok` with an empty `limits`.

## 6. Limits

| ID | Requirement |
|---|---|
| LIM-1 | MUST show, per window: title, usage meter, exact percentage and time until reset. Data age MUST be reachable (tooltip or detail view). |
| LIM-2 | MUST auto-detect providers in use. The user can disable each; disabled ones are not checked. |
| LIM-3 | Limits are **never checked on a timer**. CAMP asks once when it starts, then on a look (LIM-4), and for one agent when it notifies about that agent. Numbers under 3 min old are not asked for again, or under 15 min when there is little to learn: on a look, if the tool has not been used on this machine since (not for Claude, whose files stand still through a long turn); on a notification, unless a limit is within 15 points below a cap. Claude also pushes data, which counts as fresh. |
| LIM-4 | Resting the pointer on the menu bar icon for 150 ms (macOS and Windows; Linux trays do not report the pointer), opening the popover or running `camp` is a look, and checks numbers that have aged. A manual refresh always asks. |
| LIM-5 | When a provider cannot be reached at all (DNS, connection, timeout), set `retrySoon`: the next look or notification may ask again after 30 s. An error reply is an answer, and `Retry-After` is honoured. |
| LIM-6 | A failed check MUST keep the last good limits, marked stale with their age. After a 429, numbers under 15 min old still count as current. |
| LIM-7 | A kept window whose reset time has passed becomes `used: 0`, `resetsAt: null`. It is not dropped. |
| LIM-8 | Unknown MUST look unknown. Never show 0% for missing data. Pushed data always shows its age, because usage on other devices is not seen until the tool next reports. Estimates MUST be labelled `(est.)`. |
| LIM-9 | Scoped windows MUST be shown where the source reports them, visually attached to the general window of the same period. |
| LIM-10 | Checks MUST NOT consume model quota. Confirm this per provider and record it. |

### Which sources are allowed

| ID | Requirement |
|---|---|
| SRC-1 | A source MUST be documented by the vendor: its own CLI, a published API, or a hook, status line or plugin interface. One exception, to save battery: Claude Code's per-session status files (section 7), with the documented command as the fallback. |
| SRC-2 | CAMP MUST NOT read, store or send another tool's OAuth or session tokens, use browser cookies, or imitate an official client. |
| SRC-3 | CAMP MUST identify itself honestly where a protocol asks, such as `clientInfo.name: "camp"`. |
| SRC-4 | Before a provider ships, its doc MUST link the vendor page that documents the source and the terms checked, with the date. If terms are unclear, the provider does not ship. |
| SRC-5 | Vendor names and logos only identify each tool. `NOTICE.md` MUST credit the logo files and say CAMP is not affiliated with the vendors. |

This is an engineering reading of the terms, not legal advice.

### Wave 1 and 2 providers

| Provider | Source | Notes |
|---|---|---|
| **Claude** | [Status line](https://code.claude.com/docs/en/statusline) JSON: `rate_limits.five_hour` and `.seven_day`, each with `used_percentage` and `resets_at` | Pushed by Claude Code, but only from a terminal, so CAMP also runs [`claude -p "/usage"`](https://code.claude.com/docs/en/commands) ([non-interactive mode](https://code.claude.com/docs/en/headless)), which makes no model request. Its answer is text, so a failed read keeps the old numbers with their age. Checked 26-12-2026. The status line fields are present for Pro, Max and Ultra only after a session's first response, and either window can be missing. Model-scoped windows are not listed. |
| **Codex** | [`codex app-server`](https://developers.openai.com/codex/app-server), `account/rateLimits/read` | Read every bucket in `rateLimitsByLimitId`. For reset credits, `rateLimitResetCredits.availableCount` is authoritative; `credits` gives expiry and can be `null`. MUST NOT call `account/rateLimitResetCredit/consume`. Always end the process. |
| **Copilot** | [Copilot SDK](https://docs.github.com/en/copilot/how-tos/copilot-sdk/features/usage-and-billing) protocol, `account.getQuota` | Spoken to the installed `copilot` over stdio, so no bundled runtime. The CLI uses its own sign-in. |
| **OpenCode** | [Go usage endpoint](https://opencode.ai/docs/go), `GET https://opencode.ai/inference/go/v1/usage` | Published for showing usage in your own client. The user enters their Go key in CAMP. Without a Go plan there are no limits. |
| **agy** (Antigravity) | [`agy usage --json`](https://antigravity.google/docs/cli/commands/usage/), v1.5.22 or later | [Google's terms](https://antigravity.google/terms) allow headless CLI use and forbid using its tokens in other software. Prevent it from opening a browser when signed out. |

**Why not the Claude usage endpoint:** Omarchy calls it with Claude Code's OAuth token. [Anthropic's terms](https://code.claude.com/docs/en/legal-and-compliance) say developers may not collect, store or intermediate Claude.ai credentials or session tokens.

**Why not GitHub's `copilot_internal` endpoint:** it is undocumented, and the SDK now covers the need.

**Wave 3 candidates:** Cursor, Grok, Kimi, Devin, MiniMax, Z.ai, Ollama Cloud, OpenRouter, DeepSeek. Each must pass SRC-4 first. Those with a published API and a user-supplied key are the likely ones.

**No limits available:** Omarchy found no usable limits for Mistral Vibe, Qwen Code or Hermes. List them as unsupported, not broken.

Each provider needs `docs/providers/<id>.md`: source, terms, setup per OS, failure modes, quota impact, tool version tested and date verified.

### Installing hooks

| ID | Requirement |
|---|---|
| INT-1 | CAMP MUST show the exact change and ask before adding a hook, status line or plugin to a tool's configuration. |
| INT-2 | It MUST back up the file, keep all existing settings, and offer a clean removal that touches only what CAMP added. |
| INT-3 | Claude Code has one status line. If the user has one, CAMP MUST wrap it: same input, same output, same exit code. |
| INT-4 | `camp doctor` MUST detect a hook that is missing, overridden or awaiting trust. Codex skips new hooks until the user trusts them. |

## 7. Sessions

This is CAMP's main addition. Omarchy only counts sessions, so use the vendors' own status interfaces.

```rust
struct Session {
    id: String,
    harness: HarnessId,
    title: Option<String>,
    project: Option<PathBuf>,
    model: Option<String>,
    state: SessionState,          // Working, NeedsYou, Idle, Ended, Unknown
    last_activity: DateTime<Utc>,
}
```

| ID | Requirement |
|---|---|
| SES-1 | MUST track active sessions, plus those active in the last 24 h. The popover and the CLI show only those that are working or need the user; `camp sessions --all` shows the rest. |
| SES-2 | MUST show title or current task, project, state and last activity. |
| SES-3 | MUST read harness data **read-only**, including databases. The only writes CAMP makes to another tool's files are the hooks of INT-1. |
| SES-4 | SHOULD reflect a change within 5 s while the popover is open, and within 15 s otherwise. |
| SES-5 | MUST use `Unknown` when state cannot be determined. Each harness doc MUST state the evidence for every state it reports. |
| SES-6 | Subagents MUST roll up into their parent session. Resumed or forked sessions MUST NOT appear twice because of copied history. |
| SES-7 | MUST read growing files from the last position, not from the start, and tolerate partial, huge or unfamiliar files. |
| SES-8 | Starting a tool costs battery. CAMP MUST look at the modification times of its files first, and start it to ask about sessions only when one changed, or while the popover is open and the answer is a minute old. It reads no file's contents beyond the exception in SRC-1. Titles are fetched only on a look. |

| Harness | Source of live state |
|---|---|
| Claude Code | `~/.claude/sessions/<pid>.json`, which Claude Code keeps for each open session and does not document. Read `status`, `waitingFor`, `name` and `cwd`, and skip processes that no longer run. If any file is not as expected, or a background agent is unfinished or finished within a day, ask [`claude agents --json --all`](https://code.claude.com/docs/en/agent-view) instead, the documented way. Map `status` `busy`, `waiting`, `idle` to Working, NeedsYou, Idle, and background `state` `blocked` to NeedsYou. |
| Codex CLI | [Hooks](https://developers.openai.com/codex/hooks): `SessionStart`, `UserPromptSubmit`, `PermissionRequest`, `PostToolUse`, `Stop`, `Interrupt`, `SessionEnd`. For history and titles use the app-server's `thread/list`. Its runtime `status` covers threads loaded in that server, so do not expect it to describe a separate terminal. |
| OpenCode | `opencode api session.active`, `session.permission.list` and `session.form.list`. Check `opencode service status` first: any other command starts the service. |
| Copilot CLI | User-level [hooks](https://docs.github.com/en/copilot) file `~/.copilot/hooks/camp.json`; `Notification` events for permission and question prompts mean NeedsYou. Titles from `session.list`. |
| agy | Hooks in `~/.gemini/config/hooks.json`. Only questions can be seen as NeedsYou; approvals have no signal. Titles from `agy conversations list`. |

Transcript files are a fallback for titles and last activity only. Vendors do not treat them as stable.

## 8. Notifications

| ID | Requirement |
|---|---|
| NTF-1 | Users MUST be able to set one or more caps globally, per provider and per window. Default: 80% and 95%. |
| NTF-2 | **Cap:** notify once per cap, per window cycle. If a check crosses several caps, send one notification for the highest. |
| NTF-3 | **Scheduled reset:** notify when a window that had crossed a cap passes its `resetsAt`. This uses the local clock and needs no successful check. A setting extends it to every window. |
| NTF-4 | **Reset credit:** notify when the available count rises, and once when a credit expires within 3 days. |
| NTF-5 | **Early reset:** notify when usage falls by at least 10 points before `resetsAt`, confirmed by two consecutive fresh checks of the same account. |
| NTF-6 | Alert state MUST be saved, keyed by provider, account, window and cycle, so restarts never repeat a notification. |
| NTF-7 | Stale or estimated data MUST NOT trigger cap or early reset notifications. |
| NTF-8 | Each type can be turned off, and quiet hours can be set. |
| NTF-9 | A window that is used up MUST be announced, whatever the caps are. |
| NTF-10 | Limits, resets, waiting agents and finished work each have their own sound, chosen by the user or off. Sounds MUST be free of third-party copyright; `scripts/make-sounds.py` synthesizes them. |
| NTF-11 | Notifications carry CAMP's ASCII robot: excited for a reset or finished work, sad and red for a limit, alarmed for a waiting agent. `scripts/make-robots.swift` draws them, and `scripts/test-alerts.sh` sends one alert of each kind. |
| NTF-12 | A reset can play confetti, and a waiting agent shows the alarmed robot beside the tray icon. Both can be turned off, MUST let clicks through, and MUST NOT take the keyboard. |
| NTF-13 | With reduced motion on, confetti stays off until the user turns it on, and the robot only fades. Confetti also starts off on Windows until it is checked on a real PC. |
| NTF-14 | Notify once when a session goes from working to idle after at least 30 seconds. MUST NOT notify if it asked for the user in between, was interrupted, or was never seen working. The session shows a ✓ instead of its state and time for 10 minutes, or until it works again. |

The app sends notifications. `camp watch` sends them when the app is not running.

## 9. Menu bar app

- **Icon:** shows the most constrained window at a glance and turns urgent at 90%. MUST be readable on light and dark bars and MUST NOT rely on colour alone.
- **Popover:** opens from the icon, closes on outside click or `Esc`. Where the platform cannot anchor it to the icon, open a small window instead.
- **Left click** opens the popover. On Linux and Windows the icon also has a menu with Open, Refresh and Quit. On macOS a menu would replace the click, so Quit is in settings.
- **Style:** like Omarchy's panel, calm and dense: one section per provider, thin meters, quiet secondary text, colour only for what needs attention.

```
+------------------------------------------+
| CAMP                2 working   [r] [=]  |
+------------------------------------------+
| Claude                                   |
|   Session   ########----   72%    2h 10m |
|   Weekly    ####--------   38%    4d 3h  |
| Codex   *                 1 free reset   |
|   Session   #-----------   12%    4h 9m  |
| Copilot                 (i) 40m old      |
|   Monthly   ######------   51%    9d     |
+------------------------------------------+
| SESSIONS                                 |
|  ! api-server   Claude   needs you   3m  |
|  * CAMP         Codex    working     now |
|  - website      Claude   idle        1h  |
+------------------------------------------+
```

*Values are illustrative.*

| ID | Requirement |
|---|---|
| UI-1 | MUST have light and dark themes, follow the system by default, allow an override and switch without restart. |
| UI-2 | MUST be fully usable by keyboard: arrows or `h j k l` to move, `r` to refresh, `Esc` to close. |
| UI-3 | Sessions that need the user MUST sort first. |
| UI-4 | Stale data MUST carry a small info mark that explains why and what to do. Urgent colour is for limits and required sign-ins. |
| UI-5 | Countdowns MUST stay correct while the popover is open. |
| UI-6 | Providers can be reordered by dragging, and the order is remembered and used by the CLI. |
| UI-7 | Settings MUST cover providers, harnesses, caps, notifications, theme, refresh interval and launch at login. |
| UI-9 | Clicking a session MUST bring its window forward, on the exact terminal tab where the terminal allows it, or say why it cannot. |
| UI-10 | The user chooses what the tray shows: the closest limit, just the icon, the average weekly limit, or one provider's weekly limit. |
| UI-12 | Reset times read as the time left or as a local clock time. One setting covers the app and the CLI (`camp resets in`, `camp resets at`), and a running app MUST pick up changes to `config.toml`. |
| UI-11 | The interface is set in the bundled JetBrains Mono Nerd Font. |
| UI-13 | On macOS, a left click on the icon MUST open or close the popover, and a right click or Control-click MUST offer to open CAMP or quit it. The popover MUST show even when macOS does not give it the keyboard, and a click elsewhere MUST still close it. |
| UI-8 | First run MUST show what was detected and walk through the hooks each tool needs, following INT-1. |

## 10. CLI

| Command | Result |
|---|---|
| `camp` | Print limits, and the sessions that are working or need the user, as ASCII tables, then exit |
| `camp limits [provider] [--json] [--refresh]` | Print limits and exit |
| `camp sessions [--all] [--json]` | Print the sessions that are working or need the user; `--all` adds idle and recent ones. JSON always has all of them |
| `camp watch` | Check and notify without the app |
| `camp setup [tool] [--remove]` | Preview, add or remove CAMP's hooks |
| `camp resets <in\|at>` | Show resets as time left or clock time, in the app too |
| `camp completions <shell>` | Print a completion script; the packages install them |
| `camp doctor` | Show what was detected, which source is used, and why anything failed |

| ID | Requirement |
|---|---|
| CLI-1 | Limits and sessions shown in the popover MUST be available as plain ASCII tables (the ✓ of a finished session aside), readable over SSH and in logs. |
| CLI-2 | JSON output MUST carry `schemaVersion`. Diagnostics go to stderr. |
| CLI-5 | Tables MUST fit the terminal down to 28 columns: longer bars where there is room, then `5h` and `7d` for window names, then percentages without bars. On a short terminal the lines between providers go first. Piped output keeps one fixed layout. |
| CLI-6 | Beside the sessions table, or below it on a narrow terminal, a small ASCII robot shows, and where it fits says, whether agents work, wait or rest. |
| CLI-3 | Tables MUST NOT rely on colour. On a terminal, only the robot is coloured, by its mood, and the ✓ is green; piped output, `NO_COLOR` and `TERM=dumb` stay plain. |
| CLI-4 | Non-interactive commands MUST use non-zero exit codes on failure. |

## 11. Security and privacy

| ID | Requirement |
|---|---|
| SEC-1 | Sign-in stays inside each tool. CAMP asks the tool, never its credential store (SRC-2). |
| SEC-2 | Hook input can contain prompts, commands and code. `camp ingest` MUST keep only the fields CAMP shows and discard the rest. |
| SEC-3 | A key the user gives CAMP MUST only go to its own provider, over HTTPS, without following redirects. |
| SEC-4 | Secrets and conversation content MUST NOT appear in records, logs, errors or `camp doctor`. A session title is the only conversation-derived text CAMP shows. |
| SEC-5 | Such a key MUST be stored in the OS keychain. |
| SEC-6 | No telemetry. No network calls except to enabled providers, and to GitHub for new releases unless `check_updates` is off. |

## 12. Quality bar

- **Performance targets:** popover opens in under 150 ms from records on disk; idle CPU under 1%, counting the programs CAMP starts; 12-hour energy impact in Activity Monitor at most 5; idle memory under 150 MB.
- **Shared contract tests, run for every provider:** fresh answer, reuse within 15 s, forced refresh, stale after failure, `retrySoon` when unreachable, elapsed window at zero, refused sign-in, account change, provider not in use. Hook installs are tested for wrapping, idempotence and clean removal.
- **Untrusted input:** zero, negative, huge, `NaN` and wrong-type values skip that field or window, never the whole record.
- **Fixtures** are sanitized. Alert rules use a fake clock. Tests make no live network calls.
- **CI:** `cargo fmt --check`, `cargo clippy -- -D warnings` and `cargo test` on macOS, Linux and Windows.
- **Errors:** no `unwrap` or `expect` on external input.

## 13. Milestones

| # | Deliverable | Status |
|---|---|---|
| M1 | Records, scheduler, Claude, Codex and agy limits, CLI, setup, doctor | Built |
| M2 | Claude Code and Codex sessions | Built |
| M3 | macOS app, themes, settings | Built, except the items below |
| M4 | Notifications and `camp watch` | Built. `camp watch` prints alerts to the terminal only |
| M5 | Linux and Windows | Built. Run on Xfce under X11 and under Wine; **not yet on a real Windows PC, or on GNOME, KDE or Wayland** |
| M6 | Copilot, OpenCode; agy sessions | Built. OpenCode Go limits are untested with a paid plan |
| M7 | Installers, Homebrew cask, release workflow | Built. The cask and Linux packages were test-installed; the Windows installer and the workflows have not run yet |

**Missing from M3:** arrow and `h j k l` movement (UI-2), and turning providers off or setting per-provider caps and quiet hours from the settings page (all three work in `config.toml`).

---

## 14. Framework decision

**Decided: [Slint](https://slint.dev)**, used under GPLv3 to match this repository's licence. The comparison is kept for the record.

| | Tray support | Trade-off |
|---|---|---|
| **Slint** | [Built in](https://docs.slint.dev/latest/docs/slint/reference/window/systemtrayicon/) since 1.17 on all three OSes, with left click | Its click event gives no icon position, so anchoring the popover needs platform code. Free under GPLv3, or royalty-free with a visible Slint credit. |
| **GPUI** | None. Zed [declined it](https://github.com/zed-industries/zed/issues/44047); needs a third-party crate | Best looking and fast, with a rich component set in GPUI Kit. Tray work would be ours to maintain. |
| **Tauri 2** | Built in | [Clicks are not reported on Linux](https://v2.tauri.app/learn/system-tray/), so only a menu there. Web UI rather than native Rust. |

Learned while building on macOS:

- Slint gives no icon position, so CAMP reads the status item's own window frame. Menu bar managers park hidden icons off screen; CAMP then falls back to the click, then the screen's top right.
- Never resize the window from a Slint `changed` handler. It runs mid-repaint and crashes the renderer; defer it with a timer.
- Notifications need the signed `CAMP.app` bundle and an idle main run loop.

## 15. Open questions

| Question | Default until decided |
|---|---|
| Several accounts per provider? | One in v1. Records are already keyed by account. |
| Outside plugins that write their own records? | Not in v1. The record format leaves room for it. |
| Which platform ships first? | macOS |
| Distribution channels? | GitHub Releases, then Homebrew, winget and AUR |
