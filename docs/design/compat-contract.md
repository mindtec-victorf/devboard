# devboard: backward-compatibility contract (Python 0.7.0 → Rust)

Source of truth: this repository at commit `51f9fab` (devboard 0.7.0).
Paths below are relative to the repo root. Abbreviations:
`CLI` = `skills/devboard/scripts/devboard.py`, `store` / `apply` / `derive` / `links` / `rollout` /
`userboard` / `server` / `agents` / `notify` = `skills/devboard/scripts/boardlib/<name>.py`,
`T/<file>` = `skills/devboard/tests/<file>`.

Scope: the **external surface** (CLI, stdout/stderr text, exit codes, JSON shapes, env vars, hook
protocol, HTTP API, files that setup-agent/installers write). The on-disk board format and event
schema are covered elsewhere. They appear here only where they leak into output.

Literal outputs marked "observed" were captured by running the Python CLI against a scratch
`DEVBOARD_HOME` (2026-12-01, TZ -03:00).

---

## 0. Global conventions

| Item | Contract | Ref |
|---|---|---|
| stdout/stderr encoding | Always UTF-8 (`errors="replace"`), on Windows too | CLI:21-23 |
| Program name in messages | The literal **`devboard.py`** appears in help text (`usage: devboard.py ...`) and in many hints (`devboard.py inbox`, `devboard.py requests`, `devboard.py reply`, `devboard.py unarchive`, `devboard.py boards lists them`, `devboard.py init`, `devboard.py set --help`, `devboard.py unlink-card`, `devboard.py attach --link`). Tests depend on it (T/test_agents.py:66, T/test_standalone.py:50). | CLI:487, passim |
| Dash glyphs | `—` (U+2014) for "no value", separators `·` (U+00B7), arrow `→` (U+2192) | CLI:28,51,176 |
| Timestamps | Local time with numeric offset, seconds precision, Python `isoformat`: `2026-10-16T12:00:01-03:00`. In UTC the suffix is `+00:00`, never `Z`. | store:163-164, 76-77 |
| "short time" | `HH:MM` when the ISO date part equals today's local date, else `YYYY-MM-DD HH:MM` | store:80-83, T/test_claims.py:75-76 |
| Rounding | Python `round()` = **banker's rounding** (half to even): `round(12.5)=12`, `round(72.5)=72`. Used for checklist progress, summary/overview `avg` and rollout progress. | derive:40, CLI:173, store:932,956, rollout:123 |
| Python `str()` leaks | `True`/`False` (capitalized), floats as `2.0`, `None` as `None` in some texts (see §1.6 and §7.2) | CLI:26-29, rollout:140 |

### 0.1 Exit codes

| Code | When | Ref |
|---|---|---|
| 0 | success, including reads with nothing to show, `hint`/`hook` with no board, `hook` on any internal error | CLI:616, 452-453, 476-477 |
| 1 | `validate` found problems, `audit` found drift. **Also** any uncaught Python exception (traceback on stderr): known cases are `ask`/`requests` on a rollout board (`AttributeError`, §7.2) and corrupted JSON on disk (`ValueError`) | CLI:229, 237 |
| 2 | `BoardError` (and subclasses `NotFound`, `ReadOnly`) → stderr `error: <msg>`; `OSError` → stderr `error: <str(e)>` (e.g. `error: [Errno 2] No such file or directory: '<path>'`); any argparse usage error (usage block plus `devboard.py <cmd>: error: ...`) | CLI:620-625 |
| 3 | `Conflict` (stale etag; cannot happen from the CLI, which never sends an etag) and `Claimed` (another agent's active claim, or `release` by the wrong agent) → stderr `conflict: <msg>` | CLI:617-619, store:51-58 |

Note: `Claimed` and `Conflict` are subclasses of `BoardError`, so the `except` order matters: they must map to 3, not 2 (CLI:617 is checked before 620).

---

## 1. CLI

### 1.1 Parser shape (argparse semantics to reproduce)

- Subcommand required (`dest="cmd", required=True`). Unknown subcommand → exit 2: `devboard.py: error: argument cmd: invalid choice: 'x' (choose from 'boards', ...)` (CLI:489; observed).
- **Global flags exist only on subcommands.** `--board`, `--by` and `--json` come from a `parents=[common]` parser added to **every** subparser (CLI:481-494). `devboard --board p summary` is a **usage error** (exit 2, observed). They can appear anywhere after the subcommand name.
- **Subcommand names cannot be abbreviated**: `summ` fails (observed). **Long options can be abbreviated** by unique prefix (argparse `allow_abbrev` default): `--bo p`, `--js`, `--prio 3` work. An ambiguous prefix is exit 2: `ambiguous option: --un could match --unblock, --unwait, --unassign, --untag` (observed). `--opt=value` form works.
- Positional text starting with `-` is parsed as an option (`note 5 -x` → exit 2 "the following arguments are required: text"). `--` ends options (`note 5 -- -x` works). Observed.
- `-h/--help` on the top level and on each subcommand → exit 0. Top-level help shows the module docstring (CLI:1-8) via `RawDescriptionHelpFormatter`, starting with `usage: devboard.py [-h]` (observed). T/test_agents.py:66 requires `"devboard.py"` in `--help` stdout.
- `--json` is accepted by every subcommand but **honored only by** `boards, summary, show, history, pending, who, inbox, requests, files`. Writes (`add`, `set`, `claim`, ...) print their text line even with `--json` (observed `set 5 --prio 3 --json` → text line).
- `--board ""` counts as absent (falsy → cwd resolution) (CLI:64).

### 1.2 Global flags

| Flag | Type / default | Effect | Ref |
|---|---|---|---|
| `--board ID` | str, default None | Board id; else resolved from cwd (§1.3). `apply` also reads `"board"` from the file. | CLI:482, 64, 242 |
| `--by WHO` | str, default `$DEVBOARD_AGENT` if non-empty, else `$BOARD_ACTOR` if set (**even empty**), else `"agent"` | Actor recorded on writes. Validated: stripped, non-empty, len ≤ 40, else `error: by must be a short non-empty text (agent, human, ...)` exit 2. `BOARD_ACTOR=""` therefore breaks every write (observed). | CLI:483, store:180-183 |
| `--json` | flag | Machine output: `json.dumps(obj, ensure_ascii=False, indent=2)` plus newline | CLI:485, 59-60 |

### 1.3 Board resolution from cwd (`pick`)

Algorithm (`pick` CLI:63-68 → `store.resolve` store:860-876):

1. `bid = --board or resolve(os.getcwd())`.
2. `resolve(cwd)`: `cwd = Path(cwd).expanduser().resolve()` (symlinks resolved, absolute).
3. Iterate `list_boards()`, **sorted by id** (store:840-847; includes rollouts, which are skipped). Skip `kind != "board"`, skip **archived** ids (store:864-867).
4. Load `Board(bid).meta["repos"]`. If loading raises `BoardError` or `ValueError` (bad JSON), skip silently (store:868-871).
5. For each repo path `rp = Path(r)` (used **as stored**; `init` stored it resolved, store:347): match when `cwd == rp` or `rp` is a **path-component ancestor** of cwd (`rp in cwd.parents`). A sibling with a common string prefix does **not** match: `/x/proj` does not own `/x/project` (T/test_resolve.py:13).
6. **The deepest repo wins** (`len(rp.parts)`, T/test_resolve.py:10-12). On a **tie**, the comparison is strict `>`, so the **first board in sorted id order** wins (store:874).
7. No match → `None` → `BoardError`: `no board for <os.getcwd() unresolved>; pass --board (boards: <ids>)`, where `<ids>` is **every** `list_boards()` id joined with `, ` (archived boards and rollouts included), or `none yet (devboard.py init)` when there are none. Exit 2 (CLI:65-67; T/test_cli.py:39-40).
8. `open_board(bid)` (store:850-857): `rollout-*` → read-only rollout board; `user` → the automatic user board; a board with `links` in board.json → LinkedBoard; else a plain Board. Unknown → `NotFound`: `board 'x' not found (devboard.py boards lists them)`. Invalid id → `invalid board id 'X': lowercase letters, digits and '-', max 41 chars`.
- An archived board still opens with an explicit `--board`. Only cwd resolution ignores it (T/test_home.py:47-50).
- On Windows, pathlib compares paths **case-insensitively**. A Rust port must compare case-insensitively on Windows to match.
- `hint`, `hook` and `apply` call `resolve` too. `hint`/`hook` then open `store.Board(bid)` directly (not `open_board`), so **linked cards are invisible to hint/hook** (CLI:434, 471).

### 1.4 Shared card-field flags (`add` and `set`) (CLI:496-519)

| Flag | Type | Change produced | Notes |
|---|---|---|---|
| `--title T` | str | `title` | required on `add`; on `set` only applied when given (CLI:73-74) |
| `--progress N` | int | `progress` | 0-100; refused when the .md has a checklist: `progress comes from the checklist; use check` |
| `--start` | flag | `started: true` | there is no CLI flag to set it back to false |
| `--block TEXT` ⟂ `--unblock` | mutually exclusive | `blocked: TEXT` / `blocked: null` | violating exclusivity → exit 2 (T/test_cli.py:49-52) |
| `--wait TEXT` ⟂ `--unwait` | mutually exclusive | `waiting` | |
| `--for WHO`, alias **`--para WHO`** ⟂ `--unassign` | mutually exclusive, dest `assignee` | `assignee` | WHO ∈ `user`, `agent`, `agent:<name>`, `agent@<repo>`, `agent:<name>@<repo>`; `<name>` = `[A-Za-z0-9][A-Za-z0-9._-]{0,39}`; `<repo>` is expanded and resolved to an absolute path when stored (store:92-116; T/test_assign.py:33-47). `--for ""` = unassign. Bad value: `assignee must be user, agent, agent:<name>, agent@<repo> or agent:<name>@<repo>` (T/test_assign.py:69-70) |
| `--priority N` ⟂ `--no-priority` | int / flag | `priority` / null | ≥ 1 |
| `--tag T` (repeatable), `--untag T` (repeatable) | append lists | `tags = dedupe(current_tags + tag) − untag` (insertion order kept; CLI:97-98) | on `add`, current = []; an empty result is dropped from the card |
| `--estimate T`, `--due YYYY-MM-DD`, `--situation T`, `--next T` | str | same-named field | `due` must match `^\d{4}-\d{2}-\d{2}$` and be a real date |
| `--status S` | choices `todo, blocked, doing, final, done, auto` | `status` (pin); `auto` → `null` (unpin) | invalid choice → argparse exit 2 (T/test_cli.py:127) |

Text fields (`title, blocked, waiting, estimate, situation, next`) are stripped, and empty becomes null (store:217-222). Changes are validated in insertion order with the **first** error raised (store:209-252). Error texts (exact, used with `match=` in T/test_store.py:90-99):
`unknown field 'x'; allowed: <sorted>` · `<k> must be text` · `title cannot be empty` ·
`status must be one of todo, blocked, doing, final, done (or null for automatic)` · `started must be true/false` ·
`progress must be an integer 0-100 or null` · `priority must be an integer >= 1 or null` ·
`tags must be a list of non-empty texts` · `rank must be a number (the card's place in its column; lower goes first) or null` ·
`due must be a date YYYY-MM-DD`.

Write-side automatic behaviors visible to agents:
- On `set`, a new non-empty `blocked`/`waiting` **unpins** a card whose `status` is pinned to something other than `blocked` (store:613-615; T/test_store_ux.py:152-156).
- A `set` that changes nothing writes nothing and logs nothing, and still prints the card (store:621-622; T/test_store.py:63-67). A note-only `set` logs a `note` event (T/test_store.py:70-73).
- `create` event `changes` keep insertion order: **fields first, then title** (observed history line `create started: — → True; title: — → T`).

### 1.5 Subcommands

Every write subcommand prints `line(card)` (format §1.6) unless noted. "warn" = calls `warn_claim` first: when the card has an active claim by an agent ≠ `--by`, stderr gets
`warning: card <id> is claimed by <agent> until <short_time>[ (<note>)]`, and the write still proceeds with exit 0 (CLI:260-268; T/test_cli.py:148-149, 163-168). warn applies to `set, note, check, move, attach, detach`. It does **not** apply to `add, ask, reply, claim, release, apply`.

| Command | Positionals / flags | Output (stdout unless noted) | Ref |
|---|---|---|---|
| `boards` | `--all` (include archived) | see §1.7 | CLI:107-120, 521-522 |
| `archive ID` | | `board <id> archived (devboard.py unarchive <id> brings it back)`. Unknown id → exit 2 NotFound. Works on any id `open_board` accepts (rollouts and `user` too). Appends a record every time (not idempotent in the log). | CLI:123-125, store:901-916 |
| `unarchive ID` | | `board <id> is active again` | CLI:128-130 |
| `init ID --title T [--repo DIR]... [--template NAME]` | `--title` required (may be empty → title = id); `--repo` repeatable, each expanded and resolved against cwd; `--template` default §3 | `board <id> created at <DEVBOARD_HOME>/<id>` (path not resolved). Errors: `board ids starting with 'rollout-' are reserved for rollouts`; `board id 'user' is reserved for the automatic board of what is assigned to you`; `board 'p' already exists`; `unknown template 'nope'; available: etapas, stages` (T/test_store.py:24) | CLI:133-135, 527-531; store:331-352 |
| `add CARD --title T [--md-file F] [fields]` | card id `^[a-z0-9][a-z0-9-]{0,40}$` | line. `--md-file` read as UTF-8; default .md = board template with `{title}` replaced. Duplicate: `card '1' already exists`. Bad id: `invalid card id 'A1': lowercase letters, digits and '-', max 41 chars` | CLI:138-141, 532-535 |
| `set CARD [--note T] [fields]` | | line. Nothing to change and no note → `error: nothing to change (see devboard.py set --help)` exit 2 (T/test_cli.py:45-46). `--note ""` counts as no note. | CLI:144-150, 536-539 |
| `note CARD TEXT` | warn | line. Empty → `note is empty` | CLI:153-156 |
| `check CARD N [--undo]` | N int, 1-based | line. Out of range → `checklist has 2 item(s); got 9` exit 2 | CLI:159-162, 543-546 |
| `summary [--column C]` | `--column` free string (no choices); filters the cards **and** recomputes header counts/avg on the filtered set | §1.7 | CLI:165-179 |
| `show CARD [--events N]` | N int, default **5**, `0` = all (a negative N slices Python-style, `evs[-N:]`) | §1.7 | CLI:182-203, 549-551 |
| `history [--limit N]` | default **30**; `0` = all | one `ev_line` per event, newest first | CLI:206-211, 552-553 |
| `pending` | | lines, or `nothing blocked or waiting` | CLI:214-221 |
| `validate` | | each problem, then `N problem(s)` (exit 1) or `ok` (exit 0) | CLI:224-229 |
| `audit` | | `<card>: f1, f2` lines, then `N card(s) edited outside devboard.py` (exit 1) or `ok: every card matches its history` (exit 0). T/test_cli.py:89-90 expects `1: next` | CLI:232-237 |
| `apply FILE [--dry-run]` | §2 | §2 | CLI:240-250 |
| `claim CARD [--as NAME] [--ttl D] [--note T] [--force]` | `--as` default `$DEVBOARD_AGENT` (**not** `--by`, not `BOARD_ACTOR`); ttl `^(\d+)([mhd])$` with N > 0, default `2h` | line (shows `\| claimed: <agent> (until HH:MM)`). No name → `error: say who you are: --as <agent-name> or DEVBOARD_AGENT=<agent-name> (e.g. codex-1)` exit 2 (T/test_cli.py:141-142). Bad name → `agent name must be 1-40 letters, digits, '.', '_' or '-' (e.g. codex-1, claude-review)`. Bad ttl → `ttl must look like 30m, 2h or 1d`. Held by another → exit 3 `conflict: card '1' is claimed by codex-1 until 12:24 (on it); pick another card or use --force`. The same agent renews (extends `until`, keeps `since`). `--force` takes over and logs `forced_from`. The event `by` is the agent name. | CLI:253-257, 271-272, 560-565; store:680-698 |
| `release CARD [--as NAME] [--note T]` | | line. Not claimed → exit 2 `card '1' is not claimed`. Another agent's claim → exit **3** `conflict: card '1' is claimed by X, not Y` | CLI:275-276; store:700-710 |
| `who` | | `{card:>4} {agent} until {short_time(until)}[ — {note}]  ({title})`, or `nobody has claimed a card` | CLI:279-287 |
| `move CARD STATUS [--rank R]` | STATUS choices = the 5 columns (**no `auto`**); `--rank` float | line. Moving out of `blocked` also clears `blocked` and `waiting` (T/test_cli.py:108-109). With `--rank` and STATUS == current column → only `rank` changes and the column stays automatic (T/test_assign.py:246-250). CLI `move` is signed `--by` (default `agent`); the store default `human` applies to the page only. | CLI:290-293, 571-574; store:666-678 |
| `inbox` | | §1.7 | CLI:296-303 |
| `ask CARD TEXT` | | `<card>#<n> asked the user; the card is assigned to user until they answer (devboard.py requests shows what is open)`. Empty → `request is empty` | CLI:306-310 |
| `requests [--all]` | `--all` = the `user` board (ignores `--board`/cwd) | §1.7 | CLI:313-320 |
| `reply CARD N TEXT` | N int | `<card>#<n> answered`. Errors: `message 3 not found on card '1'` (NotFound, exit 2), `reply is empty`. Answering an answered message adds to its thread | CLI:323-325 |
| `attach CARD PATH [--link]` | warn | `<card>: attached <name> (<copy\|link>, <size> B, sha1 <first 12 hex>)`. Not a file → `<path> is not a file`. `--link` with a duplicate name → `card '1' already has an attachment named 'x'; detach it first`; a copy with a duplicate name gets `-2`, `-3`... suffixes (case-insensitive) | CLI:328-332; store:804-825 |
| `detach CARD NAME` | warn | `<card>: detached <name>`. Unknown → `no attachment 'x' on card '1'` | CLI:335-339 |
| `files CARD` | | `{name}  {mode}  {size} B  {path or ''}` (**two trailing spaces** for copies), or `no attachments` | CLI:342-349 |
| `link-card REF...` | REF = `board/card` or `board:card`, nargs `+` | `board <id>: <N> linked card(s); a write on one goes to its source board`. **Not atomic**: refs are applied one by one, and a later bad ref leaves the earlier ones linked (observed) | CLI:352-356, 594-595 |
| `unlink-card REF...` | | `board <id>: <N> linked card(s)`. Not linked → exit 2 `'p:1' is not linked on board 'q'` | CLI:359-363 |
| `link-rollout PATH` | | `linked as <rollout-id>` (§7.2) | CLI:366-367 |
| `serve [--port N] [--open]` | port int, default **8765** (0 = random) | `board: serving http://127.0.0.1:<port>/ (Ctrl+C stops)` (flushed), then blocks. Ctrl+C → exit 0. Bind error → `error: [Errno 98] Address already in use` exit 2 | CLI:370-372, 600-602; server:273-285 |
| `hook` | stdin JSON | §4 | CLI:423-453 |
| `hint [--cwd DIR]` | | one line (§4.3) or **nothing**; always exit 0, even on internal errors (T/test_cli.py:55-57) | CLI:465-477 |
| `setup-agent AGENT [--project DIR] [--print]` | AGENT choices `agents, codex, copilot, cursor, gemini`; unknown → exit 2 (T/test_agents.py:53-54) | §6 | CLI:456-462, 606-609 |

### 1.6 The card line (`line`) and the event line (`ev_line`) (CLI:26-56)

```
{id:>4} {column:<7} {pct:>4} {prio:<3} {title}[ | for: A][ | blocked: B][ | waiting: W][ | next: N][ | inbox: M][ | asked the user: R][ | files: F][ | claimed: AGENT (until SHORT)]
```
- `pct` = `—` when progress is null, else `70%`. `prio` = `P<n>` when priority is truthy, else `-`.
- Suffixes are added in exactly this order, only when truthy (`messages_open`, `requests_open`, `files_count` > 0).
- There is no truncation: ids longer than 4 characters and columns longer than 7 characters (rollout phases) push the rest of the line right.
- Literal examples:
  - T/test_cli.py:25 → `  20 doing    70% P3  Multi-tenant | next: close the scope`
  - observed → `   2 blocked    — -   Deploy | waiting: DBA: index`
  - observed → `   1 final    95% P2  Login | for: agent:codex | next: wire it | claimed: codex-1 (until 12:24)`
  - observed → `   2 doing      — -   Deploy | for: user | asked the user: 1`
  - observed (linked) → ` p:1 final    95% P2  Login | for: agent:codex | next: wire it | files: 1`

`ev_line(e)`: `"<ts[:16] with T→space>[ #<card>] <by> <kind>[ <changes>][ <note>]"`, joined by single spaces.
- `<changes>` = `k: OLD → NEW` joined by `; `, in event order. Values go through `_fmt`: `None` or `[]` → `—`; a list → `", ".join`; anything else → Python `str()`. So booleans print **`True`/`False`** and floats print as **`2.0`** (`--rank 2` stores `2.0`).
- `#card` appears only in `history` (where events carry `card`). In `show`, the line is prefixed with two spaces and has no `#card`.
- Observed: `2026-12-01 10:24 #2 codex set assignee: — → user`, `2026-12-01 10:28 #5 agent create started: — → True; title: — → T`, `2026-12-01 10:24 agent set progress: — → 95 almost`.
- A check event's note is `[x] <item text>` or `[ ] <item text>` (T/test_cli.py:100).
- Rollout events have an empty ts: the line starts with a space (`   #u1 ledger state phase b · failed` in `show`).

### 1.7 Read formats

**summary** (CLI:165-179)
```
<id> — <title> · <N> cards · avg <A> · <col1> <n1> · <col2> <n2> ...[ · inbox <M> (devboard.py inbox)]
<line per card>
```
- `avg` = Python-rounded mean of the non-null progresses, else `—`. Column counts iterate `board.meta.columns` keys (5 for boards, the phases for rollouts, 4 for `user`).
- The inbox suffix appears only when the sum of `messages_open` > 0.
- T/test_cli.py:24: `proj — Project · 1 cards · avg 70%` prefix. Observed: `p — Project · 3 cards · avg 72% · todo 0 · blocked 1 · doing 1 · final 1 · done 0`.
- An empty board prints just the header (T/test_cli.py:75).
- `--json` → `{"board": <board.json meta>, "cards": [<card view>...]}`.

**show** (CLI:182-203)
```
<line>
  source: <source_board>/<source_id> (<source_title>); writes go there     # linked or user-board card only
  situation: ... / estimate: ... / due: ... / tags: a, b / updated: <iso> / etag: <12hex>   # each only if truthy, in this order
---                                    # only if md.strip() non-empty
<md.rstrip()>
  file: <name> (<mode>, <size> B)       # per attachment
  message #<n> <by>: <text> [OPEN]      # or [answered: <reply text>]
--- events                              # only if there are events
  <ev_line>...
```
- T/test_links.py:161 expects `source: src/a1 (Source)`. The `source:` line is printed for user-board cards too, even though that board is read-only.
- `--json` → the card view plus `md`, `events` (last N), `messages`, `files`.

**history** → `ev_line` per event, sorted by (parsed ts, card id, seq) **descending** (store:440-443; T/test_store_read.py:13-18). `--json` → events plus `card`, `seq`.

**pending** → cards where `blocked` or `waiting` is set, or the column is `blocked` (store:445-446; T/test_store_ux.py:161-164).

**who** → see the table. `--json` → `[{"agent","since","until","note","card","title"}]`.

**inbox** (CLI:296-303)
```
<card>#<n> <ts[:16] T→space> <by>: <text>  (<title>)
<K> message(s) waiting; answer with devboard.py reply <card> <n> "..."
```
- Empty → `nothing waiting for the agent`. Order: (ts, card, n) ascending (store:525-531).
- Messages here are those with `to == "agent"`. Linked cards are included, with id `src:a1` (T/test_links.py:97-101).
- `--json` → `[{"n","ts","by","text","to","open","reply", ["prev_assignee"], "card","title"}]`.

**requests** → same line format. Footer `<K> request(s) waiting for the user`, or `nothing waiting for the user`. With `--all`, card ids are `board:card` (`p:2#1 2026-12-01 10:24 codex: Which domain?  (Deploy)`; T/test_assign.py:119-121). Note: the timestamp here is **not** a short time.

**boards** (CLI:107-120): one row per overview entry (§7.1), filtered by `--all`:
- `<id>  <kind>  <cards> cards, <done> done — <title>`
- `<id>  <kind>  archived — <title>` (archived is checked first)
- `<id>  <kind>  error: <Type>: <msg>` (malformed board/rollout)
- none → `no boards yet (devboard.py init <id> --title ... --repo <folder>)`
- Observed: `user  user  1 cards, 0 done — For you` (always first while non-empty), `p  board  3 cards, 0 done — Project`, `rollout-my-roll  rollout  2 cards, 1 done — R`.
- T/test_cli.py:133-134 checks the `p  board` double spacing.
- `--json` → the overview rows (§7.1), also filtered by `--all`.

**files** → see the table. `--json` → `[{"name","size","sha1","mode","path","ts","by"}]` (`path` is null for copies).

### 1.8 Card view fields (`--json` of summary/show/pending, and the HTTP API)

`Board.card` (store:400-410) = the card file fields, in canonical order (`id, title, status, started, progress, blocked, waiting, assignee, priority, rank, tags, estimate, due, situation, next, updated`; only non-null and non-empty are present), followed by:
`progress` (int|null, derived), `progress_source` (`"checklist"|"manual"`), `checklist` (`[total, done]` or null), `column`, `etag` (12 hex), `messages_open`, `requests_open`, `files_count`, `claimed_by` (null or `{agent, since, until, note}`).
- Key order: when the file already has `progress`, Python's `dict(card, progress=...)` keeps it in its original position.
- `detail` adds `md`, `events`, `messages`, `files` (store:415-422).
- Message object: `{n, ts, by, text, to: "agent"|"user", open, reply: null|{ts,by,text}}`, plus `prev_assignee` when present (store:255-268).
- Variants: linked card (§7.3), user-board card (§7.1), rollout card (§7.2), missing-link placeholder (§7.3).

---

## 2. `apply` (batch)

CLI flow (CLI:240-250):
1. `load(FILE)` (apply:17-25). `OSError` → exit 2 `error: [Errno 2] ...`. Bad JSON → `<path>: invalid JSON (<python msg>)`. Not `{..., "ops": [list]}` → `<path>: expected {"board": "<id>", "ops": [...]}` (T/test_apply.py:75-79).
2. `src = "apply:" + sha1(raw file bytes)[:8]`, 14 characters (T/test_apply.py:30). Every event of the batch carries `src`.
3. Board = `--board` **or** `spec["board"]` **or** `resolve(cwd)`. None → `no board: set "board" in the file or pass --board`.
4. `plan` validates **all** ops before any write (apply:70-81). A read-only board → `ReadOnly("rollout boards are read-only")`; the message says "rollout" **even for the `user` board** (observed).
5. Errors are prefixed `op <1-based index>: ` (T/test_apply.py:38, 47, 62).
6. `--dry-run` → `ok: <N> op(s) valid for board <id> (dry run, nothing written)`, nothing written (T/test_cli.py:73-75).
7. Otherwise `applied <N> op(s) to board <id> (src apply:xxxxxxxx)` (T/test_cli.py:77). `--by` signs every event.

Op schema (apply:1-8, 28-67). `card` is validated with `check_id` **before** the op kind is looked at, so `{"op":"zap","card":"BAD"}` reports `invalid card id`:

| op | fields | validation |
|---|---|---|
| `add` | `card`, `title`, `fields?` (object of card fields, same rules as §1.4; `title` in fields is overridden), `md?` (string; default = board template) | `card 'x' already exists` (board or earlier op); `md must be text`; progress with a checklist in md is refused |
| `set` | `card`, `changes?` (object), `note?` | card must exist (on the board or added earlier in the batch): `card '9' not found`; `set needs changes or note`; progress refused if the md **as it will be** has a checklist |
| `note` | `card`, `text` | `note needs text` (non-empty after strip) |
| `ask` | `card`, `text` | `ask needs text` |
| `check` | `card`, `item` (int, not bool), `done?` (bool, default true) | `check needs an integer item and a true/false done`; out-of-range → `checklist has N item(s); got K`. Toggles are simulated, so later ops see the new md |
| other | | `unknown op 'zap' (add, set, note, check, ask)` |

- Run semantics: ops run in order through the normal store methods (apply:84-97), which means notifications, auto-unpin and hand-back all happen.
- No claim warnings during a batch.
- The run is **not transactional**: a failure during the run (race, I/O) leaves the earlier ops written.
- The same file on an empty board builds the same cards, ignoring `updated`/`etag` (T/test_apply.py:52-58).
- Re-running a file fails at validation because the cards already exist (T/test_apply.py:43-49).
- Linked ids (`src:a1`) cannot be targeted, because `check_id` forbids `:`.

---

## 3. Environment variables

| Var | Default | Effect | Ref |
|---|---|---|---|
| `DEVBOARD_HOME` | `~/.devboard` (empty counts as unset); `~` expanded | Data root (boards, `_archive.jsonl`, `_rollouts.json`, `.seen/`, `rollouts/`) | store:158-160; T/test_standalone.py:12-14 |
| `DEVBOARD_AGENT` | unset | (1) default `--by`; (2) default `--as` for claim/release; (3) agent name used by `hint`/`hook` to match `agent:<name>` assignees. Unset = matches any name | CLI:254, 380, 397, 483 |
| `BOARD_ACTOR` | unset | Fallback `--by` when `DEVBOARD_AGENT` is unset or empty. **Set-but-empty → `--by ""` → every write fails** | CLI:483 |
| `DEVBOARD_LANG` | `en` for the page; unset for templates | Page UI language (§5.6). When it starts with `pt` (case-insensitive), the default board template is `etapas` (Portuguese columns and card md) | server:44-46; store:61-64; T/test_standalone.py:17-24 |
| `DEVBOARD_TEMPLATE` | unset | Default template for `init` (wins over `DEVBOARD_LANG`). Values = stems in `skills/devboard/templates/boards/` (`stages`, `etapas`) | store:61-64 |
| `DEVBOARD_ROLLOUTS` | `<DEVBOARD_HOME>/rollouts` (empty counts as unset) | Dirs scanned for `*/STATUS.json`, separated by `os.pathsep` (`:` on POSIX, `;` on Windows); empty segments ignored; `~` expanded | rollout:35-38; T/test_standalone.py:27-32 |
| `DEVBOARD_NOTIFY` | `1` | Desktop notices off when the stripped, lowercased value is in `0, off, false, no` | notify:14, 46-48 |
| `DEVBOARD_NOTIFY_CMD` | unset | Shell command run **instead** of the OS notice | notify:32-36 |
| `DEVBOARD_NOTIFY_TITLE` / `_BODY` | (output) | Set **for the child process** only | notify:52 |
| `HOME` / `USERPROFILE` | | `Path.home()`: the default data root, global `setup-agent` targets, the `~` in `group_label` and `/api/config.home` | store:160, 882-884; agents:42-44 |
| `CLAUDE_PLUGIN_ROOT` | (set by Claude Code) | hooks.json runs `${CLAUDE_PLUGIN_ROOT}/scripts/devboard` | hooks/hooks.json:9, 21 |
| Installer: `DEVBOARD_REPO`, `DEVBOARD_APP`, `DEVBOARD_BIN`, `DEVBOARD_SRC` | see §9 | | install.sh:8-10, 15; install.ps1:8-10, 19 |

Test isolation contract (T/conftest.py:10-18): tests set `DEVBOARD_HOME`, `DEVBOARD_NOTIFY=0` and delete `DEVBOARD_LANG, DEVBOARD_TEMPLATE, DEVBOARD_ROLLOUTS, DEVBOARD_NOTIFY_CMD, DEVBOARD_AGENT, BOARD_ACTOR`. Golden tests for Rust should do the same and also freeze TZ and the clock.

---

## 4. `devboard hook` (Claude Code hooks)

### 4.1 Registration (hooks/hooks.json)
- `SessionStart`, matcher `startup|clear|compact|resume`, command `bash "${CLAUDE_PLUGIN_ROOT}/scripts/devboard" hook`, `timeout: 10`, `shell: "bash"` (lines 3-15).
- `UserPromptSubmit` (no matcher), same command, `timeout: 5` (lines 16-27).
- T/test_assign.py:239-241 requires both events. T/test_platform.py:35-44 runs the SessionStart command with `sh -c` and `CLAUDE_PLUGIN_ROOT=<repo>`. CI runs it under Git Bash with a Windows-style `cwd` from `pwd -W` (.github/workflows/tests.yml:43-48).

### 4.2 Input and algorithm (CLI:423-453)
stdin is the whole hook JSON (an empty stdin is treated as `{}`). Fields used:
- `hook_event_name`: default `"SessionStart"` when missing or empty. **Any value other than `UserPromptSubmit` takes the SessionStart path**, but its own name is echoed in `hookEventName`.
- `cwd`: default the process cwd.
- `session_id`: optional. Other fields (`source`, ...) are ignored.

Steps:
1. `bid = resolve(cwd)`. No board → print **nothing**, exit 0 (T/test_standalone.py:51; T/test_assign.py:234).
2. `b = store.Board(bid)` (plain board: linked cards are ignored).
3. Seen file: `<DEVBOARD_HOME>/.seen/<name>.json`, where `name` = session_id with every character outside `[A-Za-z0-9_-]` removed, truncated to 80 (`"ab/c:1"` → `abc1.json`, observed). Empty name → no seen file (CLI:391, 411-413).
4. `news` = ordered dict {key: line} (CLI:394-408), over `b.cards()` in card order:
   - `a:<card>:<assignee>` → `card <id> is assigned to <assignee>: <title>`, for non-done cards whose assignee matches this agent/cwd (`assignee_for`, store:119-133: kind agent; if the assignee has a name and `DEVBOARD_AGENT` is set they must be equal; if it has a repo, cwd must equal it or be inside it). Re-assignment yields a new key, so the agent hears about it again.
   - for each message of the card: `m:<card>:<n>` → `<card>#<n> <by> asks the agent: <text>` when `to == agent` and open; `r:<card>:<n>` → `<card>#<n> the user answered <by>'s request ("<text>"): <reply text>` when `to == user` and closed.
5. **UserPromptSubmit**:
   - No seen file name → print nothing (T/test_assign.py:236).
   - Otherwise `fresh` = news whose key is not in seen. Write seen := sorted(seen ∪ news keys). The set only grows, never pruned.
   - Nothing fresh → print nothing (T/test_assign.py:219, 226).
   - Else text = `New on board <bid> since your last turn:\n- <line>\n- <line>`.
6. **SessionStart** (and any other event):
   - If there is a seen file name, **overwrite** seen := sorted(news keys), so nothing already true is repeated on the next prompt.
   - text = `hint_line(...)` (§4.3). This always prints when a board resolves.
7. Output, one line: `json.dumps({"hookSpecificOutput": {"hookEventName": <event>, "additionalContext": "<devboard>\n" + text + "\n</devboard>"}})`. This is Python's **default `ensure_ascii=True`**: non-ASCII is escaped (`\u00b7`, `\u2014`, and accented card titles), with separators `", "` and `": "`. Seen file content: a JSON array of sorted keys (e.g. `["a:1:agent:codex", "a:2:agent:codex", "r:2:1"]`).
8. Any exception → silent exit 0 (CLI:452-453).

Observed outputs:
```
{"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": "<devboard>\nBoard p: 3 cards (2 in progress, 0 blocked) \u00b7 2 assigned to agents here \u2014 python3 /…/skills/devboard/scripts/devboard.py summary\n</devboard>"}}
{"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": "<devboard>\nNew on board p since your last turn:\n- card 1 is assigned to agent: Login\n- 3#1 human asks the agent: please rerun\n</devboard>"}}
```
Tests: T/test_standalone.py:35-51 (contains `Board p: 1 cards (1 in progress, 0 blocked) · 1 messages for the agent` and `devboard.py inbox`); T/test_assign.py:215-236 (strings `human asks the agent: check the import`, `card 2 is assigned to agent`, `the user answered codex's request`, `app.example.com`).

### 4.3 `hint_line` (shared by `hint` and SessionStart) (CLI:375-388)
```
Board <bid>: <N> cards (<doing+final> in progress, <blocked> blocked)[ · <M> messages for the agent (devboard.py inbox; answer them before moving on)][ · <K> assigned to agents here][ · <U> waiting for the user (devboard.py requests)][ · <C> claimed by agents (devboard who)] — python3 <absolute path of devboard.py> summary
```
- `M` = sum of `messages_open`. `K` = non-done cards matching `assignee_for(cwd, $DEVBOARD_AGENT)`. `U` = non-done cards with `assignee == "user"` exactly; open requests are not counted. `C` = cards with an active claim.
- The tail embeds `python3` and the **resolved path of the script**.
- Tests: T/test_cli.py:66 (`startswith "Board p: 1 cards (0 in progress, 1 blocked)"` and `endswith "summary"`); :116 (`1 messages for the agent`); :162 (`1 claimed by agents (devboard who)`).
- `hint --cwd DIR`: uses DIR for resolution and for assignee matching. It ignores `--board`.

---

## 5. HTTP API (`serve`) (server.py)

### 5.1 Server
- Binds **127.0.0.1 only** (default port 8765) as a threading server with daemon threads (server:267-270).
- `Server` header is `board/1 Python/x.y`. Python's handler speaks **HTTP/1.0**: one response per connection, then close.
- Methods other than GET/POST get the default 501 page.
- No access log (server:61-62).
- Client disconnects (`BrokenPipe`/`ConnectionReset`) are swallowed, with no traceback on stderr (server:169-176; T/test_server.py:181-193).
- JSON responses: `json.dumps(payload, ensure_ascii=False)` (compact, default separators `", "`/`": "`) with headers `Content-Type: application/json; charset=utf-8`, `Content-Length`, `Cache-Control: no-store`, `X-Content-Type-Options: nosniff` (server:64-72).
- Errors: `{"error": "<msg>"}` plus extra fields (server:74-75).

### 5.2 Request guards
- **Host**: must be exactly `127.0.0.1:<port>` or `localhost:<port>`. Anything else (wrong host, missing port, `evil.com:<port>`) → 403 `{"error":"bad Host header"}`. This applies to GET and POST, static files included (server:77-79, 86-87, 201-202; T/test_server.py:61-63).
- **POST** also requires the header `X-Board: 1` exactly, else 403 `missing X-Board header` (server:203-204; T/test_server.py:64, 151, 207).
- **Content-Length**: missing → 0. Non-integer or negative → 400 `bad Content-Length` (server:205-210; T/test_server.py:167).

### 5.3 GET routes (server:85-127)
Path segments are split on `/`, empty segments are dropped, and **each segment is percent-decoded after splitting**. So `src%3Aa1` = `src:a1` (T/test_links.py:144-153), `%231042` = `#1042` (T/test_server.py:97-102), and `%2F` stays inside one segment.

| Route | Response |
|---|---|
| `/`, `/index.html`, `/app.js`, `/app.css`, `/fonts/nunito-sans.woff2`, `/favicon.svg`, `/agent-icons.js` | static file from `skills/devboard/web/`. Content types: `text/html; charset=utf-8`, `text/javascript; charset=utf-8`, `text/css; charset=utf-8`, `font/woff2`, `image/svg+xml`. **Exact path match only**: `/../SKILL.md` and `/web/app.js` → 404 (server:18-26; T/test_server.py:54-58) |
| `/i18n/<lang>.json` | lang must match `^[A-Za-z]{2,3}(?:-[A-Za-z0-9]{2,4})?$` **and** be an existing file stem → `application/json; charset=utf-8`. Unknown → 404; `/i18n/..%2Fapp.js` → 404 (server:27, 92-94; T/test_server.py:228-230) |
| `/api/config` | `{"lang": <resolved>, "langs": ["en", ...sorted others], "home": "~/..." or absolute}` (§5.6) |
| `/api/boards` | overview rows (§7.1). A malformed board is an error row and the route still returns 200 (T/test_server.py:116) |
| `/api/rev?board=<id>` | `{"rev": "<opaque>"}`. A missing `board` → `open_board("")` → **400** (invalid id), not 404 |
| `/api/b/<id>` (also with a trailing `/`) | `{"board": <meta>, "kind": "board"\|"rollout"\|"user", "readonly": bool, "rev": str, "cards": [<card view>]}`. The `rev` equals `/api/rev` (T/test_server.py:51) |
| `/api/b/<id>/history?limit=N` | events (+`card`, `seq`), newest first. Default limit **200**; `max(0, int)` so a negative value → 0 = **all**; a non-int → 200 |
| `/api/b/<id>/pending` | card views |
| `/api/b/<id>/inbox` | open messages to the agent |
| `/api/b/<id>/requests` | open requests to the user (`[]` for rollouts) |
| `/api/b/<id>/claims` | `[{"agent","since","until","note","card","title"}]` |
| `/api/b/<id>/cards/<cid>?events=N` | card detail. Default events **0 = all** (the CLI default is 5) |
| `/api/b/<id>/cards/<cid>/files/<name>` | the attachment bytes (§5.5) |
| anything else | 404 `{"error":"not found"}` |

GET error mapping: `NotFound` → 404, other `BoardError` → 400 (e.g. an invalid board id like `BAD`), any other exception → **500** `{"error": "<PythonType>: <msg>"}` (server:121-126; T/test_server.py:105-116).

`rev` values are opaque; the page only compares them for equality (poll every 3 s, web/app.js:638, 662). They change on any write, including writes to the source board of a linked card (T/test_store_read.py:36-40; T/test_links.py:112-116).
- board: 12 hex of sha1 over `name:mtime_ns:size;` of board.json and the non-hidden files in cards/ (store:448-458)
- rollout: `"{mtime_ns:x}-{size:x}"` (rollout:158-160)
- user: sha1 over each source board's rev (userboard:83-87)
- linked: sha1 over its own rev plus the source revs, with `-` for a missing source (links:120-127)

### 5.4 POST routes (server:200-264)
Archive route (checked before the card routes): `POST /api/boards/<id>/archive`, body `{"archived": true|false}`.
- Reads at most 256000 bytes.
- Non-bool or non-object → 400 `archived must be true/false`. Bad JSON → 400 `body is not JSON`. Unknown board → 404.
- 200 → `{"id": "<id>", "archived": bool}`, signed `by: "human"` (server:186-198, 212-213; T/test_server.py:206-212).

Card routes require `parts[0:2] == ["api","b"]` and `parts[3] == "cards"`, else 404 `not found`. Order of checks:
1. `open_board(id)` → 404 / 400.
2. `board.readonly` → **405** `board '<id>' is read-only` (rollouts and `user`; T/test_server.py:89-94, 250).
3. **Upload** `.../cards/<cid>/files` (checked before any size limit or JSON parsing):
   - The `X-Filename` header is percent-decoded and must not be blank → else 400 `X-Filename header required`.
   - Length > 2 GiB (2·1024³) → 413 `file too large for upload; use devboard.py attach --link`.
   - The body is streamed exactly Content-Length bytes in 1 MiB chunks. A short body → 400 `upload ended early; nothing was attached`, and no file is left behind (T/test_store_ux.py:118-122).
   - The name is sanitized (§10 safe_name) and deduplicated case-insensitively (`x-2.ext`).
   - Response **201** with the file record `{"name","size","sha1","mode":"copy","path":null,"ts","by":"human"}` (T/test_server.py:146-150).
   - Content-Length 0 creates an empty attachment.
4. Body > **256000 bytes** → 413 `body too large`.
5. Body parse: empty → `{}`. Invalid → 400 `body is not JSON`. Non-object → 400 `body must be an object` (T/test_server.py:78).
6. `.../cards/<cid>/message` `{"text"}` → **201** message object (`by: "human"`, `to: "agent"`). Empty text → 400 `message is empty` (T/test_server.py:137-139).
7. `.../cards/<cid>/reply` `{"n": int, "text"}` → a bool or non-int `n` (including the string `"1"`) → 400 `n must be the message number` (T/test_server.py:238). Success → **200** message object (`open: false`, `reply: {...}`), with hand-back (§7.1).
8. `.../cards/<cid>/detach` `{"name"}` → 200 card view.
9. `.../cards` (no cid) `{"id","title","fields"?,"md"?}` → **201** card view. Duplicate → 400 (T/test_server.py:84-86).
10. From here on, `"etag"` **must be present as a key**, else 400 `etag required` (T/test_server.py:77). The check is presence only: **`"etag": null` skips the stale check**. It also means an unknown sub-route with no etag answers 400, not 404.
11. `.../cards/<cid>` `{"etag","changes"?,"note"?}` → 200 card view (set).
12. `.../cards/<cid>/check` `{"etag","index": int (1-based),"done"?: bool=true}` → 200.
13. `.../cards/<cid>/move` `{"etag","status","rank"?}` → 200. Same-column + rank keeps the column automatic (T/test_server.py:242-243). `status: "auto"` → 400.
14. otherwise → 404 `not found`.

POST error mapping: `Conflict` → **409** `{"error":"card changed since you read it; reload and retry","card":<current card view>}` (T/test_server.py:67-72); `ReadOnly` → 405; `NotFound` → 404; `BoardError` → 400; anything else → 500 `"<Type>: <msg>"`. Every page write is signed `by: "human"` (T/test_server.py:70), so it **never triggers a desktop notice** (§8).

### 5.5 Attachment download (server:129-170)
- The file path comes from the attach record (a copy under the board, or the original path for `--link`). A missing file → 404 `attachment file is missing: <path>`. Rollouts → 404 `rollout boards have no attachments`.
- `Range`: only the single form `^bytes=(\d*)-(\d*)$`, and only when size > 0.
  - `a-b` → [a, min(b, size-1)]
  - `a-` → [a, size-1]
  - `-z` → last z bytes
  - `-` → start = size → **416** with `Content-Range: bytes */<size>`, no body
  - start > end → 416
  - any other syntax is ignored → 200 full file
  - 206 responses carry `Content-Range: bytes a-b/size` (T/test_server.py:152-156)
- Content-Type:
  - `text/plain; charset=utf-8` for `.md .markdown .txt .log .json .jsonl .csv .yaml .yml .xml .sql .ini .toml` (T/test_server.py:196-203)
  - otherwise Python `mimetypes.guess_type` (platform tables; tests expect `.mp4` → `video/mp4`)
  - fallback `application/octet-stream`
- Headers: `Accept-Ranges: bytes`, `X-Content-Type-Options: nosniff`, `Cache-Control: no-store`, and `Content-Security-Policy: sandbox` **unless** the type is `application/pdf` (T/test_server.py:170-178).

### 5.6 i18n and `/api/config` (server:35-48)
- Languages = `["en"]` + the sorted stems of `web/i18n/*.json` other than `en`. Shipped: `de en es fr it ja pt-BR zh-CN`.
- `lang` = an exact case-insensitive match of `DEVBOARD_LANG` (default `en`), else the first language with the same primary subtag (`es-MX` → `es`), else `en` (T/test_standalone.py:54-88).
- `home`: when the data dir **string-starts-with** the home dir string → `"~" + rest`; else the absolute data path.
- Every i18n file must have the same keys as en.json, the same `{placeholders}` and the same HTML tags, with no empty values (T/test_standalone.py:91-109).
- The page fetches `i18n/<lang>.json` with a **relative** URL (web/app.js:652).

---

## 6. `setup-agent` (agents.py)

| agent | scope | file | Ref |
|---|---|---|---|
| `codex` | global (`Path.home()`) | `.codex/AGENTS.md` | agents:9-15 |
| `gemini` | global | `.gemini/GEMINI.md` | |
| `cursor` | project (`--project` or cwd) | `.cursor/rules/devboard.mdc` | |
| `copilot` | project | `.github/copilot-instructions.md` | |
| `agents` | project | `AGENTS.md` | |

- Block = `snippet(cli_path)` (agents:19-39). Delimited by `<!-- devboard:start -->` … `<!-- devboard:end -->`, and the text **ends with a newline**.
- The content is the hard-coded "round" (5 numbered steps).
- The last line is `If \`devboard\` is not on the PATH, use \`python3 "<resolved path of devboard.py>"\` instead.` (CLI:457). It embeds `python3` plus the script path.
- Required substrings in tests: `<!-- devboard:start -->`, `devboard inbox`, `devboard hint`, `devboard summary` (T/test_agents.py:26, 40; CI tests.yml:38).
- Merge (non-cursor) (agents:47-53):
  - If **both** markers are present → `head_before_START + block.rstrip("\n") + text_after_END`, so exactly one block remains and the surrounding user text is kept (T/test_agents.py:27-30).
  - Otherwise → `existing.rstrip("\n") + "\n\n" + block` when existing is non-blank, else `block`. Only START present → a second block is appended.
- Cursor: the file is **overwritten** with `CURSOR_HEAD + block`. The header is `---\ndescription: devboard — the project board (inbox first, then summary; write only through the CLI)\nalwaysApply: true\n---\n\n` (agents:16, 59-60; T/test_agents.py:43-45).
- Parent dirs are created. The write is `Path.write_text(..., encoding="utf-8")`, which is **not atomic** and, on Windows, translates `\n` → `\r\n` (agents:63-64).
- Output: `devboard instructions written to <path>`. `--print` → prints the block (plus print's newline) and writes nothing (T/test_agents.py:48-50).

---

## 7. Special boards

### 7.1 The automatic `user` board ("For you") (userboard.py)
- The id `user` is reserved (`init user` → error, T/test_assign.py:164-166).
- `open_board("user")` → `UserBoard`: `readonly=True`, `kind="user"`, meta `{"id":"user","title":"For you","repos":[],"columns":{"todo":"To do","blocked":"Blocked / waiting","doing":"In progress","final":"Final touches"}}`. There is **no `done` column** (userboard:10-11, 39-41).
- Cards: from every **non-archived plain board** (rollouts and `user` excluded; a broken board is skipped), each card whose `column != "done"` and (`assignee == "user"` or `requests_open > 0`).
- Sorted by `(priority or 99, source_board, source_id)`, with string comparison for `source_id` (userboard:14-15, 47-49; T/test_assign.py:131-139).
- Linked cards are not double-counted, because source boards are opened as plain boards (T/test_links.py:104-109).
- View: the source card view plus `id="<board>:<card>"`, `source_board`, `source_title`, `source_id`, and **`etag: ""`** (userboard:43-45).
- Card ids without `:` → NotFound `card 'x' not found in 'user' (ids look like <board>:<card>)`.
- Reads that work: `card`, `detail`, `events`, `history` (ids `b:c`), `pending`, `requests` (card ids `b:c`), `messages`, `files`, `file_path`, `rev`. `claims` → `[]`; `inbox` → `[]` for the agent; `validate` → `[]`; `audit` → `{}`.
- All writes (including `ask`, `claim`, `release`) → ReadOnly `the 'user' board is built from the other boards; write on the original card` (exit 2; HTTP 405).
- Overview: the user row is **first** and **only when non-empty** (store:921-934; T/test_assign.py:151-155):
  `{"id":"user","kind":"user","archived":false,"title":"For you","cards":N,"done":0,"group":null,"group_name":null,"group_label":null,"counts":{4 cols},"avg":int|null,"messages_open":0,"requests_open":N,"updated":max}`.

Other overview rows (store:935-960) have the same keys. `done` = the count in the **last** column; `group` = the first repo; `group_name` = its basename; `group_label` = the first repo with `~` for home (T/test_home.py:53-59); `updated` = the max card `updated` by parsed time, else board `created`.
- **Error rows** have a reduced key set: `id, kind, archived, title(=id), cards:0, done:0, group, group_name, counts:{}, avg, messages_open, updated, error` (no `group_label`, no `requests_open`). The error text is the Python class name + message (store:942-945).

Request/hand-back rules visible through the CLI and API (store:723-763, 271-280):
- `ask` → the card becomes `assignee: user` (a `set` event is added only if it was not already `user`) and a notice fires.
- A reply that closes the **last** open request, while the card is still `user`, hands the card back to:
  1. `prev_assignee` if it is set and ≠ `user`
  2. else `agent:<asker>` if the asker is not `agent`/`human` and is a valid agent name
  3. else `agent`
- Tests: T/test_assign.py:80-112.

### 7.2 Rollout boards (rollout.py)
Sources, in this order (rollout:56-72):
1. For each dir of `DEVBOARD_ROLLOUTS` (or `<home>/rollouts`): `sorted(dir.glob("*/STATUS.json"))`.
2. Then the paths listed in `<home>/_rollouts.json` (a JSON array of strings; missing files skipped; unreadable JSON → ignored).

Naming and de-duplication:
- Duplicates are removed by resolved path.
- Id = `rollout-` + slug(parent folder name). Slug: lowercase; runs of `[^a-z0-9]` → `-`; strip `-`; cut to 30; strip `-`; `x` if empty.
- Collisions get `-2`, `-3`… in source order (T/test_rollout.py:26-27, 43-50).

`link-rollout PATH` (rollout:75-86):
- The file must parse as a JSON object containing `units` or `unidades`. Else `cannot read <p>: <python msg>`, or `<p> is not a ledger STATUS.json (no 'units'/'unidades')` (T/test_rollout.py:53-57).
- The resolved path string is appended to `_rollouts.json` (indent 2) if absent.
- Returns the id whose source equals the path. It is idempotent and may return the id of a scanned dir (T/test_rollout.py:85).

Mapping (rollout:100-133). Both PT and EN keys are accepted: `meta.phases|fases`, `meta.project|projeto`, `meta.goal|objetivo`, `units|unidades`, `phase|fase`, `blockers|bloqueios`, `result|resultado`, `needs_human|revisar_humano`.
- **Columns**: the phases, then unknown phases (unit order), as `{phase: phase.replace("_"," ").capitalize()}`. Python `capitalize()` **lowercases the rest**: `QA_review` → `Qa review`.
- **Title**: project, else the folder name.
- **Card**:
  - `id = title = unit key`
  - `column = phase or phases[0] or ""`
  - `progress = round(idx*100/(len-1))` when the phase is known and len > 1, else null
  - `progress_source = "phase"`
  - `status` defaults to `"pending"`
  - `started = status not in ("pendente","pending")`
  - `tags`: `falhou/failed` → `failed`, `revisar_humano/needs_human` → `needs human`, `held` → `held`, plus `needs human` when the needs-human flag is truthy
  - `blocked` = blockers joined by `; ` or null
  - `situation` = `k=v` pairs sorted by key, joined by `, ` (v rendered by Python `str()`), or null
  - `updated` = unit `ts`; `etag = ""`
- `card_ids` = the unit keys sorted (code-point order).
- History: one synthetic event per unit, `{"ts": ts or "", "by":"ledger", "kind":"state", "card", "seq":0, "note":"phase <phase> · <status>"}` (a missing phase prints **`phase None`**). Sorted by (ts, card) descending.
- `pending` = cards with `blocked` or any tag.
- `validate` → `[]`; `audit` → `{}`; `claims`, `inbox`, `messages`, `files` → `[]`.
- Writes → ReadOnly `rollout boards are read-only; write through the command-center's scripts/lib/ledger.py` (exit 2 / HTTP 405).
- **Known bugs to decide on**: `RolloutBoard` has **no `ask` and no `requests` methods**, so `devboard ask ... --board rollout-x` and `devboard requests --board rollout-x` crash with a traceback, exit **1** (observed). The HTTP `/requests` route guards with `hasattr` and returns `[]` (server:114). Recommended for Rust: ReadOnly (exit 2) for `ask` and an empty list for `requests`. Document this as an intentional divergence.
- A malformed ledger (a unit that is not an object) → HTTP 500 for `/api/b/<id>` and an overview error row (T/test_server.py:110-116; T/test_store_read.py:84-89).

### 7.3 Linked cards (links.py)
- board.json `"links": ["<board>:<card>", ...]`. The key is removed when the list becomes empty (T/test_links.py:42-43).
- Ref parsing: **all** `/` are replaced by `:`, then the string is split at the first `:`; both parts go through `check_id`. No separator → `link 'x' must look like <board>/<card>`.
- Link refusals (exit 2): self, `user`, `rollout-*` → `cannot link 'b:c': link a card of another regular board`; a missing source card → NotFound. Linking twice is a no-op (T/test_links.py:30-43).
- Card order: own cards (numeric then alpha), then links in list order (T/test_links.py:46-53).
- Linked view = the source card view plus `id = "<board>:<card>"`, `source_board`, `source_id`, `source_title`, **`rank: null`**. The `etag` is the **source** etag (usable for writes). Own cards have **no** `source_*` keys.
- A missing source → placeholder `{"id":ref,"title":ref,"status":"blocked","column":"blocked","progress":null,"blocked":"source card not found (devboard.py unlink-card removes the link)","source_board","source_id","source_title":<board id>,"missing":true,"etag":"","messages_open":0,"requests_open":0,"files_count":0}`. It appears in `cards()` but **not** in `card_ids()`, and `validate` reports `board.json: link <ref> points to a missing card` (T/test_links.py:88-94).
- Write-through: `set, note, check, claim, release, message, ask, reply, attach, attach_stream, detach, move` go to the source board. Events and history live there. Card views come back with the linked id, while messages and files come back unchanged (links:137-158; T/test_links.py:56-68). `move` **drops `rank`**, so the source keeps its order (T/test_links.py:71-76).
- `add` with a `b:c` id is impossible (`check_id`).
- An id with `:` that is not in `links` → NotFound `card 'x' is not linked on board 'y'` (T/test_links.py:79-85).
- `history`, `inbox` and `claims` include live linked cards (with `b:c` ids). `audit` skips linked ids.
- HTTP accepts `:` raw or `%3A` (T/test_links.py:144-153).

### 7.4 Archive
- `_archive.jsonl` in the data root: append-only `{"ts","by","board","archived"}`. The last record per board wins; bad lines are skipped (store:887-907; T/test_home.py:32-39).
- An archived board is excluded from cwd resolution, from `boards` without `--all`, and from the user board's sources. It still opens explicitly.
- The overview keeps archived rows with `archived: true` (the page filters them).

---

## 8. Notifications (notify.py)

- **Trigger** (store:593-602, 628-629, 739): only when the writer `by != "human"`, after the write.
  - `add` with `assignee == "user"`
  - `set` whose diff sets `assignee` to `user` (the text is the set's note)
  - `ask` (the text is the question), **even if the card was already assigned to user**
- The page never notifies (every page write is `human`).
- **Title** = board title, else id. **Body** = `#<card> <card title>`, plus `: <text>` when there is text. Tests: T/test_assign.py:171-181 (`["#2 Deploy: please test on staging", "#1 Login: domain?", "#9 New"]`, title `Project`).
- `DEVBOARD_NOTIFY` in `0/off/false/no` (case-insensitive, stripped) → return False (T/test_assign.py:200-203).
- Child env (notify:52): `DEVBOARD_NOTIFY_TITLE = ("devboard · " + title)[:120]`, `DEVBOARD_NOTIFY_BODY = body[:300]`. The slices count **code points**. T/test_assign.py:197 expects `devboard · Board|#1 Login`.
- Command selection (notify:32-43):
  1. `DEVBOARD_NOTIFY_CMD` → run with `shell=True` (`/bin/sh -c` on POSIX, `cmd.exe /c` on Windows)
  2. Windows with `powershell` on PATH → `powershell -NoProfile -NonInteractive -Command <WIN_TOAST>`. The script uses ToastText02 and the AppID of the PowerShell executable, and reads the text from `$env:` (notify:17-27)
  3. macOS with `osascript` → `osascript -e 'display notification (system attribute "DEVBOARD_NOTIFY_BODY") with title (system attribute "DEVBOARD_NOTIFY_TITLE")'`
  4. Anything with `notify-send` on PATH (Linux, and WSL counts as Linux) → `sh -c 'notify-send "$DEVBOARD_NOTIFY_TITLE" "$DEVBOARD_NOTIFY_BODY"'`
  5. Else nothing.
- Card text is never put inside the script; it travels only in env vars (anti-injection).
- Fire and forget: `Popen` with stdin/stdout/stderr on DEVNULL, `CREATE_NO_WINDOW` on Windows, never awaited. `OSError` → False. A notice never fails a write (notify:46-59).

---

## 9. Launcher and installers

### 9.1 `scripts/devboard` (POSIX sh, 6 lines)
- Picks `python3`, else `python`, else `py`. With none → stderr `devboard needs Python 3.10+`, exit 1.
- Resolves its own symlink with `readlink -f`, falling back to Python `os.path.realpath`.
- Runs `exec <py> <dir>/../skills/devboard/scripts/devboard.py "$@"`.
- It is the entry point for the hooks (`bash .../scripts/devboard hook`) and the target of the `~/.local/bin/devboard` symlink.
- Constraint: the repo must **not** ship a `bin/` folder (T/test_platform.py:48, "claude.ai-hosted plugins may not ship bin/"), and it ships no `.cmd` files (antivirus).

### 9.2 `install.sh`
- Variables: `REPO=${DEVBOARD_REPO:-https://github.com/mindtec-victorf/devboard}`, `APP=${DEVBOARD_APP:-$HOME/.local/share/devboard}`, `BIN=${DEVBOARD_BIN:-$HOME/.local/bin}`.
- Requires `python3` ≥ 3.10.
- `DEVBOARD_SRC` set → `rm -rf $APP` and symlink it to the checkout. Else `git pull --ff-only` if `$APP/.git` exists, else `git clone --depth 1`.
- `chmod +x`, then `ln -sf $APP/scripts/devboard $BIN/devboard`.
- For each existing `~/.codex` and `~/.copilot`: `ln -sfn $APP/skills/devboard <agent>/skills/devboard`.
- Runs `devboard setup-agent codex` if `~/.codex` exists and `setup-agent gemini` if `~/.gemini` exists.
- Prints a PATH hint if `$BIN` is not on PATH.
- T/test_agents.py:57-68: the installed `devboard --help` exits 0 with `devboard.py` in stdout, the skill is linked, and `AGENTS.md` contains `devboard inbox`.

### 9.3 `install.ps1`
- Variables: `$Repo`, `$App = %LOCALAPPDATA%\devboard\app`, `$Bin = %LOCALAPPDATA%\devboard\bin` (env overrides as above).
- Python 3.10+ via `py -3` or `python`.
- Source: a `DEVBOARD_SRC` junction, git pull/clone, or without git a zip of the `main` branch.
- **Writes** `devboard.cmd` (OEM encoding): `py -3 "<App>\skills\devboard\scripts\devboard.py" %*` if `py` exists, else `python ...`.
- Adds `$Bin` to the **user** PATH (persisted) and to the current session.
- Junctions the skill into `~/.codex/skills` and `~/.copilot/skills`.
- Runs `setup-agent codex` / `gemini`.
- T/test_platform.py:47-51 asserts the ps1 text contains `py -3`, `devboard.py`, `LOCALAPPDATA`, `setup-agent`, `Junction`.
- CI (tests.yml:20-48): runs install.ps1 under pwsh and PowerShell 5.1, then `devboard.cmd --help`, `init demo --title Demo --repo .`, `add 1 --board demo --title ...`, `summary`, and the hook under Git Bash with a Windows `cwd` from `pwd -W`.

### 9.4 Plugin packaging
`.claude-plugin/plugin.json` and `marketplace.json` are at version `0.7.0`. In Claude Code the plugin puts **nothing on the PATH**. SKILL.md tells agents to run `python3 "${CLAUDE_PLUGIN_ROOT}/skills/devboard/scripts/devboard.py"` (SKILL.md:13-15), so **that path must keep working** (for example as a shim) for agents already following SKILL.md.

### 9.5 Bundled resources the binary needs
- `skills/devboard/templates/boards/{stages,etapas}.json` (columns + `card_md`)
- `templates/cards/{stage,etapa}.md` (the `{title}` placeholder is replaced). Each board snapshot copies its card template to `card.md.tmpl` at init (store:349).
- `skills/devboard/web/*`, including `i18n/*.json`, which is discovered dynamically by file presence.

---

## 10. Subtle behaviors a reimplementation can miss (test-backed unless marked "code")

1. Card line padding `{id:>4} {column:<7} {pct:>4} {prio:<3}` → `  20 doing    70% P3  Multi-tenant | next: close the scope` (T/test_cli.py:25).
2. Summary header prefix `proj — Project · 1 cards · avg 70%`; an empty board prints exactly one line (T/test_cli.py:24, 75).
3. `hint` prints nothing at all (not even `\n`) without a board, and exits 0 (T/test_cli.py:55-57). Its line ends with `summary` (T/test_cli.py:66).
4. `move` out of `blocked` clears both `blocked` and `waiting` in the same event; moving **into** `blocked` keeps them (T/test_cli.py:108-109; T/test_store_ux.py:32-46, 152-158).
5. `set --status auto` unpins; `move` has no `auto` (T/test_cli.py:111; T/test_store_ux.py:45-46).
6. A new block/wait via `set` unpins a dragged card (T/test_store_ux.py:152-156).
7. Claims: no name → exit 2 with `--as` in stderr; another agent → exit 3 naming the owner; writes on a claimed card → exit 0 plus the stderr warning (T/test_cli.py:137-151, 154-168).
8. An expired claim no longer counts anywhere (T/test_claims.py:45-49). Renewal extends `until` (T/test_claims.py:30-33). `--force` records `forced_from` (T/test_claims.py:27).
9. Times in conflict messages are short (`until HH:MM (note)`) (T/test_claims.py:70-76).
10. The hook output strings include `devboard.py inbox` and the exact count phrase `· 1 messages for the agent` (T/test_standalone.py:50). Hook JSON uses `ensure_ascii=True` escaping (code CLI:450).
11. Hook "only new" state: SessionStart resets the seen set; the first prompt after it is silent; no `session_id` means silent prompts (T/test_assign.py:215-236).
12. The `--para` alias of `--for` (T/test_assign.py:65).
13. Ask/hand-back: the card stays `user` while another request is open (T/test_assign.py:101-105); a generic asker `agent` → hand back to `agent` (T/test_assign.py:96-98).
14. The user board excludes done cards and agent cards and sorts by priority first (T/test_assign.py:139); it skips archived boards (T/test_assign.py:158-161); its overview row is first and only when non-empty (T/test_assign.py:151-155).
15. `rank` rejects bool, string, NaN and |x| > 1e15 (T/test_assign.py:257-260). Move with rank inside the current column does not pin (T/test_assign.py:246-250; T/test_server.py:242-243).
16. Notification bodies and title exactly as in T/test_assign.py:180-181 and 197. The person's own writes are silent (T/test_assign.py:174-176).
17. Linked cards: `rank: null` on the view, the source etag, no `source_*` on own cards, no files written on the delivery board (T/test_links.py:46-68). Move ignores rank (:71-76). Placeholders for missing sources (:88-94).
18. HTTP: Host check with the exact port (T/test_server.py:61-63); `X-Board` required even for upload (:151); `etag` key required (:77); array body 400 (:78); rollout POST 405 (:93); 500 JSON on malformed data without killing other routes (:110-116); `%23` decoding (:101); i18n traversal 404 (:230); `n` as a string rejected (:238).
19. Uploads: the `X-Filename` percent-decoding `final%20video.mp4` → `final video.mp4` (T/test_server.py:149-150); case-insensitive dedupe `photo-2.png` (T/test_store_ux.py:180-183); copy dedupe `prd v1-2.md` (:88-94); a short body leaves nothing (:118-122).
20. `safe_name`:
    - basename after `/` or `\`
    - strips Unicode category `Cf` (e.g. U+202E)
    - strips control characters and `/\:*?"<>|`
    - strip, then strip leading dots, then strip trailing dots and spaces
    - Windows device names get a `_` prefix (`CON.txt` → `_CON.txt`, `nul` → `_nul`)
    - ≤ 200 UTF-8 bytes, keeping an extension of ≤ 16 characters
    - empty → `file`
    - Tests: T/test_store_ux.py:110-115, 167-177; T/test_standalone.py:80-81 (code store:301-315).
21. Range / CSP / content types: `bytes=2-5` → 206 `bytes 2-5/10`, `video/mp4`, sandbox (T/test_server.py:152-156); PDF not sandboxed, HTML sandboxed (:170-178); `.md` served as `text/plain; charset=utf-8` (:196-203).
22. Checklist parsing must match app.js:
    - Split on `\n` **only** (`\x85` is not a line break)
    - Strip a leading BOM and each line's trailing `\r`
    - Skip fenced blocks (lines starting with optional whitespace + three backticks)
    - Accept `-`/`*` bullets with `[ ]`, `[x]` or `[X]` (T/test_derive.py:5-9, 55-63)
    - Toggle preserves CRLF and BOM (:38-47, 61-63)
    - Regex: derive:10
23. Progress rounding uses Python half-to-even: 2/3 → 67 (T/test_derive.py:13). Code-only cases: 1/8 → **12**, 5/8 → **62**, and the summary `avg` 72.5 → **72** (observed).
24. Derived column rule order: pinned status > blocked/waiting > 100 → done > ≥90 → final > started or > 0 → doing > todo (T/test_derive.py:23-35; T/test_store_ux.py:17-20).
25. Card id sort: numeric ids by value, then the others alphabetically: `1, 2, 10, beta` (T/test_store_read.py:70-73).
26. History order: newest first, with ties broken by card id and then sequence, all descending (T/test_store_read.py:13-18). A torn JSONL line is skipped on read and reported by `validate` (:28-33).
27. Template error text lists the available templates sorted: `unknown template 'nope'; available: etapas, stages` (T/test_store.py:24). `DEVBOARD_LANG=pt-BR` → `A fazer` columns; `DEVBOARD_TEMPLATE` wins (T/test_standalone.py:17-24).
28. Validation messages are matched by regex in tests (T/test_store.py:90-99, 102-110; T/test_apply.py:61-72), so keep the wording.
29. Apply: `op N:` prefix, all-or-nothing validation, `src` length 14, reproducible boards (T/test_apply.py:28-58).
30. Rollout: an unknown phase is appended as the last column; progress = phase index ratio; `#1042` with no ts sorts last; the English keys work; slug collision `-2`; `link-rollout` is idempotent (T/test_rollout.py:26-85).
31. Overview: `group_label` uses `~` with the OS separator (`os.path.join("~","projetos","x")`) (T/test_home.py:53-59); the archive log records `by` (default `agent`) (T/test_home.py:39).
32. Concurrency: 12 concurrent writers never reuse a message number. A per-board exclusive lock is required (flock on POSIX; on Windows msvcrt with a 30 s timeout → `board is busy (another writer holds the lock for 30 s)`) (T/test_platform.py:15-32; store:354-380).
33. setup-agent: idempotent replace between the markers with surrounding text kept; the cursor frontmatter starts with `---\ndescription:`; `--print` writes nothing; an unknown agent is exit 2 (T/test_agents.py:18-54).
34. The hook command must work through `sh -c` with only `CLAUDE_PLUGIN_ROOT` set (T/test_platform.py:35-44), and under Git Bash on Windows with a `C:/...` cwd (tests.yml:43-48).
35. Code-only traps (no test):
    - Global flags are only valid after the subcommand.
    - Long-option prefix abbreviation must keep working (agents may type `--prio`).
    - `--json` is ignored by writes.
    - `link-card` is not atomic.
    - A plain `boards` call with no boards prints the init hint.
    - `{"etag": null}` bypasses the HTTP conflict check.
    - An unknown POST sub-route without etag → 400, not 404.
    - The `/history` limit ≤ 0 → all events.
    - `/api/rev` without a board → 400.
    - The `ReadOnly` message from `apply` on the `user` board says "rollout".
    - `ev_line` prints Python `True`/`2.0`.
    - The rollout history note prints `phase None`.
    - The rollout `situation` uses Python `str()` of the values.
    - `capitalize()` lowercases the rest of a phase label.
    - `ask`/`requests` on a rollout crash with exit 1.
    - `BOARD_ACTOR=""` breaks every write.
    - The `hint`/`setup-agent` texts embed `python3 <path to devboard.py>`: a Rust build must decide what path to print, and should keep `devboard.py` wording elsewhere.
