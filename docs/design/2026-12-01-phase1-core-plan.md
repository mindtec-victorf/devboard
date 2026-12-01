# devboard 1.0.0 (phase 1: core) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the Python 0.7 CLI and server with one Rust binary on SQLite. Agents, scripts and the 0.7
page must not notice any change, and every 0.x home migrates on first run without loss.

**Architecture:** One crate, `devboard`, at the repo root. A storage layer on `rusqlite` holds boards,
cards, events and their projections. `.md` card text and attachments stay files at their 0.7 paths. A
`clap` CLI and an `axum` server call the same store. Golden tests record the 0.7 Python output for each
case and assert that the Rust binary prints the same bytes after normalisation.

**Tech Stack:**
- Rust 1.80+;
- `rusqlite` (`bundled`), `serde`, `serde_json` (`preserve_order`), `clap` 4 (derive);
- `axum` 0.8, `tokio`, `rust-embed`;
- `sha1`, `sha2`, `time` (`local-offset`, `formatting`, `parsing`), `dirs`;
- dev: `tempfile`.

**Spec:**
- `docs/design/2026-12-01-rust-rewrite.md` (the design);
- `docs/design/compat-contract.md` (the contract, cited below as §N);
- `docs/design/mockups/board.html` (phase 2 only).

**Out of scope here.** Each of these phases gets its own plan:
- **1.1 (phase 2):** the new page, `search`, `--watch`, SSE.
- **1.2 (phase 3):** team mode, tokens, `md`, new `apply` ops, `/api/ops`, remote CLI.
- **1.3 (phase 4):** MCP.

## Global Constraints

- **Output.** Every string the 0.7 CLI prints is reproduced byte for byte, including:
  - the literal `devboard.py` in hints;
  - `—`, `·` and `→`;
  - banker's rounding;
  - `True`/`2.0` in event lines;
  - two trailing spaces in `files` lines.

  §0–§10 of the contract are the source. The only exceptions are the deviations listed under
  "Compatibility decisions" and "Decisions from the design review" in the design.
- **Exit codes:**
  - 0 = ok;
  - 1 = `validate`/`audit` findings;
  - 2 = usage, `BoardError`, `NotFound`, `ReadOnly`, I/O;
  - 3 = `Claimed`/`Conflict`, checked before 2.
- **Errors print** as `error: <msg>` (exit 2) or `conflict: <msg>` (exit 3) on stderr.
- **Data root:** `DEVBOARD_HOME`, default `~/.devboard`; empty counts as unset. The database is
  `<home>/devboard.db`. Card text stays at `<home>/<board>/cards/<id>.md`, attachments at
  `<home>/<board>/files/<card>/`, and hook state at `<home>/.seen/<name>.json`.
- **Etag** = first 12 hex characters of `sha1(canonical card JSON bytes + b"\0" + md bytes)`. The
  canonical JSON uses the key order `id, title, status, started, progress, blocked, waiting, assignee,
  priority, rank, tags, estimate, due, situation, next, updated`, drops null and `[]`, indents by 2,
  keeps non-ASCII as is, and ends with `\n`.
- **Timestamps:** local time, seconds precision, numeric offset (`2026-10-16T12:00:01-03:00`), never
  `Z`.
- **No network** except the launcher's download (Task 13). No telemetry.
- **No code comments** except doc comments on items, written in English and stating the full
  behaviour.
- **Local builds:** run with `CARGO_BUILD_JOBS=2`, because unbounded Rust builds have frozen this WSL
  machine.
- **Repo hygiene:** no `bin/` folder and no `.cmd` file in the repo.
- **Concurrency:** writes run in `BEGIN IMMEDIATE` transactions with `busy_timeout = 5000`. In local
  mode the journal is WAL; in shared mode it is `DELETE` with the `mkdir` lock (Task 9).

## Review Focus

These are the inputs and failure modes most likely to hurt real users. No task's tests would catch
them by accident, so each one is pinned by a test in the task named after it.

1. **A home that 0.7 left half-written.** Examples: a torn `.jsonl` line, a card `.json` without a
   `.jsonl`, a `.md` without a `.json`, a board folder without `board.json`. The migration must import
   everything it can read, count what it skipped, and never stop halfway. Owner: Task 10,
   `migrate_torn_and_orphans`.
2. **Two processes writing the same card at the same moment.** Examples: two agents' CLIs, or an agent
   plus the page. Message numbers must never repeat and no event may be lost. Owner: Task 9,
   `twelve_writers_unique_message_numbers` (WAL and shared mode).
3. **A 0.7 process still running after the migration.** It writes a new `cards/*.jsonl` line or
   creates a board. The next 1.0 command imports it and loses nothing. Owner: Task 10,
   `stray_legacy_files_are_imported`.
4. **The hook with a locked database, a missing home or a corrupt database.** It prints nothing,
   exits 0, and takes under 200 ms. Owner: Task 11, `hook_silent_on_locked_db` and
   `hook_silent_on_corrupt_db`.
5. **Non-ASCII everywhere:** accented titles, emoji, CRLF `.md` files with a BOM, file names with
   U+202E. Output stays byte-identical to 0.7: hook ASCII-escaped, CLI raw UTF-8. Owner: Task 3,
   `golden: unicode_titles`; Task 5, `safe_name_cases`; Task 11, `hook_ascii_escapes`.

---

## File Structure

```
Cargo.toml                       crate "devboard", bin "devboard"
src/main.rs                      parse args, dispatch, map errors to exit codes
src/error.rs                     BoardError and exit-code mapping
src/model/{ids,card,derive,time,names}.rs   pure rules (no I/O)
src/store/{db,schema,board,read,home,lock,templates}.rs   SQLite + files
src/special/{userboard,rollout,links}.rs    read-only and linked boards
src/migrate/{import,export}.rs   0.x import, stray import, export to files
src/cli/{args,fmt,commands,apply,hook,setup_agent}.rs   CLI surface
src/server/{mod,routes,files,assets}.rs     0.7 HTTP API + embedded web/
src/notify.rs                    desktop notices
tests/golden/record.py           runs a case against Python 0.7 and stores the expected output
tests/golden/cases/*.json        one case per file
tests/golden/expected/*.json     recorded output
tests/golden.rs                  replays every case against the Rust binary
tests/{concurrency,migrate,hook,server,perf}.rs
skills/devboard/scripts/devboard.py         becomes the shim (Task 13)
scripts/devboard                            becomes the binary launcher (Task 13)
.github/workflows/{tests,release}.yml
```

`skills/devboard/templates/` and `skills/devboard/web/` stay where they are. The binary embeds them
with `rust-embed`, using these paths.

---

### Task 1: Scaffold and golden harness

**Files:**
- Create: `Cargo.toml`, `src/main.rs`, `src/error.rs`
- Create: `tests/golden/record.py`, `tests/golden/cases/help_exit.json`, `tests/golden.rs`
- Modify: `.gitignore` (add `/target`)

**Interfaces:**
- Produces: `enum BoardError { Usage(String), NotFound(String), ReadOnly(String), Claimed(String), Conflict(String, serde_json::Value), Io(String), Findings }` with `fn exit_code(&self) -> i32` and `fn render(&self) -> String`.
- Produces: the case format `{"name": str, "setup": [[argv]...], "run": [argv], "env": {k: v}, "stdin": str|null, "cwd": "home"|"repo"|"outside"}`.
- Produces: the expected format `{"stdout": str, "stderr": str, "code": int}`.
- Produces: `normalize(text: &str, home: &Path, repo: &Path) -> String`, mirrored in `record.py`. It replaces, in this order:
  - ISO timestamps → `<TS>`;
  - `YYYY-MM-DD HH:MM` → `<TSM>`;
  - standalone `HH:MM` → `<HM>`;
  - `etag: [0-9a-f]{12}` → `etag: <ETAG>`;
  - `sha1 [0-9a-f]{12}` → `sha1 <SHA>`;
  - the home path → `<HOME>`;
  - the repo path → `<REPO>`;
  - any `python3 <path>/devboard.py` or launcher path → `<CLI>`.

- [ ] **Step 1:** Tag the Python baseline: `git tag v0.7.0 51f9fab` (local; pushed with the release in Task 13).
- [ ] **Step 2: Write `record.py`.** For each case it:
  - creates a temp home and a temp repo folder;
  - sets the test-isolation env (§3 last paragraph), `TZ=America/Sao_Paulo` and `DEVBOARD_NOTIFY=0`;
  - runs `setup`, then `run`, through `python3 <git worktree of v0.7.0>/skills/devboard/scripts/devboard.py`;
  - normalises the output and writes `expected/<name>.json`.

  Usage: `python3 tests/golden/record.py [case ...]`.
- [ ] **Step 3: Write `tests/golden.rs`.** For every `expected/*.json`, run the same case with `env!("CARGO_BIN_EXE_devboard")` and the same env, normalise, and `assert_eq!` stdout, stderr and code. A failure message names the case.
- [ ] **Step 4: Add the first case.** `help_exit` runs `["--help"]` and expects code 0 with stdout containing `devboard.py`. Record it, then run `cargo test --test golden`. Expected: FAIL (the binary prints nothing).
- [ ] **Step 5: Implement `main.rs`.** It parses a clap command named `devboard.py` with the 0.7 module docstring as `about` (contract §1.1) and maps `BoardError` to stderr and the exit code. Run `cargo test --test golden`. Expected: PASS once help output is normalised.

  Golden `--help` text is compared only by exit code and the `devboard.py` substring (design decision 5). `record.py` marks such cases `"match": "contains"`.
- [ ] **Step 6:** Commit `chore: rust crate and golden harness against v0.7.0`.

### Task 2: Pure model rules

**Files:**
- Create: `src/model/ids.rs`, `card.rs`, `derive.rs`, `time.rs`, `names.rs` (with `#[cfg(test)]` modules)

**Interfaces:**
- Produces, in `ids.rs`:
  - `check_id(kind: &str, v: &str) -> Result<(), BoardError>`, regex `^[a-z0-9][a-z0-9-]{0,40}$`;
  - `check_agent(name) -> Result<String>`;
  - `check_by(by) -> Result<String>`;
  - `parse_ttl(&str) -> Result<i64 /*secs*/>`;
  - `parse_assignee(&str, cwd: &Path) -> Result<Assignee>` and `format_assignee(&Assignee) -> String`;
  - `assignee_for(value: &str, cwd: &Path, agent: Option<&str>) -> bool`.
- Produces, in `card.rs`:
  - `struct Card(serde_json::Map)`, with `canonical(&self) -> String`;
  - `const FIELD_ORDER: [&str; 16]`;
  - `validate_changes(Map) -> Result<Map>`, which keeps insertion order and returns the first error, with the §1.4 texts verbatim.
- Produces, in `derive.rs`:
  - `COLUMNS = ["todo","blocked","doing","final","done"]`;
  - `checklist(md) -> Vec<(usize, bool, String)>`;
  - `progress(card, md) -> Option<i64>`;
  - `progress_source(md) -> &str`;
  - `column(card, prog) -> &str`;
  - `toggle(md, n, done) -> Result<(String, String)>`;
  - `round_half_even(f64) -> i64`.
- Produces, in `time.rs`:
  - `now() -> String`, which honours `DEVBOARD_NOW` (RFC 3339) for tests;
  - `parse_ts(&str) -> Option<i64>`;
  - `short_time(iso) -> String` (§0);
  - `iso(ts: i64) -> String`.
- Produces, in `names.rs`: `safe_name(&str) -> String` (§10 item 20).

- [ ] **Step 1: Write the failing tests**, ported from the 0.7 tests with the same values:
  - `test_derive.py:5-63`: the checklist regex, fences, BOM, CRLF toggle, and `2/3 → 67`;
  - `round_half_even(12.5)==12`, `(72.5)==72`, `(62.5)==62`;
  - `test_store.py:90-110`: the `validate_changes` error texts;
  - `test_assign.py:33-47, 69-70, 257-260`: assignee forms and rank rejection;
  - `test_store_ux.py:110-115, 167-177`: the `safe_name` cases (`CON.txt`→`_CON.txt`, `nul`→`_nul`, U+202E stripped, 200-byte cap keeping an extension of 16 characters or fewer, empty→`file`);
  - `short_time` today versus another day.
- [ ] **Step 2:** Run `cargo test --lib model`. Expected: FAIL to compile.
- [ ] **Step 3:** Implement the five files.
  - The column rule order is §10 item 24.
  - Line split is on `\n` only, then a leading BOM and each line's trailing `\r` are stripped.
- [ ] **Step 4:** Run `cargo test --lib model`. Expected: PASS.
- [ ] **Step 5:** Commit `feat: model rules (ids, validation, derive, time, safe names)`.

### Task 3: SQLite store and the first vertical slice (init, add, set, note, check, move, reads)

**Files:**
- Create: `src/store/db.rs`, `schema.rs`, `board.rs`, `read.rs`, `home.rs`, `templates.rs`
- Create: `src/cli/args.rs`, `fmt.rs`, `commands.rs`
- Test: golden cases under `tests/golden/cases/`

**Interfaces:**
- Produces, in `schema.rs`, `user_version = 1` with these tables:
  - `boards(id PK, meta_json TEXT)`;
  - `cards(board, id, json TEXT, updated TEXT, PK(board,id))`;
  - `events(seq INTEGER PK AUTOINCREMENT, board, card, ts, by, kind, payload TEXT, actor TEXT)`;
  - `messages(board, card, n, ts, by, text, to_, open, reply_json, prev_assignee, PK(board,card,n))`;
  - `claims(board, card PK-part, agent, since, until, until_ts, note)`;
  - `files(board, card, name, size, sha1, mode, path, ts, by, PK(board,card,name))`;
  - `archive_log(seq PK, ts, by, board, archived)`;
  - `rollout_links(path PK)`.

  `payload` holds every event key other than `ts, by, kind`, in original order, so an event serialises back to the exact 0.7 line.
- Produces, in `db.rs`:
  - `Db::open(home: &Path, mode: OpenMode{ReadWrite, ReadOnly}) -> Result<Db>`;
  - `Db::write<T>(&self, f: impl FnOnce(&Tx) -> Result<T>) -> Result<T>` (BEGIN IMMEDIATE; the shared lock hooks in at Task 9).
- Produces, in `board.rs`: `Board { id, meta, dir }` with these writes, each returning `CardView`:
  - `init(home, id, title, repos, template)`;
  - `add(&self, db, cid, title, fields, md: Option<String>, by, src)`;
  - `set(cid, changes, note, by, etag: Option<&str>, src)`;
  - `note(cid, text, by, src)`;
  - `check(cid, n, done, by, etag, src)`;
  - `move_(cid, status, by, etag, src, rank: Option<f64>)`.
- Produces, in `read.rs`:
  - `card_view(cid) -> CardView`, a `serde_json::Map` in §1.8 key order;
  - `detail(cid, events: i64)`;
  - `cards()`;
  - `history(limit)`;
  - `pending()`;
  - `rev() -> String`.
- Produces, in `fmt.rs`:
  - `line(&CardView) -> String` (§1.6);
  - `ev_line(&Event, with_card: bool) -> String`;
  - `py_str(&Value) -> String` (`True`, `2.0`, `None`).
- Produces, in `args.rs`:
  - clap derive for every 0.7 subcommand, with the global flags on each subcommand, `infer_long_args(true)`, `--para` as an alias of `--for`, and the mutually exclusive groups of §1.4;
  - commands not implemented yet return `BoardError::Usage("not implemented")`.

- [ ] **Step 1: Write golden cases and record them.**
  - Cards and edits: `init_and_summary`, `add_fields_line` (expects `  20 doing    70% P3  Multi-tenant | next: close the scope`), `set_nothing_to_change`, `set_note_only`.
  - Checklist: `check_out_of_range` (`checklist has 2 item(s); got 9`), `progress_refused_with_checklist`.
  - Moves: `move_out_of_blocked_clears`, `move_rank_same_column_keeps_auto`, `set_status_auto_unpins`, `block_unpins_dragged`.
  - Reads: `show_default_events`, `history_order_ties`, `pending_lists`, `summary_column_filter`.
  - Edge cases: `card_id_sort_numeric_then_alpha`, `empty_board_one_line`, `unicode_titles`, `abbrev_long_option_prio`, `json_ignored_on_writes`, `board_flag_before_subcommand_is_usage_error`.
  - Templates: `template_unknown` (`unknown template 'nope'; available: etapas, stages`), `lang_pt_template_etapas`.

  Expected outputs come from §1.5–§1.7 and are produced by `record.py`.
- [ ] **Step 2:** Run `cargo test --test golden`. Expected: these cases FAIL.
- [ ] **Step 3: Implement the schema, `Db`, `Board` writes and reads, and `fmt`.**
  - **A write that touches `.md`** writes the file atomically (temp file and rename) inside the transaction closure, keeps the old bytes, and restores them if the commit fails.
  - **`init`** writes `board.json`'s content into `boards.meta_json` and also writes `<home>/<id>/card.md.tmpl` and `<home>/<id>/cards/`, so file-tool edits keep working.
  - **`rev`** = sha1 over `max(seq)` of the board plus the sorted `(name, mtime_ns, size)` of its `cards/*.md`, first 12 hex characters.
- [ ] **Step 4:** Run `cargo test`. Expected: PASS.
- [ ] **Step 5:** Commit `feat: sqlite store, card writes and reads with 0.7 output`.

### Task 4: Claims, messages, requests, notices

**Files:**
- Modify: `src/store/board.rs`, `src/store/read.rs`, `src/cli/commands.rs`
- Create: `src/notify.rs`

**Interfaces:**
- Consumes: `Board`, `Db::write`, `fmt::line`.
- Produces, on `Board`:
  - `claim(cid, agent, ttl_secs, note, force, src)`;
  - `release(cid, agent, note, src)`;
  - `message(cid, text, by, src) -> Message`;
  - `ask(cid, text, by, src) -> Message`;
  - `reply(cid, n, text, by, src) -> Message`;
  - `inbox(to: &str) -> Vec<Message>`;
  - `requests()`;
  - `claims()`.
- Produces: `notify::tell_user(board_title, cid, card_title, text: Option<&str>) -> bool`, following §8. The env var names and the command order are exact.

- [ ] **Step 1: Write golden cases.**
  - Claims:
    - `claim_without_name` (exit 2, stderr contains `--as`);
    - `claim_conflict` (exit 3, `conflict: card '1' is claimed by codex-1 until <HM> (on it); pick another card or use --force`);
    - `claim_renew_keeps_since`, `claim_force_logs_forced_from`, `claim_expired_frees`;
    - `release_wrong_agent` (exit 3), `release_unclaimed` (exit 2);
    - `write_on_claimed_warns` (exit 0, stderr `warning: card 1 is claimed by …`);
    - `who_lines`.
  - Messages: `inbox_and_reply`, `ask_assigns_user`, `reply_hands_back_prev_assignee`, `reply_hands_back_asker`, `reply_hands_back_agent`, `second_request_keeps_user`, `requests_footer`.
- [ ] **Step 2: Write `notify` unit tests.** The body list for a board titled `Project` is `["#2 Deploy: please test on staging", "#1 Login: domain?", "#9 New"]`. `DEVBOARD_NOTIFY=off` returns false. With `DEVBOARD_NOTIFY_CMD='printf "%s|%s" "$DEVBOARD_NOTIFY_TITLE" "$DEVBOARD_NOTIFY_BODY" > out'`, the file `out` holds `devboard · Board|#1 Login`.
- [ ] **Step 3:** Run the tests. Expected: FAIL.
- [ ] **Step 4: Implement.**
  - Message numbers come from `max(n)+1` inside the write transaction.
  - The hand-back follows §7.1.
  - A claim event stores `agent, until, until_ts, note`, plus `forced_from` when forced.
  - The `claims` row is replaced or deleted in the same transaction as its event.
- [ ] **Step 5:** Run the tests. Expected: PASS.
- [ ] **Step 6:** Commit `feat: claims, messages, requests and notices`.

### Task 5: Attachments

**Files:**
- Modify: `src/store/board.rs`, `src/cli/commands.rs`

**Interfaces:**
- Produces, on `Board`:
  - `attach(cid, path, link: bool, by, src) -> FileRec`;
  - `attach_stream(cid, filename, reader, len, by, src) -> FileRec` (used by Task 12);
  - `detach(cid, name, by, src)`;
  - `files(cid)`;
  - `file_path(cid, name) -> PathBuf`.

- [ ] **Step 1: Write golden cases and one unit test.**
  - Golden: `attach_copy_line` (`<card>: attached prd v1.md (copy, <n> B, sha1 <SHA>)`), `attach_copy_dedupe` (`prd v1-2.md`), `attach_case_insensitive_dedupe` (`photo-2.png`), `attach_link_duplicate_refused`, `attach_not_a_file`, `files_two_trailing_spaces`, `detach_unknown`.
  - Unit test: `safe_name_cases` runs the full Task 2 list through `attach`.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3: Implement.** A copy streams to `files/<card>/.<name>.tmp`, then renames. A short stream removes the temp file and returns `upload ended early; nothing was attached`.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `feat: attachments`.

### Task 6: Board resolution, boards, archive, validate, audit

**Files:**
- Modify: `src/store/home.rs`, `src/cli/commands.rs`

**Interfaces:**
- Produces, in `home.rs`:
  - `list_boards(home) -> Vec<BoardRef{id, kind}>`, sorted by id, rollouts included;
  - `resolve(home, cwd) -> Option<String>`, following §1.3: deepest repo wins, ties go to the first id, archived boards are skipped, and paths compare case-insensitively on Windows;
  - `archive(id, on, by)`;
  - `archived() -> HashSet<String>`;
  - `overview() -> Vec<Map>`, with the §7.1 row keys and the reduced key set for error rows.
- Produces: `Board::validate() -> Vec<String>`, `Board::audit() -> BTreeMap<String, Vec<String>>`.
- Leaves for the next phase plan: matching a board's repo by git remote URL (design § Board resolution). It is additive and only matters in team mode, so phase 3 implements it.

- [ ] **Step 1: Write golden cases.**
  - Resolution: `resolve_deepest_wins`, `resolve_sibling_prefix_no_match`, `resolve_none_lists_ids`, `archived_not_resolved_but_opens`.
  - Boards and archive: `boards_double_space` (`p  board`), `boards_empty_hint`, `archive_message`, `unarchive_message`.
  - Checks: `audit_detects_md_drift` (`1: next`, after the test edits the stored card JSON through `sqlite3`), `validate_ok`.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3: Implement.**
  - **`audit`** replays the `create`/`set` events and compares them with `cards.json`, exactly as in the design.
  - **`validate`** also reports links that point to missing cards and torn-line counts recorded at import.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `feat: board resolution, overview, archive, validate, audit`.

### Task 7: Special boards (user, rollout, linked)

**Files:**
- Create: `src/special/userboard.rs`, `rollout.rs`, `links.rs`
- Modify: `src/store/home.rs` (`open_board` dispatch)

**Interfaces:**
- Produces: `trait AnyBoard`, with the read methods of Task 3 plus `readonly() -> bool` and `kind() -> &str`. Implemented by `Board`, `UserBoard`, `RolloutBoard` and `LinkedBoard`.
- Produces: `open_board(home, id) -> Result<Box<dyn AnyBoard>>`, following §1.3 step 8.

- [ ] **Step 1: Write golden cases.**
  - User board: `user_board_sort_priority_first`, `user_board_skips_archived_and_done`, `user_board_write_readonly`, `requests_all_ids`, `init_user_reserved`.
  - Rollouts: `rollout_columns_capitalize` (`Qa review`), `rollout_unknown_phase_last`, `rollout_slug_collision`, `link_rollout_idempotent`, `rollout_ask_readonly` (exit 2, a design deviation), `rollout_requests_empty` (a deviation).
  - Linked cards: `linked_view_rank_null`, `linked_write_goes_to_source`, `linked_move_drops_rank`, `linked_missing_placeholder`, `link_card_not_atomic`, `unlink_not_linked`.

  The two deviation cases are hand-written expected files and are not recorded from 0.7.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3:** Implement following §7.1–§7.3. The `rev` of each kind follows §5.3.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `feat: user, rollout and linked boards`.

### Task 8: apply

**Files:**
- Create: `src/cli/apply.rs`

**Interfaces:**
- Produces: `plan(board, spec) -> Result<Vec<Op>>`, which validates the whole batch first, and `run(board, ops, by, src)`.
- Keeps the 0.7 op set (`add, set, note, check, ask`). The new ops are phase 3.

- [ ] **Step 1: Write golden cases.**
  - `apply_dry_run` expects `ok: 3 op(s) valid for board p (dry run, nothing written)`.
  - `apply_src_14_chars` expects `applied 3 op(s) to board p (src apply:<8 hex>)`, and `history` shows `src` on every event.
  - Errors: `apply_op_prefix_errors`, `apply_invalid_json`, `apply_bad_shape`, `apply_user_board_says_rollout`.
  - Behaviour: `apply_rerun_fails_on_existing`, `apply_check_simulates_md`.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3:** Implement following §2. `check_id` runs before the op kind is looked at.
- [ ] **Step 4:** Run the tests. Expected: PASS.
- [ ] **Step 5:** Commit `feat: apply batches`.

### Task 9: Concurrency and shared homes

**Files:**
- Create: `src/store/lock.rs`
- Modify: `src/store/db.rs`
- Test: `tests/concurrency.rs`

**Interfaces:**
- Produces: `fn detect_shared(home: &Path) -> bool`.
  - `DEVBOARD_SHARED=1|0` wins.
  - On Linux, `statfs` magic numbers mark a shared home: 9p `0x01021997`, cifs/smb `0xFF534D42`/`0xFE534D42`, nfs `0x6969`, fuse `0x65735546`, and the `v9fs` / `drvfs` names from `/proc/mounts`.
  - On other OSes it returns false.
- Produces: `struct HomeLock`, acquired with `mkdir <home>/.lock`.
  - It writes `owner.json` `{host, pid, ts}` and retries every 50 ms for up to 30 s.
  - A lock older than 30 s whose pid is gone on the same host, or any lock older than 120 s from another host, is broken. The breaking is logged to stderr as `warning: removed a stale devboard lock held by <host>:<pid>`.
  - On timeout the error is `board is busy (another writer holds the lock for 30 s)`.
- `Db::write` takes `HomeLock` first when shared.

- [ ] **Step 1: Write `twelve_writers_unique_message_numbers`.** It spawns 12 processes of the binary, each running `message`-equivalent writes (`ask` with different agents) on card 1 at once. It asserts that the message numbers are 1..=12 with no gaps and that `history` holds 12 events. It runs twice: with `DEVBOARD_SHARED=0` and with `DEVBOARD_SHARED=1`.
- [ ] **Step 2: Write `stale_lock_is_broken`.** A `.lock` with a dead pid and a 60 s old timestamp on this host lets a write through, with the warning on stderr.
- [ ] **Step 3:** Run `cargo test --test concurrency`. Expected: FAIL, because shared mode does not exist yet.
- [ ] **Step 4: Implement `lock.rs`** and the pragmas: `journal_mode=DELETE` when shared, else `WAL`.
- [ ] **Step 5:** Run `cargo test --test concurrency`. Expected: PASS.
- [ ] **Step 6:** Commit `feat: shared-home mode with directory lock`.

### Task 10: Migration, stray import, export, rebuild

**Files:**
- Create: `src/migrate/import.rs`, `export.rs`
- Test: `tests/migrate.rs`, `tests/fixtures/homes/` (built by a script, see Step 1)

**Interfaces:**
- Produces: `import_home(home) -> Result<ImportReport{boards, cards, events, torn_lines, legacy_dir}>`.
- Produces: `import_strays(db, home) -> Result<Option<ImportReport>>`. It is called by `main` before every command except `hook` and `hint`, and costs one `read_dir` of `home` plus one `stat` per board folder.
- Produces: `export_files(db, to: &Path)`.
- Produces: `rebuild(db)`, which recomputes `messages`, `claims` and `files` from `events`.
- Produces the CLI commands `migrate [--dry-run]`, `export --format files [--to DIR]` and `rebuild`.

- [ ] **Step 1: Write `tests/fixtures/make_homes.sh`.** It runs the v0.7.0 CLI to build three homes:
  - `rich`: 3 boards, linked cards, an archive, claims, messages, attachments of both kinds, and a CRLF/BOM `.md`;
  - `rollouts`: a home with rollouts;
  - `damaged`: a torn `.jsonl` line, a `.json` without a `.jsonl`, an `.md` without a `.json`, and a folder without `board.json`.

  The homes are committed as tarballs.
- [ ] **Step 2: Write the tests.**
  - `migrate_roundtrip_bytes`: import `rich`, `export --to out`, and compare every `board.json`, `cards/*.json`, `cards/*.jsonl` and `_archive.jsonl` byte for byte with the fixture.
  - `migrate_moves_legacy`: the files sit under `_legacy-0.x/<ts>/` with relative paths kept, while `.md`, `files/`, `card.md.tmpl` and `rollouts/` stay in place.
  - `migrate_torn_and_orphans`: `damaged` imports. The report counts 1 torn line, the orphan `.md` is kept, and `validate` lists both.
  - `migrate_reads_match_python`: the golden outputs recorded on `rich` before migration equal the Rust outputs after migration, for `summary`, `show`, `history`, `inbox`, `who` and `boards --all`.
  - `stray_legacy_files_are_imported`: after the migration, run v0.7.0 `note 1 "late"` and `init late --title Late` on the same home. The next Rust `summary` shows the note and the board, and the stray files move to `_legacy-0.x/`.
  - `stray_conflict_goes_to_conflicts`: a stray `.jsonl` whose history diverges lands in `_legacy-0.x/conflicts/`.
  - `hook_never_migrates`: the hook on an unmigrated home prints the hint and leaves no `devboard.db`.
- [ ] **Step 3:** Run `cargo test --test migrate`. Expected: FAIL.
- [ ] **Step 4: Implement following design § Migration.**
  - **Event order:** global `seq` follows ts, then card id, then line index.
  - **Payload order:** a `serde_json` `preserve_order` map keeps every key's position, so the export is byte-identical.
  - **Old locks:** taken while importing (`fcntl` lock on `<board>/.lock` on POSIX, `LockFileEx` on Windows).
  - **The one-line report** goes to stderr: `migrated <B> boards, <C> cards, <E> events from 0.x (<T> unreadable lines skipped); old files kept in <dir>`.
- [ ] **Step 5:** Run `cargo test --test migrate`. Expected: PASS.
- [ ] **Step 6:** Commit `feat: lossless 0.x migration, stray import, export and rebuild`.

### Task 11: hint, hook, setup-agent

**Files:**
- Create: `src/cli/hook.rs`, `setup_agent.rs`
- Test: `tests/hook.rs`, golden cases

**Interfaces:**
- Produces: `hint_line(db, bid, cwd, agent) -> String` (§4.3). The tail is ` — <CLI> summary`, where `<CLI>` is `devboard` when `which devboard` resolves to this binary's launcher, else `bash "<plugin root>/scripts/devboard"` (design decision 4).
- Produces: `hook(stdin: &str) -> Option<String>`, following §4.2. JSON output escapes non-ASCII as `\uXXXX` and uses separators `", "` and `": "`.
- Produces: `setup_agent(agent, project, print)`, following §6, with the same markers and merge rules. Its last line names the same `<CLI>` as `hint`.

- [ ] **Step 1: Write golden cases.**
  - Hint: `hint_nothing_without_board` (empty stdout, exit 0), `hint_counts` (`Board p: 1 cards (0 in progress, 1 blocked)` prefix, ending `summary`), `hint_claimed_suffix`.
  - Hook: `hook_session_start_line`, `hook_prompt_only_new`, `hook_no_session_id_silent`, `hook_seen_file_name_sanitized` (`ab/c:1` → `abc1.json`).
  - Setup-agent: `setup_agent_merge_keeps_text`, `setup_agent_cursor_header`, `setup_agent_print_writes_nothing`.
- [ ] **Step 2: Write `tests/hook.rs`.**
  - `hook_ascii_escapes`: a title `Ação · ✓` appears as `Ação · ✓`.
  - `hook_silent_on_locked_db`: another connection holds an exclusive lock; the hook prints nothing, exits 0, and takes under 200 ms.
  - `hook_silent_on_corrupt_db`: the database bytes are garbage; the hook prints nothing and exits 0.
  - `hook_reuses_0x_seen_files`: a `.seen/<id>.json` written by 0.7 suppresses the news it lists.
- [ ] **Step 3:** Run the tests. Expected: FAIL.
- [ ] **Step 4: Implement.** The hook opens the database with `SQLITE_OPEN_READ_ONLY`, `busy_timeout = 150`, and wraps everything so that any error prints nothing and exits 0.
- [ ] **Step 5:** Run the tests. Expected: PASS.
- [ ] **Step 6:** Commit `feat: hint, hook and setup-agent`.

### Task 12: HTTP server with the 0.7 API and page

**Files:**
- Create: `src/server/mod.rs`, `routes.rs`, `files.rs`, `assets.rs`
- Test: `tests/server.rs`

**Interfaces:**
- Consumes: `open_board`, the `Board` writes, `attach_stream`, `overview`, `archive`.
- Produces: `serve(home, port: u16, open: bool) -> Result<()>`. It prints `board: serving http://127.0.0.1:<port>/ (Ctrl+C stops)` and binds loopback only.

- [ ] **Step 1: Port `skills/devboard/tests/test_server.py` to `tests/server.rs`.** Same requests, same assertions:
  - Host check with the exact port; `X-Board` on POST and on uploads.
  - Body and status rules: etag key required, `{"etag": null}` skips the check, array body → 400.
  - Read-only and errors: rollout POST → 405, a malformed ledger → 500 without breaking other routes.
  - Decoding: `%23` and `%3A` decoding; i18n path traversal → 404; `n` as a string → 400.
  - Uploads and downloads:
    - upload with `X-Filename: final%20video.mp4`;
    - `Range: bytes=2-5` → 206 `bytes 2-5/10`;
    - CSP `sandbox` except PDF;
    - `.md` served as `text/plain; charset=utf-8`;
    - 409 carries `card` on conflict.
  - Shapes: `/api/b/<id>` returns `board, kind, readonly, rev, cards`.
- [ ] **Step 2:** Run `cargo test --test server`. Expected: FAIL.
- [ ] **Step 3: Implement with `axum`.**
  - The static routes are an exact-match table over `rust-embed` of `skills/devboard/web/`.
  - JSON is compact with default separators and non-ASCII kept.
  - Headers follow §5.1.
  - Every write runs through `spawn_blocking` on the store.
  - `--open` opens the browser with the OS opener.
- [ ] **Step 4:** Run `cargo test --test server`. Then run `devboard serve` and check the 0.7 page by hand: drag a card, tick an item, post a message, upload a file, and see each change survive a reload.
- [ ] **Step 5:** Commit `feat: http server with the 0.7 api and embedded page`.

### Task 13: Distribution (shim, launcher, installers, release, CI)

**Files:**
- Modify: `scripts/devboard`, `skills/devboard/scripts/devboard.py`, `install.sh`, `install.ps1`, `hooks/hooks.json` (unchanged command, verify only)
- Modify: `.claude-plugin/plugin.json`, `marketplace.json` (`1.0.0`), `skills/devboard/SKILL.md`, `README.md`, `CHANGELOG.md`
- Create: `.github/workflows/release.yml`
- Modify: `.github/workflows/tests.yml`
- Delete: `skills/devboard/scripts/boardlib/`, the Python tests (the `v0.7.0` tag keeps them)

**Interfaces:**
- **`scripts/devboard`** (POSIX sh) holds `VERSION=1.0.0` and a `SHA256` line per asset. It:
  1. uses `DEVBOARD_BINARY` when set;
  2. else uses `<cache>/devboard-1.0.0[.exe]`, where `<cache>` is `${CLAUDE_PLUGIN_DATA:-${DEVBOARD_HOME:-$HOME/.devboard}/bin}`;
  3. else downloads the release asset `devboard-1.0.0-<target>` with `curl -fsSL` (falling back to `wget`), checks it with `sha256sum` or `shasum -a 256`, and runs `chmod +x`;
  4. finally `exec`s the binary with `"$@"`.

  When `$1 = hook` and the binary is missing, it starts the download in the background and exits 0 silently. Offline it prints `devboard: download failed; install from https://github.com/<repo>/releases/tag/v1.0.0` and exits 2.
- **`devboard.py` shim** (stdlib only, about 15 lines):
  1. execs the cached binary;
  2. else `bash <repo>/scripts/devboard` when `bash` is on PATH;
  3. else prints the one-line install command for the platform and exits 2.
- **`devboard version`** prints `devboard 1.0.0` (the crate version) and exits 0. Golden case:
  `version_line`, hand-written.
- **Release targets:** `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`.

- [ ] **Step 1: Write the tests.**
  - `tests/launcher.sh` (run in CI): with `DEVBOARD_BINARY` pointing at the built binary, `bash scripts/devboard --help` exits 0 and prints `devboard.py`. `python3 skills/devboard/scripts/devboard.py summary --board x` exits 2 with `board 'x' not found`.
  - A wrong hash makes the launcher refuse: exit 2, nothing cached.
  - `tests.yml` keeps the Windows `install.ps1` job, the `devboard.cmd` checks and the Git Bash hook check. They now run the Rust binary built in the job.
- [ ] **Step 2: Write `release.yml`.** On a `v*` tag it:
  1. builds the 5 targets;
  2. uploads the assets and `SHA256SUMS`;
  3. opens a PR to `main` that writes the hashes into `scripts/devboard` (design decision 9).
- [ ] **Step 3:** Update `install.sh` and `install.ps1` to download the binary the same way, keeping their `setup-agent` and skill-linking steps. `install.ps1` still writes `devboard.cmd`, now pointing at the binary, and keeps the `py -3`/`devboard.py` fallback text that `test_platform.py` checked.
- [ ] **Step 4: Update the docs.**
  - **SKILL.md:** change the Claude Code run line to `bash "${CLAUDE_PLUGIN_ROOT}/scripts/devboard"`. Keep a line saying `python3 .../devboard.py` still works.
  - **README:** install, storage, migration, downgrade with `export --format files`, and shared homes.
  - **CHANGELOG 1.0.0:** every deviation from the design.
- [ ] **Step 5:** Run `cargo test` and `bash tests/launcher.sh`, and push the branch to see CI green on Linux, macOS and Windows.
- [ ] **Step 6:** Commit `feat: 1.0.0 distribution (launcher, shim, installers, release)`.

### Task 14: Performance check

**Files:**
- Create: `tests/perf.rs` (`#[ignore]`, run in CI with `cargo test --release -- --ignored perf`)

- [ ] **Step 1:** Write `perf_targets`. It builds a 1,000-card board with 10 events per card and runs each command 20 times, asserting the median, which leaves room for CI noise:
  - `hook` (SessionStart, then UserPromptSubmit) under 15 ms;
  - `summary`, `show 500`, `inbox` and `who` under 10 ms;
  - `GET /api/boards` with 50 boards of 20 cards under 30 ms.
- [ ] **Step 2:** Run `cargo test --release -- --ignored perf`. Expected: PASS. If it fails, profile with `perf`/`cargo flamegraph`, then add an index or projection column instead of caching in memory.
- [ ] **Step 3:** Commit `test: performance targets`.
