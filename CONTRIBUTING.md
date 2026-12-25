# Contributing to CAMP

Thank you for your interest in **CAMP**! You are free and welcome to contribute, open pull requests, and open issues.

> [!NOTE]
> **Maintainer bandwidth**: The maintainer is a full-time student and is short on time. Please keep pull requests focused, use **draft PRs** for work in progress, and **test before marking a PR ready for review**.

## What helps most

- **Trying CAMP on a real Windows PC.** It has only been tested under Wine.
- **Linux desktops** that show the tray icon or the windows differently.
- **A new provider,** if its vendor documents a way to read limits. See the rules below.

## Before you write code

Read [SPEC.md](SPEC.md). It describes how CAMP is meant to work, and its requirements have IDs you can refer to. If you use a coding agent, point it there first. You own the decisions and the final review, not the agent.

A few rules matter most:

- **Documented sources only.** No reading another tool's tokens or cookies, and no imitating an official client, even if it would work better.
- **Ask before changing a tool's settings.** Show the change, back the file up, and make `--remove` undo it.
- **No telemetry,** and no network requests except to providers the user has.
- **Shared logic goes in `camp-core`,** without any GUI or terminal code. `camp-app` is the menu bar app and `camp-cli` the command.

## Build and test

You need [Rust](https://rustup.rs) 1.95 or newer. On Linux, install the packages listed in [ci.yml](.github/workflows/ci.yml).

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

./scripts/install.sh --build-only    # Build the app into dist/ (macOS and Linux)
./scripts/test-alerts.sh             # Send one made-up alert of each kind (macOS)
./scripts/install-pr.sh 12           # Try pull request 12 next to your own CAMP (macOS)
```

CI runs the first three on macOS, Linux and Windows.

## Pull requests

- One feature or fix per PR, without unrelated edits.
- Say how it makes the user's life easier.
- For anything you can see, attach a before and after picture or recording, in light and dark.
- Add tests for new behavior in `camp-core`.
- For a provider, link the vendor's documentation and add it to [docs/providers.md](docs/providers.md).
- Name the systems you tested on.

## Issues

- **Bugs:** your system, the output of `camp --version` and `camp doctor`, what you did, and what you expected. Check the output for paths you'd rather not share.
- **Ideas:** what gets in your way today, and how CAMP could help.
- **Security problems:** please don't open an issue. See [SECURITY.md](SECURITY.md).

By contributing, you agree that your work is released under [GPL-3.0](LICENSE).
