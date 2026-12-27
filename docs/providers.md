# Providers and their sources

Every source here is documented by its vendor, with one exception below. CAMP never reads, stores or sends another tool's sign-in tokens.

To save battery, limits are asked for only when you look or CAMP notifies you, and a tool is asked about its sessions only when its files have been written to. CAMP looks at when that happened, not at what is in them. The exception is Claude Code: CAMP reads the small status file it keeps for each open session, which Anthropic does not document, rather than starting `claude` every time. If a file looks unfamiliar, it asks `claude agents` instead.

| Provider | Limits | Session list | Live state |
|---|---|---|---|
| Claude | [Status line](https://code.claude.com/docs/en/statusline) JSON, `rate_limits`, and [`claude -p "/usage"`](https://code.claude.com/docs/en/commands) | Status files in `~/.claude/sessions/`, else [`claude agents --json --all`](https://code.claude.com/docs/en/agent-view) | The same |
| Codex | [`codex app-server`](https://developers.openai.com/codex/app-server), `account/rateLimits/read` | `thread/list` | [Hooks](https://developers.openai.com/codex/hooks) |
| Copilot | [Copilot SDK](https://github.com/github/copilot-sdk) protocol, `account.getQuota` | `session.list` | User-level hooks |
| OpenCode | [Go usage endpoint](https://opencode.ai/docs/go), with a key the user enters | `opencode api session.list` | `opencode api session.active` and its permission and form lists |
| Antigravity | [`agy usage --json`](https://antigravity.google/docs/cli/commands/usage/) | `agy conversations list` | Hooks |

## Known limits

- **Claude:** limits need a Claude subscription. Only a terminal session pushes them at once. Use elsewhere, such as VS Code, shows when you open the window, press refresh or get a notification.
- **Codex:** new hooks run only after the user trusts them in Codex. CAMP never spends a free reset.
- **Copilot:** hooks report permission and question prompts.
- **OpenCode:** CAMP asks nothing while OpenCode's service is stopped, because asking would start it. Sessions run with `--standalone` are not visible. The key is stored in the system keychain. The limits request has not been checked with a paid Go plan yet.
- **Antigravity:** there is no signal for a pending approval, so it shows as working. Questions do show as waiting.

A session is marked as working for at most 30 minutes, and as waiting for at most 4 hours, without a new signal.
