#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT="$ROOT/tests/fixtures/homes"
PY07="$ROOT/target/py07"
[ -d "$PY07" ] || git -C "$ROOT" worktree add --detach "$PY07" v0.7.0 >/dev/null
CLI="python3 $PY07/skills/devboard/scripts/devboard.py"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
export DEVBOARD_NOTIFY=0 TZ=America/Sao_Paulo
unset DEVBOARD_AGENT BOARD_ACTOR DEVBOARD_LANG DEVBOARD_TEMPLATE DEVBOARD_ROLLOUTS

build_rich() {
  export DEVBOARD_HOME="$WORK/rich/home"
  local repo="$WORK/rich/repo"; mkdir -p "$repo" "$WORK/rich/files"
  printf '# PRD\nfirst\n' > "$WORK/rich/files/prd v1.md"
  printf 'video-bytes' > "$WORK/rich/files/demo.mp4"
  printf '\xef\xbb\xbf# CRLF\r\n- [ ] one\r\n- [x] two\r\n' > "$WORK/rich/files/crlf.md"
  cd "$repo"
  $CLI init p --title "Projeto Ação" --repo "$repo" >/dev/null
  $CLI add 1 --title "Login" --priority 2 --next "wire it" --tag auth --tag web >/dev/null
  $CLI add 2 --title "Deploy" --wait "DBA: index" --for agent:codex >/dev/null
  $CLI add 3 --title "Checklist CRLF" --md-file "$WORK/rich/files/crlf.md" >/dev/null
  $CLI add 10 --title "Ten" --progress 95 --due 2026-12-24 --estimate 3h >/dev/null
  $CLI set 1 --progress 40 --situation "half way" --note "progress" >/dev/null
  $CLI check 3 1 >/dev/null
  $CLI move 10 final --rank 2 >/dev/null
  $CLI claim 1 --as codex-1 --note "on it" >/dev/null
  $CLI claim 1 --as claude-x --force >/dev/null
  $CLI release 1 --as claude-x --note "done: X; next: Y" >/dev/null
  $CLI ask 2 "Which domain?" --by codex >/dev/null
  $CLI reply 2 1 "app.example.com" --by human >/dev/null
  $CLI ask 1 "Budget ok?" --by claude-x >/dev/null
  $CLI attach 1 "$WORK/rich/files/prd v1.md" >/dev/null
  $CLI attach 1 "$WORK/rich/files/prd v1.md" >/dev/null
  $CLI attach 1 "$WORK/rich/files/demo.mp4" --link >/dev/null
  $CLI detach 1 "prd v1-2.md" >/dev/null
  $CLI init src --title "Source" >/dev/null
  $CLI add a1 --title "Alpha ✓" --board src >/dev/null
  $CLI note a1 "from source" --board src >/dev/null
  $CLI link-card src/a1 >/dev/null
  $CLI init old --title "Old" >/dev/null
  $CLI archive old >/dev/null
  mkdir -p "$DEVBOARD_HOME/rollouts/r1"
  printf '{"meta": {"phases": ["a", "b"]}, "units": {"u1": {"phase": "b", "status": "done", "ts": "2026-10-15T10:00:00-03:00"}}}' > "$DEVBOARD_HOME/rollouts/r1/STATUS.json"
  local exp="$WORK/rich/expected.json"
  python3 - "$CLI" "$repo" "$DEVBOARD_HOME" > "$exp" <<'PY'
import json, subprocess, sys
cli, repo, home = sys.argv[1].split(), sys.argv[2], sys.argv[3]
runs = {k: v for k, v in {
  "summary": ["summary"], "summary_src": ["summary", "--board", "src"], "show_1": ["show", "1", "--events", "0"],
  "show_3": ["show", "3", "--json", "--events", "0"], "show_linked": ["show", "src:a1"], "history": ["history", "--board", "src"],
  "inbox": ["inbox"], "requests_all": ["requests", "--all"], "who": ["who"], "boards_all": ["boards", "--all"],
  "files_1": ["files", "1"], "pending": ["pending"], "audit": ["audit"], "user": ["summary", "--board", "user"],
}.items()}
out = {}
for k, argv in runs.items():
    r = subprocess.run(cli + argv, cwd=repo, capture_output=True, text=True, encoding="utf-8")
    out[k] = {"stdout": r.stdout.replace(home, "<HOME>"), "code": r.returncode}
print(json.dumps(out, ensure_ascii=False, indent=2))
PY
  rm -f "$DEVBOARD_HOME"/*/.lock
  tar -C "$WORK/rich" -czf "$OUT/rich.tar.gz" home expected.json
}

build_damaged() {
  export DEVBOARD_HOME="$WORK/damaged/home"
  mkdir -p "$WORK/damaged"
  cd "$WORK/damaged"
  $CLI init d --title "Damaged" >/dev/null
  $CLI add 1 --title "Torn" --board d >/dev/null
  $CLI note 1 "kept" --board d >/dev/null
  $CLI add 2 --title "No history" --board d >/dev/null
  $CLI add 3 --title "Orphan md" --board d >/dev/null
  printf '{"ts": "2026-10-16T12:00:00-03:00", "by": "agent", "kind": "no' >> "$DEVBOARD_HOME/d/cards/1.jsonl"
  printf '\n{"ts": "2026-10-16T12:00:01-03:00", "by": "agent", "kind": "note", "note": "after torn"}\n' >> "$DEVBOARD_HOME/d/cards/1.jsonl"
  rm "$DEVBOARD_HOME/d/cards/2.jsonl" "$DEVBOARD_HOME/d/cards/3.json" "$DEVBOARD_HOME/d/cards/3.jsonl"
  mkdir -p "$DEVBOARD_HOME/notaboard/cards"
  printf 'x' > "$DEVBOARD_HOME/notaboard/cards/1.md"
  rm -f "$DEVBOARD_HOME"/*/.lock
  tar -C "$WORK/damaged" -czf "$OUT/damaged.tar.gz" home
}

build_rich
build_damaged
echo "fixtures written to $OUT"
