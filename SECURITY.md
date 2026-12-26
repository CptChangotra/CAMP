# Security Policy

## Supported Versions
Only the latest release gets security fixes.

## Reporting a Vulnerability
Don't open a public issue. Use **[Security → Report a vulnerability](https://github.com/CptChangotra/CAMP/security/advisories/new)** on this repository.
Include the CAMP version (`camp --version`), your operating system and steps to reproduce. Leave out API keys and private session titles.
I aim to reply within 7 days.

## What CAMP touches
These are promises. If you find a way around one, please report it.

- **Sign-ins:** CAMP never reads another tool's tokens or your browser cookies. It asks the tool itself.
- **Your OpenCode Go key,** the only key it can use, is stored in your system's keychain and sent only to OpenCode, over HTTPS.
- **Hooks:** CAMP changes a tool's settings only after showing you the change. It keeps the few fields it displays and drops the rest, including prompts and code.
- **Network:** requests go to the providers you use, and to GitHub to look for a newer release (turn that off with `check_updates = false` in `config.toml`). There is no telemetry.
- **Updates:** CAMP installs only files from this repository's latest release, over HTTPS, after checking the SHA-256 GitHub lists for them. Releases are not signed by a developer certificate, so this trusts GitHub and this repository.

[docs/providers.md](docs/providers.md) lists every source.
