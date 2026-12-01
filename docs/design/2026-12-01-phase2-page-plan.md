# devboard 1.1.0 (phase 2: page) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task, in this session (the owner prefers no subagents). Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the 0.7 page with the approved keyboard-first page, served by the same Rust binary, with live updates, one query language and the PR #4 features, while every agent-facing CLI output stays byte for byte the same.

**Architecture:** The server gains four things: every write (page or CLI) is an event in `events`, a `POST /api/ops` batch endpoint built on the `apply` validator, a query module shared by `/api/search` and `devboard search`, and an SSE stream that polls `max(events.seq)` plus card `.md` stamps. The page is rewritten as plain ES modules under `skills/devboard/web/`, starting from the mockup's CSS and markup, and talks only to the API.

**Tech Stack:**
- Rust 1.89, existing crates only (`axum` 0.8, `tokio`, `rusqlite`, `rust-embed`, `serde_json`); SSE is a streamed `Body` with `text/event-stream`, so no new axum feature is needed;
- page: ES modules, no build step, Inter (OFL) embedded as woff2;
- browser tests: Python Playwright (`pytest`, `playwright`), the same tooling as `docs/make-screenshots.py`.

**Spec:**
- `docs/design/2026-12-01-rust-rewrite.md` (§ Query language, § Page, § HTTP API, § Phases item 2, decision 8);
- `docs/design/2026-12-01-phase2-rulings.md` (the owner's rulings 1–12, cited as R1–R12; they win over the design where they differ);
- `docs/design/mockups/board.html` (the approved look);
- PR #4 description (For you delivery and order, reply with files, short history; its fixed card size is overruled by R7).

**Out of scope:** team mode, tokens, remote CLI and `GET /api/whoami` (1.2); MCP (1.3); the deferred minors of `phase1-rulings.md`; macOS 1.0.0 binaries.

## Global Constraints

- **CLI output does not change.** The 167 golden cases pass byte for byte. New CLI surface is additive only: `devboard search "<query>"`, `--watch` on `summary` and `inbox`. `apply` keeps the 0.7 op set and its `unknown op` message.
- **The 0.7 routes stay** and keep their responses; new routes are added next to them in `src/server/mod.rs`.
- **Every write is an event** (R4). Board-level changes (archive, unarchive, background, For you order) are events with `card = ''`. `archive_log` keeps being written too, for `export`.
- **The page writes only through `POST /api/ops`** (R5). Uploads stay on the 0.7 multipart route, because bytes do not fit a JSON batch.
- **Priority stays numeric** (R3). The query accepts `me` = `user`, `p:high` = `p:1`, `p:medium` = `p:2`, `p:low` = `p:>=3`.
- **No network** from the page: fonts and built-in backgrounds are embedded. The only optional call is the Pexels search when `PEXELS_API_KEY` is set (design § Page).
- **Motion:** 160–420 ms on `cubic-bezier(.2,.8,.2,1)`; background crossfade 600 ms after load; `prefers-reduced-motion` turns all of it off; without View Transitions, views switch at once.
- **Columns** are 365 px wide, fixed; 5 fit 1920 px; the board scrolls sideways otherwise. Card height is variable (R7); titles clamp at 3 lines with the full text in `title`.
- **i18n:** new keys go into `web/i18n/en.json` first; other languages fall back to English per key.
- **Code rules:** English everywhere in the repo; no code comments, only doc comments on items; TDD; every decision outside this plan goes into `2026-12-01-phase2-rulings.md`.
- **Builds:** `CARGO_BUILD_JOBS=2`.
- **Owner review** (R12): every screen or control the mockup does not draw is shown to the owner through AnyFeedback (`D:\projetos\skills\anyfeedback`) before its task counts as done.

## Review Focus

1. **Board-level events leaking into card readers.** An event with `card = ''` must not show in `history`, `show`, `audit`, `export` (no `cards/.jsonl`) or the hook. Owner: Task 1, `board_events_stay_out_of_card_readers`.
2. **A write from another process while the page is open** (an agent's CLI). The SSE stream must deliver it within 1 s, because the server cannot see other processes' writes in memory. Owner: Task 3, `sse_sees_cli_write`.
3. **Delivering a claimed card from For you.** Without `force` the batch fails with 409 and the claim in the body, and nothing is written; with `force` the card moves and the claim's owner sees `forced_from` in history. Owner: Task 2, `ops_move_claimed_needs_force`.
4. **Query text with accents, quotes and unknown keys.** `tag:"Fase 0"`, `ação` matching `acao`, and `foo:bar` (unknown key) giving a usage error that names the key, not an empty result. Owner: Task 4, `query_quotes_accents_unknown_key`.
5. **A stale page writing over a newer card.** An op carrying an `etag` that no longer matches fails the whole batch with 409, and the page reloads that card instead of retrying blindly. Owner: Task 2, `ops_stale_etag_conflicts`; Task 7, browser test `stale_edit_reloads`.

---

## File Structure

| File | Responsibility |
|---|---|
| `src/store/board.rs`, `src/store/admin.rs` | board-level events (`append_board_event`), archive as event |
| `src/store/read.rs`, `src/migrate/export.rs`, `src/store/admin.rs` (`audit`) | skip `card = ''` |
| `src/cli/apply.rs` | `plan(.., set: OpSet)`; extended ops for `/api/ops` |
| `src/server/ops.rs` (new) | `POST /api/ops` |
| `src/server/live.rs` (new) | `GET /api/events` SSE, shared change detector |
| `src/query.rs` (new) | query parser and matcher |
| `src/server/mod.rs` | new routes, static files by path, background routes |
| `src/special/userboard.rs` | Done column, own order, delivery |
| `src/cli/args.rs`, `src/cli/commands.rs` | `search`, `--watch` |
| `skills/devboard/web/` | the new page (replaces `index.html`, `app.js`, `app.css`) |
| `skills/devboard/web/backgrounds/` | built-in WebP backgrounds and `credits.json` |
| `tests/ops.rs`, `tests/live.rs`, `tests/query.rs` (new) | integration tests |
| `tests/web/` (new) | Playwright tests and screenshot comparison |

---

### Task 1: Every write is an event

**Files:**
- Modify: `src/store/board.rs`, `src/store/admin.rs:30-40`, `src/store/read.rs`, `src/migrate/export.rs:19-31`
- Test: `tests/cli_misc.rs`

**Interfaces:**
- Produces: `fn append_board_event(ctx: &WriteCtx, board: &str, kind: &str, payload: Map<String, Value>, by: &str) -> Result<i64>` in `board.rs`, returning the new `seq`. Kinds used in this plan: `archive`, `unarchive`, `background`, `user_order`.
- Produces: `fn max_seq(conn: &Connection) -> Result<i64>` in `read.rs`.
- `set_archived` writes its `archive_log` line and the `archive`/`unarchive` event in the same transaction.

- [ ] **Step 1: Write the failing tests.**
  - `archive_is_an_event`: after `devboard archive` on board `p`, `SELECT kind, card FROM events WHERE board='p' ORDER BY seq DESC LIMIT 1` is `("archive", "")`.
  - `board_events_stay_out_of_card_readers`: after archive + unarchive, `history`, `show 1`, `audit` and `export --format files` print what they printed before (compare against a run without the archive), and the export has no `cards/.jsonl`.
- [ ] **Step 2:** Run `CARGO_BUILD_JOBS=2 cargo test --test cli_misc`. Expected: FAIL.
- [ ] **Step 3: Implement.** Every per-board events query in `read.rs` and `export.rs` (the only readers of `events` besides `import.rs`) adds `AND card <> ''`; `audit` and the hook read through `read.rs`. `rev()` keeps counting all events, so the 0.7 page also refreshes on board changes.
- [ ] **Step 4:** Run `CARGO_BUILD_JOBS=2 cargo test`. Expected: PASS, golden included.
- [ ] **Step 5:** Commit `feat: board-level changes are events`.

### Task 2: `POST /api/ops`

**Files:**
- Modify: `src/cli/apply.rs`
- Create: `src/server/ops.rs`
- Modify: `src/server/mod.rs` (route)
- Test: `tests/ops.rs`

**Interfaces:**
- Consumes: `append_board_event` (Task 1), the `Board` and `talk.rs` writes.
- Produces: `pub enum OpSet { Apply07, Page }` and `plan(db, board, ops, set: OpSet) -> Result<Vec<Op>>`; the CLI passes `Apply07`, so its messages do not change.
- `OpSet::Page` adds these ops (design decision 8, limited to what the page needs):
  - `move {card, status, rank?, force?}`;
  - `message {card, text}` and `reply {card, n, text, files?: [name]}`;
  - `detach {card, name}`;
  - `md {card, text}`;
  - `archive {}` and `unarchive {}`;
  - `background {value: {kind: "builtin"|"gradient"|"upload", id}}`;
  - `user_order {cards: ["<board>:<card>", ...]}`, valid only on board `user`.
- Every op accepts an optional `etag`; a mismatch is a `Conflict`.
- Produces: `POST /api/ops` with body `{"board", "ops", "by"?}`. `by` defaults to `human`. Responses:
  - 200 `{"applied": n, "seq": <max seq after>, "cards": {<id>: view}}`;
  - 400 `{"error": "op <n>: ..."}` for validation;
  - 409 `{"error", "card", "claim"?: {...}}` for a stale etag or, on a `move` to `done` of a claimed card without `force`, the claim.
- On board `user`, `move` routes to the source card (`<board>:<card>`), and `move` to `done` delivers it (R6, PR #4). Any other op on `user` except `user_order` returns 405, as today.
- The whole batch runs in one `Db::write` transaction: all or nothing.

- [ ] **Step 1: Write the failing tests** in `tests/ops.rs` (start a server as `tests/server.rs` does):
  - `ops_batch_all_or_nothing`: a batch `[set ok, check 9]` returns 400 `op 2: checklist has 1 item(s); got 9` and card 1 is unchanged.
  - `ops_stale_etag_conflicts`: `set` with an old etag returns 409 and writes nothing.
  - `ops_move_claimed_needs_force`: card 1 claimed by `codex-1`; on board `user`, `move p:1 done` returns 409 with `claim.agent == "codex-1"`; with `force: true` it returns 200, the source card is `done`, and its history shows `forced_from`.
  - `ops_user_order_keeps_sources`: `user_order` reverses For you; `GET /api/b/user` shows the new order and `GET /api/b/p` keeps its order.
  - `ops_background_round_trip`: `background {kind: builtin, id: "dunes"}` makes `GET /api/b/p` return `board.background` with that value, and `export` keeps the key.
  - `apply_cli_unchanged`: `devboard apply` with a `move` op still fails with the 0.7 `unknown op` message.
- [ ] **Step 2:** Run `CARGO_BUILD_JOBS=2 cargo test --test ops`. Expected: FAIL.
- [ ] **Step 3: Implement** `OpSet`, the new `plan_one` arms, `run` inside one transaction, and `ops.rs`. The For you order lives in `meta` under key `user_order` (a JSON array), written with its `user_order` event; `special::userboard` sorts by it, unknown cards last in their current order. Done becomes a fifth, always-empty column of the `user` board.
- [ ] **Step 4:** Run `CARGO_BUILD_JOBS=2 cargo test`. Expected: PASS.
- [ ] **Step 5:** Commit `feat: POST /api/ops with the page op set`.

### Task 3: Live updates (SSE) and `--watch`

**Files:**
- Create: `src/server/live.rs`
- Modify: `src/server/mod.rs`, `src/cli/args.rs`, `src/cli/commands.rs`
- Test: `tests/live.rs`, golden cases marked `"manual": true`

**Interfaces:**
- Produces: `pub struct Changes { seq: i64, md: Vec<(String, String)> }` and `fn poll_changes(db: &Db, since: i64, stamps: &mut HashMap<(String,String),(i64,i64)>) -> Result<Changes>` in `live.rs`, used by SSE and `--watch`. It reads events with `seq > since` and compares each board's `cards/*.md` `(mtime_ns, size)` with `stamps`.
- Produces: `GET /api/events?since=N` (`text/event-stream`), polling every 500 ms:
  - each new event → `event: ev`, `id: <seq>`, `data: {"seq","board","card","kind"}`;
  - each changed `.md` → `event: md_changed`, `data: {"board","card"}`;
  - `since` greater than `max(seq)` (database replaced by `rebuild` or a new home) → `event: reset`, then the stream continues from `max(seq)`;
  - a comment line `: ping` every 15 s.
- Produces: `--watch` on `summary` and `inbox`: prints the normal output, then after each change prints one empty line and the whole output again; ends on Ctrl-C with exit 0. Without `--watch`, output is unchanged.

- [ ] **Step 1: Write the failing tests.**
  - `sse_sees_cli_write`: open `/api/events?since=<max>`; run `devboard note 1 x` in another process; within 1 s an `ev` with `kind: note` arrives.
  - `sse_md_changed`: write `cards/1.md` with file tools; an `md_changed` for `p/1` arrives within 1 s.
  - `sse_reset_on_future_since`: `since=999999` yields `reset` first.
  - `watch_reprints_summary`: run `summary --watch` with a 3 s kill; a `note` in between makes the output contain the summary twice separated by an empty line.
- [ ] **Step 2:** Run `CARGO_BUILD_JOBS=2 cargo test --test live`. Expected: FAIL.
- [ ] **Step 3: Implement.** The stream is a `Body::from_stream` over a `tokio` interval; reads use `spawn_blocking` and a read-only `Db`. `notify` is not used: the mtime poll works the same on WSL `/mnt/c` and network drives (design § Left to the builder).
- [ ] **Step 4:** Run `CARGO_BUILD_JOBS=2 cargo test`. Expected: PASS.
- [ ] **Step 5:** Commit `feat: SSE events and --watch`.

### Task 4: Query language, `/api/search`, `devboard search`

**Files:**
- Create: `src/query.rs`
- Modify: `src/lib.rs`, `src/server/mod.rs`, `src/cli/args.rs`, `src/cli/commands.rs`
- Test: `tests/query.rs`

**Interfaces:**
- Produces: `pub fn parse(q: &str) -> Result<Query>` and `pub fn matches(q: &Query, board: &str, card: &Map<String, Value>) -> bool`.
- Grammar (design § Query language, R3): space-separated terms, all ANDed; `-term` negates; `key:value` with values quoted by `"..."`; keys `for is col tag p due claimed board has`; anything else without a colon is free text.
  - `for:`: `user`/`me`, `agent`, `agent:<name>`.
  - `is:`: `blocked`, `waiting`, `open` (not done), `claimed`, `done`.
  - `p:`: `N`, `<=N`, `>=N`, `<N`, `>N`, `high`, `medium`, `low`.
  - `due:`: `<date`, `>date`, `date`.
  - `has:`: `files`, `messages`.
  - Free text matches title, next, situation and md, case-folded and without accents (NFD minus combining marks, via a small fold table for Latin-1 and Latin Extended-A).
  - Cards in `done` are excluded unless the query has `is:done` or `col:done`; archived boards are excluded unless `board:` names them.
  - An unknown key fails with `unknown filter 'foo' (for, is, col, tag, p, due, claimed, board, has)`.
- Produces: `GET /api/search?q=` → `[{"board": id, "card": view}]`, 400 on a parse error.
- Produces: `devboard search "<query>"` → one line per match, `<board>  <fmt::line>`, boards in id order; no match prints nothing and exits 0.

- [ ] **Step 1: Write the failing tests.**
  - `query_terms`: on a fixture with cards for each case, each key above returns exactly the expected ids.
  - `query_quotes_accents_unknown_key`: `tag:"Fase 0"` matches; `acao` matches a title `Ação`; `foo:bar` is the usage error above (exit 2 on the CLI, 400 on the API).
  - `query_aliases`: `for:me` = `for:user`, `p:high` = `p:1`, `p:low` matches priority 3 and 7.
  - `search_cli_line`: `devboard search "is:blocked"` prints `p     2 blocked …` in the `summary` line format.
- [ ] **Step 2:** Run `CARGO_BUILD_JOBS=2 cargo test --test query`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `CARGO_BUILD_JOBS=2 cargo test`. Expected: PASS.
- [ ] **Step 5:** Commit `feat: query language, search command and /api/search`.

### Task 5: Page skeleton, routes, static serving, browser harness

**Files:**
- Delete: `skills/devboard/web/index.html`, `app.js`, `app.css`, `fonts/nunito-sans.woff2`
- Create: `skills/devboard/web/index.html`, `css/page.css`, `js/main.js`, `js/api.js`, `js/router.js`, `js/live.js`, `js/i18n.js`, `fonts/inter.woff2` (+ `OFL.txt`)
- Modify: `src/server/mod.rs:29-38` (serve any embedded path with `mime_guess`)
- Create: `tests/web/conftest.py`, `tests/web/test_shell.py`, `tests/web/requirements.txt`

**Interfaces:**
- `api.js`: `get(path)`, `ops(board, ops)` (throws `{status, body}` on 4xx), `search(q)`.
- `router.js`: routes `#/`, `#/b/<board>`, `#/b/<board>/c/<card>`, `#/for-you`; `go(hash)`; `onRoute(fn)`.
- `live.js`: `subscribe(fn)` over `EventSource('/api/events?since=')`, falling back to the 3 s `rev` poll when the stream errors twice.
- `i18n.js`: `t(key, vars)` with per-key fallback to `en`.
- `conftest.py`: fixture `page_at(path)` that starts `devboard serve --port 0` on a temp home seeded by `docs/demo/`, opens Chromium at 1440 and 1920 px, light and dark, reduced motion on and off, and fails the test on any console error.

- [ ] **Step 1: Write the failing browser tests:** `shell_routes` (each route renders its root element), `no_console_errors`, `no_network_outside_origin` (every request goes to the server's origin).
- [ ] **Step 2:** Run `pytest tests/web -k shell`. Expected: FAIL.
- [ ] **Step 3: Implement.** Take the CSS variables, top bar and background layer from the mockup; drop its Google Fonts link and Pexels URLs.
- [ ] **Step 4:** Run `pytest tests/web -k shell` and `CARGO_BUILD_JOBS=2 cargo test --test server`. Expected: PASS (the 0.7 API tests still pass; tests that asserted 0.7 page bytes are updated to the new files).
- [ ] **Step 5:** Commit `feat(page): skeleton, routes and browser harness`.

### Task 6: Board view

**Files:** Create `js/board.js`, `js/card.js`; Modify `css/page.css`; Test `tests/web/test_board.py`

**Interfaces:**
- `card.js`: `renderCard(view) -> HTMLElement` with `#id`, title (3-line clamp, full text in `title`), labelled field chips, the status pill and the claim line.
- Status pill (R10), first match wins: claimed → `Working`; open request or `assignee == user` → `Waiting for you`; `waiting` → `Waiting`; `blocked` → `Blocked`; column `final` → the progress %; started → `Started`; column `done` → `Done`; else `To do`. Colours from the mockup (Working blue, Waiting for you purple, Waiting orange, Done green).
- `board.js`: five 365 px glass columns, drag within and between columns (one `move` op with `rank`), the filter field above the columns (R2, `/` focuses it, filters with `query.js` client rules mirroring Task 4 for the current board's cards), "+ Add a card" (opens an inline title field, `add` op with the next free numeric id) and the column `···` menu with "Move all to…".

- [ ] **Step 1: Write the failing tests:** `board_columns_365`, `drag_moves_card` (API shows the new column and rank), `filter_field_narrows`, `status_pill_order` (one card per pill case), `add_card_inline`, `matches_mockup` (screenshot diff against the mockup board at 1920 px under 2 % pixel difference, background layer masked).
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run. Expected: PASS.
- [ ] **Step 5:** Show the board, the filter field, "+ Add a card" and `···` to the owner in AnyFeedback; apply the comments; record any decision in the rulings.
- [ ] **Step 6:** Commit `feat(page): board view`.

### Task 7: Card drawer

**Files:** Create `js/drawer.js`; Test `tests/web/test_drawer.py`

**Interfaces:**
- Tabs General · Messages · Files · History (mockup naming). General: fields (editable, `set` ops with the card etag), next, situation, checklist (`check` ops), the `.md` (rendered; Edit sends an `md` op).
- An open request comes first, with the reply box: text plus files picked, pasted or dropped (PR #4). Files upload through the 0.7 upload route first; then one `reply` op carries their names. "Not now" closes the request panel for this browser session only, writing nothing.
- History shows the last 5 events and "Show all (N)" (PR #4).
- A 409 reloads the card and shows "This card changed; your edit was not saved."
- Slides from the right; can expand to full width.

- [ ] **Step 1: Write the failing tests:** `drawer_tabs`, `reply_with_pasted_image` (the attachment exists and the reply lists its name), `history_short_then_all`, `stale_edit_reloads`, `request_first`.
- [ ] **Step 2–4:** Run (FAIL), implement, run (PASS).
- [ ] **Step 5:** Show the drawer tabs' contents and "Not now" in AnyFeedback; apply comments.
- [ ] **Step 6:** Commit `feat(page): card drawer`.

### Task 8: Table, home and For you

**Files:** Create `js/table.js`, `js/home.js`, `js/foryou.js`; Test `tests/web/test_views.py`

**Interfaces:**
- Table: mockup columns `# · Title · Status · For · Priority · Due · Estimate · Held by`, plus `Board` on For you and search results; sorted by any column, ascending then descending.
- Home (R9): For you tile first; then groups by the board's first repo folder (`group_label` of `/api/boards`), "Other" for boards without one, rollouts in their own group; archived boards behind "Show archived"; each tile shows its background, title, card count and badges (agents working, for you, read only).
- For you: the `user` board with a Done column; drag reorders (`user_order` op) or moves the source card (`move` op); a drop on Done of a claimed card asks "<agent> holds this card. Deliver anyway?" and resends with `force: true` on yes (R6).

- [ ] **Step 1: Write the failing tests:** `table_sorts`, `home_groups_and_archived`, `for_you_reorder_keeps_source`, `for_you_deliver_claimed_asks`.
- [ ] **Step 2–4:** Run (FAIL), implement, run (PASS).
- [ ] **Step 5:** Show For you and the home groups in AnyFeedback; apply comments.
- [ ] **Step 6:** Commit `feat(page): table, home and For you`.

### Task 9: Palette, keyboard, transitions, themes

**Files:** Create `js/keys.js`, `js/palette.js`, `js/motion.js`; Test `tests/web/test_keys.py`

**Interfaces:**
- Keys (design § Page): `Ctrl K`/`⌘K` palette (boards, cards via `/api/search`, actions move/assign/archive), `/` filter, `j`/`k`/arrows cards, `h`/`l` columns, `Enter` open, `Esc` close, `1`–`5` move to `todo blocked doing final done`, `a` assign, `m` message, `g h` home, `g u` For you, `?` help. Keys are ignored while typing in a field. Focus ring always visible.
- Motion: View Transitions for view switches (staggered 40 ms), tile-to-board shared element, drawer slide, palette and picker scale from anchor, all 160–420 ms on `cubic-bezier(.2,.8,.2,1)`; off under `prefers-reduced-motion`; instant without View Transitions.
- Themes: light and dark from the mockup, following the system with a toggle saved in `localStorage`.

- [ ] **Step 1: Write the failing tests:** `keys_navigate_and_move`, `palette_jumps_to_card`, `keys_ignored_in_inputs`, `reduced_motion_has_no_transitions` (no running animations after a view switch), `dark_theme_contrast` (axe-core contrast check passes in both themes).
- [ ] **Step 2–4:** Run (FAIL), implement, run (PASS).
- [ ] **Step 5:** Commit `feat(page): palette, keyboard, motion and themes`.

### Task 10: Backgrounds

**Files:** Create `skills/devboard/web/backgrounds/*.webp`, `credits.json`, `js/picker.js`; Modify `src/server/mod.rs`; Test `tests/ops.rs`, `tests/web/test_picker.py`

**Interfaces:**
- **Licence first.** Read the current Pexels licence. If it allows shipping the photos in an MIT repo and binary, embed 8 landscapes (1920 px WebP, about 250 KB each) with photographer credits in `credits.json`. If not, ship gradients only and record that in the rulings; photos are then downloaded to `<home>/_backgrounds/` when the user picks one, and the plan's built-in list becomes a download list.
- Routes: `GET /bg/<id>.webp` (built-in, long cache), `POST /api/b/<board>/background` (multipart upload stored as `<home>/<board>/_bg.<ext>`, then a `background` op with `kind: upload`), `GET /api/b/<board>/background` serves the upload.
- With `PEXELS_API_KEY` set, the picker shows a search box that calls `GET /api/pexels?q=` (server-side, key never sent to the page).
- Picker: grid of built-ins, a gradient, upload; the change crossfades 600 ms after the image loads; credit bottom-left.

- [ ] **Step 1: Write the failing tests:** `background_upload_survives_reload_and_export`, `picker_crossfade_after_load`, `pexels_hidden_without_key`.
- [ ] **Step 2–4:** Run (FAIL), implement, run (PASS).
- [ ] **Step 5:** Commit `feat(page): backgrounds`.

### Task 11: Screenshots, README, release 1.1.0

**Files:** Modify `docs/make-screenshots.py`, `README.md`, `CHANGELOG.md`, `Cargo.toml`, `.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`, `.github/workflows/tests.yml`

- [ ] **Step 1:** Rewrite `make-screenshots.py` to run `devboard serve` (the binary) and capture `board.png`, `card.png`, `home.png` and `demo.gif` with Playwright; regenerate them.
- [ ] **Step 2:** Add a Linux CI job that installs Playwright Chromium and runs `pytest tests/web`.
- [ ] **Step 3:** Bump to 1.1.0 in `Cargo.toml`, `plugin.json`, `marketplace.json`; write the CHANGELOG entry; update the README pictures and the `search`/`--watch` lines.
- [ ] **Step 4: Verify:** `CARGO_BUILD_JOBS=2 cargo test`, `bash tests/launcher.sh`, `cargo test --release --test perf -- --ignored`, `pytest tests/web`. Expected: all green, zero console errors.
- [ ] **Step 5:** Open the PR `feat/page-1.1` → `main`; close PR #4 pointing to it. After the owner merges, tag `v1.1.0`, merge the checksums PR the release workflow opens, and bump `devboard` in `mindtec2014/claude-skills` and `francis:devboard`. Each of these outward steps waits for the owner's go.
