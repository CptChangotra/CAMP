#!/usr/bin/env bash
# Install dist/CAMP.app, the camp command and zsh completion on macOS.
# scripts/install.sh builds the app and then runs this.
#
# Usage:
#   scripts/install/macos.sh [--no-launch]
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ -d dist/CAMP.app ]] || { echo "Nothing is built yet. Run scripts/install.sh instead." >&2; exit 1; }

folder=${CAMP_INSTALL_DIR:-/Applications}
[[ -n ${CAMP_INSTALL_DIR:-} || -w $folder ]] || folder=$HOME/Applications
mkdir -p "$folder"
app=$folder/CAMP.app
scripts/replace-app.sh dist/CAMP.app "$app"
echo "Installed $app"

prefix=${PREFIX:-}
for dir in /opt/homebrew /usr/local; do
  [[ -z $prefix && -w $dir/bin ]] && prefix=$dir
done
prefix=${prefix:-$HOME/.local}
command=$prefix/bin/camp
completion=$prefix/share/zsh/site-functions/_camp
mkdir -p "$prefix/bin" "$(dirname "$completion")"
# Something else may be called camp as well.
if [[ -e $command && $(readlink "$command") != *CAMP.app/* ]]; then
  echo "Left $command alone, because it is not CAMP's." >&2
else
  ln -sf "$app/Contents/MacOS/camp" "$command"
  ln -sf "$app/Contents/Resources/completions/_camp" "$completion"
  echo "Linked $command, with zsh completion"
fi
case ":$PATH:" in *":$prefix/bin:"*) ;; *) echo "Add $prefix/bin to your PATH to use the camp command." ;; esac

# Connections made from another copy still run that copy.
if grep -qs 'camp.* ingest' ~/.claude/settings.json && ! grep -qF -e "$app/" -e "'$command'" ~/.claude/settings.json; then
  echo "Claude Code is connected to a different copy of CAMP. To use this one, run: $command setup claude"
fi
if [[ ${1:-} != --no-launch ]]; then open "$app"; fi
