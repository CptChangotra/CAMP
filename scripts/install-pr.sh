#!/usr/bin/env bash
# Build a GitHub pull request and install it as "CAMP PR", next to your normal CAMP.
#
# Usage:
#   scripts/install-pr.sh <PR number or PR link>
#   scripts/install-pr.sh --remove
#
# Your checkout, your normal CAMP, its settings and the camp command are not
# touched. CAMP PR starts with a copy of your settings. Its Connections and "Open
# CAMP when I log in" switches do change the real ones, so leave those alone.
set -euo pipefail

name="CAMP PR"
root=$(cd "$(dirname "$0")/.." && pwd)
app=${CAMP_INSTALL_DIR:-/Applications}/$name.app
# A separate copy of the code, kept between runs so later builds are faster.
work=$HOME/Library/Caches/camp-pr
data="$HOME/Library/Application Support/CAMP PR"

[[ $(uname -s) == Darwin ]] || { echo "This script needs macOS. Elsewhere: gh pr checkout <number>, then scripts/install.sh" >&2; exit 1; }
if [[ ${1:-} == --remove ]]; then
  osascript -e 'if application id "dev.camp.CAMP.pr" is running then tell application id "dev.camp.CAMP.pr" to quit' 2>/dev/null || true
  [[ -e $work/.git ]] && git -C "$root" worktree remove --force "$work"
  rm -rf "$app" "$data"
  echo "$name is removed."
  exit 0
elif [[ ${1:-} =~ ^([0-9]+)$ || ${1:-} =~ github\.com/CptChangotra/CAMP/pull/([0-9]+) ]]; then
  pr=${BASH_REMATCH[1]}
else
  echo "Usage: $0 <PR number or PR link> | --remove" >&2
  exit 1
fi

echo "==> Downloading PR #$pr"
git -C "$root" fetch -q origin main
main=$(git -C "$root" rev-parse FETCH_HEAD)
git -C "$root" fetch -q origin "pull/$pr/head"
commit=$(git -C "$root" rev-parse FETCH_HEAD)
git -C "$root" log -1 --format='    %h %s (%an)' "$commit"
behind=$(git -C "$root" rev-list --count "$commit..$main")
[[ $behind == 0 ]] || echo "    Note: this PR is $behind commit(s) behind main, so the app will not include them."

# Building runs code on your Mac. Changes to the build itself deserve a look first.
changes=$(git -C "$root" diff --name-only "$main...$commit" -- 'Cargo.toml' '*/Cargo.toml' Cargo.lock '*build.rs' .cargo 'rust-toolchain*' scripts)
if [[ -n $changes ]]; then
  echo "This PR changes how CAMP is built:"
  echo "$changes"
  read -r -p "Read those changes on GitHub first. Build anyway? [y/N] " answer
  [[ $answer == [yY] ]] || exit 1
fi

if [[ -e $work/.git ]]; then
  git -C "$work" checkout -q --force --detach "$commit"
else
  git -C "$root" worktree prune
  git -C "$root" worktree add -q --force --detach "$work" "$commit"
fi

echo "==> Building (the first time takes a few minutes)"
(cd "$work" && CAMP_APP_NAME=$name CAMP_BUNDLE_ID=dev.camp.CAMP.pr CAMP_DATA_DIR=$data scripts/bundle-macos.sh release)

echo "==> Installing"
"$root/scripts/replace-app.sh" "$work/dist/$name.app" "$app"
if [[ ! -d $data ]]; then
  mkdir -p "$data/config" "$data/state"
  cp ~/.config/camp/config.toml "$data/config/" 2>/dev/null || true
  # Claude's numbers only ever reach the normal CAMP, so bring the latest along.
  cp -R ~/Library/Application\ Support/CAMP/inbox "$data/state/" 2>/dev/null || true
fi
open "$app"
echo "Done. PR #$pr is installed as $name. Remove it with: $0 --remove"
