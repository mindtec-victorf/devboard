# devboard 1.0 — Rust rewrite

Status: draft for approval · 2026-12-01

## Intent

devboard is a local Kanban board that AI agents update from a CLI and people drive from a web page.
It has users beyond its author, so this rewrite must keep their agents working unchanged and keep their
data.

devboard 1.0 rewrites it as one Rust binary on SQLite. The rewrite does three things:

- **Speed.** The hook runs on every prompt, so it must cost almost nothing. The page must stay instant
  with dozens of boards and thousands of cards.
- **Navigation.** People find any board or card from the keyboard, filter with one query language and
  see changes live.
- **Self-hosting.** The same binary runs locally, as today, or as a team server that several people and
  agents on several machines share.

## Goals

1. **Drop-in for agents.** The same commands, flags, aliases, exit codes, text and `--json` output,
   `apply` schema, `DEVBOARD_*` variables, hook output and `setup-agent` blocks. An agent following the
   current `SKILL.md` or `AGENTS.md` block does not notice the change.
   `docs/design/compat-contract.md` is the reference for this surface.
2. **Automatic, lossless migration.** The first run on a `DEVBOARD_HOME` written by 0.2–0.7 imports it.
   It deletes nothing and tells the user once. `devboard export --format files` writes the 0.7 layout
   back, so anyone can downgrade.
3. **Fast.** Targets on a 1,000-card board, warm cache, Linux x64:
   - `hook` under 15 ms;
   - `summary`, `show`, `inbox` and `who` under 10 ms;
   - `GET /api/boards` with 50 boards under 30 ms;
   - a page update visible within 300 ms of a CLI write.
4. **Local by default, team on request.** `devboard serve` behaves as today. `devboard serve --team`
   adds tokens and binds wherever the operator says. With `DEVBOARD_URL` set, the CLI talks to that
   server instead of the local database.
5. **Easy to navigate.** Keyboard-first page (§ Page), deep links to every board and card, live
   updates instead of the 3 s poll.
6. **Easy to install.** Prebuilt binaries for 5 targets, the Claude Code plugin, `install.sh` and
   `install.ps1` as today, plus a Docker image for team servers and `cargo install`. No runtime
   (Python, Node) needed.

## Non-goals

- Postgres or any second storage backend. The storage module keeps one interface so a backend could be
  added later.
- High availability, multi-tenant SaaS, or more than one server process writing the same database.
- Passwords, OAuth or SSO inside devboard. Team mode uses tokens. SSO goes in front, through a reverse
  proxy.
- Mobile apps. The page works on a phone and can be installed as a PWA; nothing more.
- MCP in 1.0. It is phase 4 (§ Phases). The CLI stays the agent interface.

## Anti-goals

These would make the rewrite a failure even if it works:

- An agent has to change its instructions, or a script that parses devboard output breaks.
- A migration loses or rewrites any event, message, claim, attachment or `.md`.
- Network access by default, or any telemetry.
- A runtime or build toolchain on the user's machine. The page ships inside the binary, with no Node
  build step in the repo either.
- The hook blocks or slows a prompt: after a failed download, with a locked database, or with a corrupt
  home.

## Constraints found in the current code

- **`.md` files stay files.** `SKILL.md` tells agents to edit `cards/<id>.md` with their own file
  tools. The checklist and the progress derive from that file (`derive.py`), and the etag covers its
  bytes. They stay at `<home>/<board>/cards/<id>.md`, at the same path.
- **Attachments stay files** at `<home>/<board>/files/<card>/`. `--link` attachments keep their
  absolute path.
- **The plugin cannot ship a binary.** Marketplaces hosted on claude.ai refuse a `bin/` folder
  (CHANGELOG 0.6.1), so the launcher fetches the binary (§ Distribution).
- **The hook has a 5 s timeout** on `UserPromptSubmit` and 10 s on `SessionStart`, and it runs through
  `bash`, including on Windows (Git Bash).
- **Several writers at once.** Several agents' CLIs and the page server write together. Today a
  per-board file lock serialises them; in 1.0, SQLite WAL with `BEGIN IMMEDIATE` and a
  `busy_timeout`.
- **Rollout boards stay read-only** and stay read from their `STATUS.json` files, as today.

## Approaches considered

| | Approach | Trade-off | Decision |
|---|---|---|---|
| A | Rust binary, SQLite is the source of truth, `.md` and attachments stay files | Fast queries, safe concurrent writes, one file to back up, same engine serves the team mode; the old Python version cannot share a home with it | **Chosen** |
| B | Rust binary on the current JSON/JSONL files | No migration, Python and Rust coexist; per-file locks make team mode fragile and search, filters and live updates need a scan of hundreds of files | Rejected: works against "fast" and "easy to navigate" |
| C | SQLite plus a file mirror kept in sync | Git-friendly history; two sources of truth that can drift | Rejected: `export` covers the need on demand |

**Storage engines considered.** `redb`/`sled` take a single-process lock, so every CLI call would need
the server. Postgres needs a server, which hurts the local install. libSQL/Turso replication is
attractive but young. DuckDB is built for analytics, not small concurrent writes. SQLite in WAL mode
handles many processes writing small changes and is the only fit.

## Design

### Storage

One database, `<DEVBOARD_HOME>/devboard.db`, with WAL, `busy_timeout = 5000`, `foreign_keys = on`, and
`user_version` for schema migrations.

| Table | Holds | Notes |
|---|---|---|
| `boards` | id, title, repos (JSON), columns (JSON), template, created, archived_at | `repos` also accepts git remote URLs (§ Team mode) |
| `cards` | board, id, every field in `FIELD_ORDER`, updated, `rank` | Each row equals what `cards/<id>.json` holds today; the stored canonical JSON keeps the etag stable |
| `events` | `seq` (global, autoincrement), board, card, ts, by, kind, payload (JSON of the remaining keys), `actor` (token name, team mode) | Append-only. The payload keeps every old key verbatim, so `export` reproduces the `.jsonl` line by line |
| `messages`, `claims`, `files` | projections of the events | Updated in the same transaction as their event; rebuildable from `events` (`devboard rebuild`) |
| `archive_log` | the `_archive.jsonl` entries | |
| `tokens` | name, kind (`human`/`agent`), sha256 hash, created, last_used | Team mode only |

**Writes.** Every write runs in one `BEGIN IMMEDIATE` transaction: validate, compare the etag, update
the card, append the event, update the projections. A write that touches the `.md` (`check`, `add`)
writes the file atomically (temp file and rename) before the commit, and keeps the old bytes to restore
them if the commit fails.

**Etag.** The same as today: `sha1(canonical card JSON + "\0" + md bytes)[:12]`. Agents and the page
that hold an etag keep working across the upgrade.

**Live changes.** `events.seq` is the cursor. The page and the hook ask for "everything after seq N".
Edits to `.md` files made outside devboard are detected by a file watcher in `serve` (the `notify`
crate) and by an mtime check on read, and reach the page as an `md_changed` notice.

### Migration from 0.x

Trigger: a command runs, `devboard.db` does not exist, and `<home>` contains board folders. Also
available as `devboard migrate [--dry-run]`.

1. Take the old per-board locks so a running 0.x process cannot write during the import.
2. For each board: insert `board.json`, then every `cards/<id>.json` as is. Then insert every `.jsonl`
   line as an event, in file order, interleaving cards by `ts` and then by line index for the global
   `seq`. Skip torn lines, as the Python reader does, and count them. Then insert the `_archive.jsonl`
   entries.
3. Rebuild the projections from the events and run `audit`. Any drift between the imported card rows
   and the replayed events is reported, not "fixed", so the import changes nothing.
4. Move the replaced files (`board.json`, `cards/*.json`, `cards/*.jsonl`, `_archive.jsonl`) into
   `<home>/_legacy-0.x/<timestamp>/`, keeping their relative paths. `.md`, `card.md.tmpl`, `files/`
   and `rollouts/` stay where they are.
5. Print one line to stderr, once: counts plus the legacy path.

The hook never migrates. If it finds an unmigrated home, it prints the usual line from the old files
through a read-only reader, and the next normal command migrates.

**Downgrade.** `devboard export --format files [--to DIR]` writes the 0.7 layout: the card JSON in
canonical form, `.jsonl` with the original key order, and `_archive.jsonl`. With no `--to`, it
restores into the home after the user confirms, so 0.7 can run again. A round-trip test (import, then
export, then byte-compare) runs on fixture homes built by the 0.7 test suite.

### CLI

Built with `clap` (derive). Its parsing reproduces argparse behaviour that agents rely on: `--para` as
an alias of `--for`, the mutually exclusive groups, the error messages for unknown fields, and exit
code 2 on usage errors. `compat-contract.md` lists every command, flag and output format. Golden tests
run each case against the 0.7 Python CLI and the Rust CLI on the same fixture home and diff stdout,
stderr and the exit code.

New, additive only:

- `migrate`, `export`, `rebuild`;
- `token add|list|revoke` (team mode);
- `version`;
- `--watch` on `summary` and `inbox` (streams changes);
- `search "<query>"` (the query language below).

### Compatibility decisions

`compat-contract.md` § 10 lists 35 behaviours that are easy to miss. The rewrite handles them by these
rules:

- **Old instructions keep working.**
  - `skills/devboard/scripts/devboard.py` stays as a stdlib-only Python shim of about 15 lines that
    execs the launcher with the same arguments.
  - Agents told to run `python3 .../devboard.py` by a 0.x `SKILL.md` or by an `AGENTS.md`/`GEMINI.md`
    block written by `setup-agent` therefore run 1.0 unchanged, and the `py -3` path of `install.ps1`
    keeps working.
- **Paths printed for the user to run** are the launcher's path: the `python3 <path>/devboard.py`
  command in `hint` and `setup-agent`. Every other string keeps its 0.7 wording, including the
  literal `devboard.py inbox` in the hook text.
- **Python quirks are reproduced, not fixed,** because output is parsed:
  - half-to-even rounding of progress and averages;
  - `True` and `2.0` in event lines;
  - unique-prefix long options (`--prio`);
  - ASCII-escaped hook JSON;
  - card id sort;
  - validation messages word for word.

  Global flags also become valid before the subcommand, since that is additive.
- **Three 0.7 crashes get fixed** and are documented as deviations:
  - `ask` on a rollout board exits 2 with the read-only message;
  - `requests` on a rollout board prints the empty result;
  - `BOARD_ACTOR=""` falls back to `agent`.

  `{"etag": null}` keeps skipping the conflict check, because the 0.7 page may send it.

### Board resolution

As today: from the cwd, match the board `repos` folders. New: a repo entry can also be a git remote URL,
normalised (`git@host:o/r.git` and `https://host/o/r` match). When the cwd is a git checkout, its
`origin` remote is matched too. Folder paths differ across machines, so team mode needs this.

### Query language

One grammar, used by the page's filter box, `devboard search` and, later, MCP:

```
for:user  for:agent:codex-tests  is:blocked  is:waiting  is:open  is:claimed
col:doing  tag:"Fase 0"  p:1  p:<=2  due:<2026-12-31  claimed:claude-main
board:checkout  has:files  has:messages  <free text matches title/next/situation/md>
```

### Page

A rewrite of `web/`: plain ES modules, no build step, embedded in the binary with `rust-embed` and
served from disk in debug builds. The existing `web/i18n/*.json` files and their keys are reused, and
new keys are added in English first, with fallback to English.

- **Routes:**
  - `#/` home;
  - `#/b/<board>` board;
  - `#/b/<board>/c/<card>` card;
  - `#/for-you`.

  Every view has a link people can share, which matters in team mode.
- **Keyboard:**
  - `⌘K`/`Ctrl K` opens a palette: jump to any board or card across all boards, and run actions
    (move, assign, archive);
  - `/` focuses the filter;
  - `j`/`k` or the arrows move between cards, `h`/`l` between columns, `Enter` opens a card, `Esc`
    closes it;
  - `1`–`5` move the focused card to a column, `a` assigns it, `m` writes a message;
  - `g h` goes home, `g u` to For you;
  - `?` shows the list.

  The focus is always visible, and every action also works with the mouse.
- **Live:** `GET /api/events?since=<seq>` as Server-Sent Events replaces the 3 s `rev` poll. The poll
  stays as a fallback when SSE is blocked.
- **Same features as 0.7:**
  - drag between columns and within one;
  - checklist ticks;
  - messages and requests;
  - attachments with previews, upload and drop;
  - history;
  - claims with agent icons;
  - archive;
  - rollouts;
  - linked cards;
  - the For you board;
  - every 0.7 language.
- **Look: a new visual design.** The 0.7 look is replaced. The owner wants it to feel like a modern
  Trello and named OpenLeo (github.com/ancs21/openleo) as the bar. We take ideas only; OpenLeo is AGPL,
  so no code or assets are copied.
  - **Board:** a full-bleed landscape photo under translucent "glass" columns, 365 px wide and fixed, so five columns fit a 1920 px viewport (2 × 12 px padding + 4 × 12 px gaps + 5 × 365 px = 1897 px); when they do not fit, the board
    scrolls sideways. Each board has its
    own background, picked from a gallery: about 8 landscapes from Pexels built into the binary
    (resized to 1920 px WebP, about 250 KB each), a gradient, or an image the user uploads. Credit
    line bottom-left.
    - **Pexels key:** setting `PEXELS_API_KEY` adds a search over all of Pexels to the gallery. That
      is the only network call the page makes, and it happens only with the key set.
    - **Licence:** the builder confirms that the Pexels licence allows shipping the photos in the
      repo and the binary. If it does not, the binary ships gradients only and downloads the photos
      on first use, after the user asks.
  - **Home:** each board is a tile with its own background photo. The **For you** tile comes first.
  - **Cards:** compact white cards: `#id`, title, small field chips (priority, due, estimate, tags), a
    status pill, and the agent's icon when an agent holds the card. The progress bar is thin and only
    shows when there is progress.
  - **Top bar:** a pill-shaped board switcher, a centred `⌘K` search box, and view toggles (board ·
    table).
  - **Card detail:** a side drawer over the board, not a separate page. Tabs: Overview (fields, next,
    situation, checklist, `.md`) · Messages · Files · History. It can expand to full width.
  - **Table view:** the same cards as rows with sortable columns.
  - **Polish:** light and dark themes, and smooth drag animation.
  - **Motion between screens:**
    - **Switching views** (home, board, table) uses the View Transitions API: a short crossfade with
      a slight scale. The columns, rows or tiles of the new view rise in one after another, about
      40 ms apart.
    - **Opening a board from home:** its tile grows into the board, as one shared element.
    - **The card drawer** slides in from the right. The palette and the background picker scale in
      from their anchor point.
    - **A new background** crossfades over 600 ms, and only once the image has loaded.
    - **Timing:** everything lasts 160–420 ms on one easing curve,
      `cubic-bezier(.2,.8,.2,1)`.
    - **Reduced motion:** `prefers-reduced-motion` turns all of it off.
    - **Older browsers:** without View Transitions, the views switch at once.

  The owner approved this look on 2026-12-01 on the mockup `docs/design/mockups/board.html`, which is the visual reference for phase 2.

### HTTP API

The 0.7 routes stay, so the 0.7 page works against the Rust server unchanged; phase 1 relies on this.
New routes:

| Route | Use |
|---|---|
| `GET /api/events?since=N` | SSE stream of events after `seq` N. Sends `reset` when N is older than the retained window |
| `GET /api/search?q=` | query language across boards |
| `POST /api/ops` | body is an `apply` batch (`{"board": ..., "ops": [...]}`); validated as a whole, all or nothing; the remote CLI uses it |
| `GET /api/whoami` | team mode identity |

Every write goes through `POST /api/ops`, the same validator as `apply`, so the local and the remote
paths share one code path.

### Team mode

`devboard serve --team [--bind 0.0.0.0:8765] [--public-url https://board.example]`

- **Auth:** bearer tokens. `devboard token add alice --human` and `devboard token add ci-agents --agent`
  print the token once and store only its sha256. The page asks for a token once and keeps it in an
  HttpOnly cookie. CSRF protection uses the existing `X-Board` header plus a SameSite=Strict cookie.
  Without `--team`, the server refuses any bind other than loopback, as today.
- **Remote CLI:** with `DEVBOARD_URL` and `DEVBOARD_TOKEN` set, every command reads through the GET
  routes and writes through `POST /api/ops`. Output is formatted locally by the same code, so it is
  byte-identical to local mode.
- **Identity:** `by` stays the agent's `DEVBOARD_AGENT` name or `human`. The event also records
  `actor` = the token name, so the history shows "claude-main (alice)".
- **People:** `--for user` keeps meaning "any person". New: `--for user:<name>` names one person, and
  For you shows the cards for "user" plus those for `user:<their token name>`.
- **Attachments:** `attach --link` is refused remotely with a clear message; the CLI suggests a
  copy-upload. Uploads go through the existing streaming upload route.
- **Notifications:** desktop notices stay a local-mode feature. In team mode, the page uses the browser
  Notification API for cards newly for the viewer.
- **TLS:** none in the binary. The README ships a Caddy example. The Docker image runs
  `serve --team --bind 0.0.0.0:8765` with `/data` as `DEVBOARD_HOME`. Backups: copy the database with
  `devboard backup <file>` (SQLite online backup), or run Litestream; the README documents both.

### Hook

The same stdin and stdout contract. It opens the database read-only, runs one query for news since the
session's last seen keys, updates `.seen/<session>.json`, and prints. It never migrates, never downloads and never
waits more than 200 ms on a lock; on any error it prints nothing and exits 0.

### Distribution

- **Release targets:** `x86_64`/`aarch64` Linux (musl, static), `x86_64`/`aarch64` macOS and `x86_64`
  Windows, built by GitHub Actions on a tag. Each release carries a `SHA256SUMS` file.
- **Launcher:** `scripts/devboard` stays the plugin entry point and the hook command. It runs
  `<cache>/devboard-<version>` when present. Otherwise it downloads the asset for the platform,
  verifies it against the hash written into the launcher at release time, and then runs it.
  - The cache is `${CLAUDE_PLUGIN_DATA:-$DEVBOARD_HOME/bin}`.
  - In hook mode, a missing binary starts the download in the background and prints nothing.
  - Offline, it prints a manual install hint.
- **Installers:** `install.sh` and `install.ps1` download the binary the same way and keep their agent
  setup.
- **Other channels:** `cargo install devboard` and a `ghcr.io` Docker image.
- **Python:** removed from the repo at 1.0. The `v0.7.x` tag stays for anyone who needs it.

### Repo layout

The repo stays `devboard`, MIT. Rust sources sit at the root (`Cargo.toml`, `src/`). `web/` moves to
`/web`. The plugin files (`skills/devboard/SKILL.md`, `hooks/`, `templates/`) stay where the plugin
expects them.

Crates:

- `axum` 0.8, `tokio`, `rusqlite` (`bundled`), `clap`, `serde`/`serde_json`;
- `rust-embed`, `notify`, `sha1`/`sha2`, `time`, `dirs`.

Calls to `rusqlite` from async handlers run through one writer thread plus `spawn_blocking` for reads.

## Decisions from the design review

A reviewer read this design as its builder would. These are the author's calls on the gaps the
reviewer raised.

1. **Card text in team mode.** New command: `devboard md <card>` prints the `.md`, and
   `devboard md <card> --write FILE [--etag E]` replaces it. It works in local and remote mode, and the
   matching op is `{"op": "md", "card", "text", "etag"}`. In local mode, editing the file directly stays
   valid. `SKILL.md` gains one line for team mode, which is new setup anyway (`DEVBOARD_URL`).
2. **A 0.x install keeps writing after migration.** Every 1.0 command checks for stray legacy files
   with a few `stat` calls. A stray file is a `board.json` or a `cards/*.json`/`*.jsonl` outside
   `_legacy-0.x/`.
   - **What gets imported:** new boards, new cards, and `.jsonl` lines newer than the last imported
     event of that card.
   - **After the import:** the files move to `_legacy-0.x/`, and the command warns once on stderr.
   - **The hook only reports** the stray files and never imports them.
   - **Lines 1.0 cannot place are not dropped:** a card whose id already exists but whose history
     diverges goes into `_legacy-0.x/conflicts/`, and `validate` reports it.
3. **Shared or network homes are supported.** Examples: one home used from native Windows and from WSL
   through `/mnt/c`, an SMB/NFS share, a synced folder. On Linux, a `statfs` check spots 9p/drvfs,
   cifs/smb, nfs and fuse; `DEVBOARD_SHARED=1|0` forces the mode either way. In shared mode:
   - **Journal.** SQLite uses `journal_mode=DELETE` instead of WAL, because WAL needs shared memory on a
     single host.
   - **Lock.** Every write first takes a devboard lock: `mkdir <home>/.lock`, which is atomic on every
     filesystem above. The folder holds `owner.json` (host, pid, time). A lock older than 30 s whose
     owner is gone is broken and logged. Readers take no lock.
   - **Cost.** Writes are slower, about 20–50 ms. Reads stay fast. The hook skips the lock and reads
     only.
   - **Covered by tests.** CI runs the concurrency test (12 writers) in shared mode, and a manual test
     plan covers Windows and WSL on one `/mnt/c` home.
4. **Shim and printed paths.** The `devboard.py` shim:
   1. runs the cached binary for its version if it is present;
   2. otherwise runs `bash <launcher>` when `bash` exists;
   3. otherwise prints the one-line install command for the platform and exits 2.

   `hint` and `setup-agent` print `devboard` when the installer put it on the PATH. Otherwise they
   print `bash "<plugin>/scripts/devboard"`. Agents run that string; they do not parse it.
5. **Help and usage text** do not have to match byte for byte. What must match:
   - exit code 2;
   - the stdout of every command;
   - the error substrings that the 0.7 tests match with a regex.

   `clap` with `infer_long_args(true)` is fine.
6. **Token kinds.** A `human` token may do everything. An `agent` token may not sign `by: human`, may
   not post as a person from the page, and may not use `token` admin. Agent names inside one token are
   trusted, as they are locally today: claims coordinate, they do not secure. `actor` records the token
   either way.
7. **Hook state and remote hooks.**
   - `hook_seen` is dropped as a table. The hook keeps using `$DEVBOARD_HOME/.seen/<session>.json`
     exactly as 0.7 does, so open sessions do not re-announce their news after the upgrade.
   - With `DEVBOARD_URL` set, the hook makes one `GET /api/hint` call with a 1 s timeout and prints
     nothing on failure. The 15 ms target applies to local mode only.
8. **One validator.** `apply` gains every write op: `claim`, `release`, `move`, `reply`, `message`,
   `attach` (upload by reference), `detach`, `md`, `archive`, `unarchive`, `init`, `link`, `unlink`.
   The `unknown op` message lists the longer set. That change is additive: the 0.7 tests only match its
   prefix.
9. **Release hashes and network.**
   - The release workflow builds the tag, publishes the assets, then commits a launcher that pins the
     version and its hashes to `main`. The plugin marketplace tracks `main`.
   - The launcher's download is the one accepted network access. It happens once per version and only
     from the repo's GitHub releases. `DEVBOARD_BINARY=/path` skips it, for offline machines and
     packagers.
10. **`user:<name>` locally and on downgrade.** In local mode, `user:<name>` counts as `user`
    everywhere: notices, hint counts, For you, `ask` hand-back. `export --format files` writes it as
    `user` and lists each rewritten card on stderr.

## Phases

Each phase ships on its own.

1. **Core (1.0.0).** Rust CLI parity, SQLite storage, migration, export, rebuild, the hook, the 0.7
   HTTP API serving the 0.7 page as is, the launcher and release pipeline, golden tests against 0.7.
   Users get speed and the new storage with nothing else changing.
2. **Page (1.1).** The keyboard-first page, routes, palette, query language, search, SSE.
3. **Team (1.2).** `--team`, tokens, remote CLI, `user:<name>`, remote-URL board resolution, Docker
   image, backup.
4. **MCP (1.3).** `devboard mcp` (stdio) and `/mcp` (HTTP) built on `rmcp`, pinned:
   - about 6 tools (`inbox`, `summary`, `show`, `update` = set + note + check + claim atomically,
     `ask`, `next`);
   - the workflow guide as an MCP resource.

## Left to the builder

- Exact table columns and indexes, schema migration mechanics, module boundaries.
- Page layout details within the existing brand.
- Choice between `notify` and polling the mtime when `.md` is edited outside devboard, if `notify` is
  unreliable on WSL or network drives.
- How much of the 0.7 pytest suite is ported versus replaced by golden tests, as long as every
  behaviour listed in `compat-contract.md` has a test.
