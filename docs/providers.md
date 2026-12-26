# Providers and their sources

Every source here is documented by its vendor. CAMP never reads, stores or sends another tool's sign-in tokens.

| Provider | Limits | Session list | Live state |
|---|---|---|---|
| Claude | [Status line](https://code.claude.com/docs/en/statusline) JSON, `rate_limits`, and [`claude -p "/usage"`](https://code.claude.com/docs/en/commands) | [`claude agents --json --all`](https://code.claude.com/docs/en/agent-view) | Same command |
| Codex | [`codex app-server`](https://developers.openai.com/codex/app-server), `account/rateLimits/read` | `thread/list` | [Hooks](https://developers.openai.com/codex/hooks) |
| Copilot | [Copilot SDK](https://github.com/github/copilot-sdk) protocol, `account.getQuota` | `session.list` | User-level hooks |
| OpenCode | [Go usage endpoint](https://opencode.ai/docs/go), with a key the user enters | `opencode api session.list` | `opencode api session.active` and its permission and form lists |
| Antigravity | [`agy usage --json`](https://antigravity.google/docs/cli/commands/usage/) | `agy conversations list` | Hooks |

## Known limits

- **Claude:** limits need a Claude subscription. Only a terminal session pushes them at once. Use elsewhere, such as VS Code, shows at the next check or when you press refresh.
- **Codex:** new hooks run only after the user trusts them in Codex. CAMP never spends a free reset.
- **Copilot:** hooks report permission and question prompts.
- **OpenCode:** CAMP asks nothing while OpenCode's service is stopped, because asking would start it. Sessions run with `--standalone` are not visible. The key is stored in the system keychain. The limits request has not been checked with a paid Go plan yet.
- **Antigravity:** there is no signal for a pending approval, so it shows as working. Questions do show as waiting.

A session is marked as working for at most 30 minutes, and as waiting for at most 4 hours, without a new signal.
