#!/bin/sh
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BIN="${DEVBOARD_TEST_BINARY:-$ROOT/target/debug/devboard}"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
CRATE=$(grep -m1 '^version = ' "$ROOT/Cargo.toml" | cut -d'"' -f2)
PINNED=$(grep -m1 "^VERSION=" "$ROOT/scripts/devboard" | cut -d= -f2)

out=$(DEVBOARD_BINARY="$BIN" bash "$ROOT/scripts/devboard" --help) || fail "launcher --help exit code"
echo "$out" | grep -q "devboard.py" || fail "launcher --help text"

DEVBOARD_HOME="$WORK/h1" DEVBOARD_BINARY="$BIN" python3 "$ROOT/skills/devboard/scripts/devboard.py" summary --board x 2>"$WORK/err" && fail "shim should fail on a missing board"
grep -q "board 'x' not found" "$WORK/err" || fail "shim error text: $(cat "$WORK/err")"

out=$(DEVBOARD_BINARY="$BIN" bash "$ROOT/scripts/devboard" version) || fail "version"
[ "$out" = "devboard $CRATE" ] || fail "version text: $out"

case "$(uname -s)" in Linux) os=unknown-linux-musl ;; Darwin) os=apple-darwin ;; *) os=pc-windows-msvc ;; esac
case "$(uname -m)" in x86_64|amd64) arch=x86_64 ;; *) arch=aarch64 ;; esac
target="$arch-$os"
mkdir -p "$WORK/releases/v$PINNED"
cp "$BIN" "$WORK/releases/v$PINNED/devboard-$PINNED-$target"
good=$(sha256sum "$BIN" 2>/dev/null | cut -d' ' -f1 || shasum -a 256 "$BIN" | cut -d' ' -f1)
var=$(echo "$target" | tr '-' '_')

sed "s/^SHA256_$var=.*/SHA256_$var=0000000000000000000000000000000000000000000000000000000000000000/" "$ROOT/scripts/devboard" > "$WORK/bad-launcher"
DEVBOARD_RELEASES="file://$WORK/releases" CLAUDE_PLUGIN_DATA="$WORK/cache-bad" bash "$WORK/bad-launcher" version 2>"$WORK/err" && fail "a wrong hash must refuse"
[ $? -ne 0 ] || true
grep -q "checksum" "$WORK/err" || fail "wrong hash message: $(cat "$WORK/err")"
[ -z "$(ls -A "$WORK/cache-bad" 2>/dev/null)" ] || fail "nothing may be cached after a wrong hash"

sed "s/^SHA256_$var=.*/SHA256_$var=$good/" "$ROOT/scripts/devboard" > "$WORK/good-launcher"
out=$(DEVBOARD_RELEASES="file://$WORK/releases" CLAUDE_PLUGIN_DATA="$WORK/cache" bash "$WORK/good-launcher" version) || fail "download and run"
[ "$out" = "devboard $CRATE" ] || fail "downloaded binary output: $out"
[ -x "$WORK/cache/devboard-$PINNED" ] || [ -x "$WORK/cache/devboard-$PINNED.exe" ] || fail "binary not cached"

rm -rf "$WORK/cache2"
printf '{"hook_event_name": "SessionStart", "cwd": "/"}' | DEVBOARD_RELEASES="file://$WORK/releases" CLAUDE_PLUGIN_DATA="$WORK/cache2" bash "$WORK/good-launcher" hook > "$WORK/hookout" || fail "hook with no binary must exit 0"
[ ! -s "$WORK/hookout" ] || fail "hook with no binary must print nothing"
i=0
while [ ! -x "$WORK/cache2/devboard-$PINNED" ] && [ ! -x "$WORK/cache2/devboard-$PINNED.exe" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
[ -x "$WORK/cache2/devboard-$PINNED" ] || [ -x "$WORK/cache2/devboard-$PINNED.exe" ] || fail "the hook must download the binary in the background"

mkdir -p "$WORK/fakebin" "$WORK/h2/bin"
printf '#!/bin/sh\nexit 99\n' > "$WORK/fakebin/bash"; chmod +x "$WORK/fakebin/bash"
cp "$BIN" "$WORK/h2/bin/devboard-$PINNED"
out=$(PATH="$WORK/fakebin:$PATH" DEVBOARD_HOME="$WORK/h2" python3 "$ROOT/skills/devboard/scripts/devboard.py" version) || fail "shim must prefer a cached binary over bash"
[ "$out" = "devboard $CRATE" ] || fail "shim cached binary output: $out"

echo "launcher tests passed"
