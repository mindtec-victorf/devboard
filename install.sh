#!/bin/sh
set -eu
REPO="${DEVBOARD_REPO:-https://github.com/mindtec-victorf/devboard}"
APP="${DEVBOARD_APP:-$HOME/.local/share/devboard}"
BIN="${DEVBOARD_BIN:-$HOME/.local/bin}"

if [ -n "${DEVBOARD_SRC:-}" ]; then
  mkdir -p "$(dirname "$APP")"; rm -rf "$APP"; ln -s "$DEVBOARD_SRC" "$APP"
elif [ -d "$APP/.git" ]; then
  git -C "$APP" pull --ff-only -q
else
  command -v git >/dev/null 2>&1 || { echo "devboard needs git to download" >&2; exit 1; }
  mkdir -p "$(dirname "$APP")"; git clone -q --depth 1 "$REPO" "$APP"
fi

mkdir -p "$BIN"
chmod +x "$APP/scripts/devboard" 2>/dev/null || true
ln -sf "$APP/scripts/devboard" "$BIN/devboard"
"$BIN/devboard" version >/dev/null || { echo "devboard: could not install the devboard binary" >&2; exit 1; }
echo "devboard: CLI at $BIN/devboard ($("$BIN/devboard" version))"

for agent_home in "$HOME/.codex" "$HOME/.copilot"; do
  [ -d "$agent_home" ] || continue
  mkdir -p "$agent_home/skills"
  ln -sfn "$APP/skills/devboard" "$agent_home/skills/devboard"
  echo "devboard: skill linked into $agent_home/skills/devboard"
done
[ -d "$HOME/.codex" ] && "$BIN/devboard" setup-agent codex
[ -d "$HOME/.gemini" ] && "$BIN/devboard" setup-agent gemini

case ":$PATH:" in *":$BIN:"*) ;; *) echo "devboard: add $BIN to your PATH" ;; esac
echo "devboard: done. Per project: 'devboard setup-agent cursor|copilot|agents', then 'devboard init <id> --title ... --repo .'"
