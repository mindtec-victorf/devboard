# Changelog

## Unreleased
- **Your reply in a thread reaches the agent.** When you answer in the thread of a message that is closed, or of
  your own message, the message opens again in the agents' inbox (and the hook) with your last answer; the
  agent's reply closes it. Answering an agent's request still closes it and hands the card back.
- **The desktop app speaks the system language.** Without `DEVBOARD_LANG`, the app takes the language of the
  Windows session, so the board, the tray menu and the notice button follow it.
- **Threads on messages.** A message takes any number of replies: the first one closes it (and hands a request
  back, as before), later ones continue its thread. `reply` on an answered message adds to the thread instead
  of failing, and each message carries `replies` (all answers in order) next to `reply` (the first). On the
  page, Reply opens a box under the message, and a thread of more than two answers folds into one line
  ("3 replies · last 2 h ago") that opens on click.
- **The card panel is a conversation.** One bar holds the title (full text on hover) and the actions; under it,
  chips show the column, who the card is for, open requests and each filled field, and every chip edits with one
  click (`+ Priority`, `+ Due` and More add the rest). The Conversation tab starts with the description and its
  checklist, then messages and history in one timeline by day, with the open request highlighted and answered in
  place, a Quote button on each message, markdown (lists, bold, italic, code, links, quotes) and a pill that jumps
  to the end. The panel is wider (760 px).
- **The notice opens the card.** On Windows, with the desktop app installed, AnyBoard itself shows the notice when
  an agent hands you a card (its name and logo, an Open card button) and starts in the tray if it was closed;
  a click opens that card in the app. Without the app the notice works as before. `DEVBOARD_APP` points to
  another copy of the app.

## 1.4.0
- **Backup in git.** `devboard backup --to <folder>` writes the boards as text into a git folder and commits
  (and pushes, with a remote); the page and the desktop app repeat it within a minute of any change.
  `devboard backup` runs it now and `--off` stops it.
- **Big boards stay smooth.** On a board with more than 150 cards the page lets the browser skip laying out and
  painting the cards off screen (and their animations); smaller boards render as before.
- **First run.** While there is no board, the home shows how to connect an agent (the Claude Code plugin and
  this server's MCP address, with copy buttons) and a field that creates the first board and opens it
  (`POST /api/boards`).
- **Home groups by hand.** Right-click a board on the home page to put it in a group of your choice, or back to
  the automatic group (its repository folder). Scripts set it with `POST /api/boards/<id>/group` `{"group": "..."}`.
- **Send a card to an agent.** The robot button on a card opens a new terminal in the board's repository folder
  running the agent with the card as its request (`DEVBOARD_AGENT_CMD`, default `claude`;
  `POST /api/b/<board>/cards/<card>/agent`).

## 1.3.0
- **MCP server.** `devboard mcp` (stdio) and `POST /mcp` on `devboard serve` and the desktop app expose the board as
  twelve tools (`boards`, `summary`, `show`, `search`, `inbox`, `requests`, `update`, `ask`, `reply`, `claim`,
  `release`, `create_board`) plus the agent guide as a resource. Each tool runs the CLI command, so rules, history
  and claims match the command line; writes are signed with the MCP client's name when no agent is set.
  [docs/api.md](docs/api.md) shows how to connect it and documents the HTTP API.
- **Cards claim themselves in Claude Code.** The hook names each session (`DEVBOARD_AGENT=claude-<session>`,
  `DEVBOARD_SESSION`) through `CLAUDE_ENV_FILE`. A write on a card from that session claims it when nobody holds
  it, each prompt renews the session's claims, Done releases the card, and a new `SessionEnd` hook releases the
  rest. Claim events from a session carry `session`. Outside a session nothing changes.
- **Desktop app: waiting questions in the tray.** The tray icon is the logo's white squares and gets a red dot while
  agents wait for you; its tooltip says how many, and a click opens For you. The page's home button is the same mark.

## 1.2.0
- **devboard is now AnyBoard**, part of the Any* family: new logo, the page, the app and the README carry the new
  name, and the repository moved to `mindtec-victorf/anyboard` (the old address redirects). Nothing you type changes:
  the command is still `devboard`, with the same variables, data folder and plugin name.
- **Desktop app.** devboard in its own window for Windows, macOS and Linux (Tauri 2), with installers on the release
  page. It reads the same data folder as the CLI, lives in the tray (closing hides it, a click brings it back, a
  second launch focuses it), can start with the system, and opens links to other sites in your browser.
- `devboard::server::spawn` serves the board on a free port from a thread of its own, for apps that embed it.

## 1.1.0
- **A new page.** Glass columns over a landscape, compact cards with a status pill, a card drawer (General,
  Messages, Files, History), a sortable table, a home grouped by project folder and the For you board. Light and dark
  themes, motion that respects reduced motion, and Inter embedded so the page works offline.
- **Keyboard first.** `Ctrl K` palette (jump to any board or card, run actions), `/` filter, `j`/`k`/`h`/`l` and the
  arrows, `Enter`/`Esc`, `1`–`5` move a card, `a` assign, `m` message, `g h`, `g u`, `?`.
- **One query language** for the page filter, `devboard search "<query>"` and `GET /api/search`:
  `for:me is:blocked tag:x p:high col:doing claimed:<agent> board:<id> has:files` plus free text.
- **Live updates** over Server-Sent Events (`GET /api/events`), including card texts edited by hand; the page falls
  back to polling. `summary --watch` and `inbox --watch` keep printing as things change.
- **For you:** drag to reorder (your order only) or to another column; drop on Done to deliver the source card, with
  a question first when an agent holds it. Answers to requests take files picked, pasted or dropped.
- **Backgrounds** per board: eight Pexels landscapes downloaded on first use and cached in `<home>/_backgrounds/`
  (gradients without network), gradients, or your own image.
- **Cards in two parts:** the task on top (id, counters, priority/due/state dots, title, status, tags) and who has it
  below (avatars of every agent on the card and you, who holds it, time to the due date, the agent's question as a
  chat bubble, and a time bar of `spent` against the estimate). New card field `spent` (`set <card> --spent 12h37`).
- **Under the hood:** the page writes through `POST /api/ops`, one validated batch per action; archive, background
  and For you order are events in the history too. `apply` and every 0.7 output are unchanged.

## 1.0.0
- **One Rust binary on SQLite.** The same commands, flags, exit codes and output as 0.7, checked case by case
  against 0.7.0 (`tests/golden`). Reads are several times faster; the hook costs a few milliseconds.
- **Data:** boards, cards and history move into `devboard.db`. Card texts (`cards/<id>.md`) and attachments stay
  where they were. The first command imports a 0.x data folder without losing anything; old files are kept in
  `_legacy-0.x/`. Files a 0.x install writes later are imported on the next command; a history that diverges goes to
  `_legacy-0.x/conflicts/` and `validate` lists it.
- **New commands:** `migrate [--dry-run]`, `export --format files [--to DIR] [--yes]` (back to the 0.7 layout),
  `rebuild` (recompute messages, claims and attachments from the history) and `version`.
- **Shared data folders** (network shares, synced folders, Windows + WSL on `/mnt/c`) are detected and use a
  rollback journal with a folder lock; `DEVBOARD_SHARED=1|0` forces the mode.
- **Install:** the plugin launcher `scripts/devboard` downloads the binary for this machine from the GitHub release
  and checks its SHA-256 before running it (`DEVBOARD_BINARY` skips the download). `install.sh` and `install.ps1`
  no longer need Python. `skills/devboard/scripts/devboard.py` stays as a small entry point, so instructions that
  call `python3 .../devboard.py` keep working.
- **Differences from 0.7:**
  - `ask` on a rollout board exits 2 with the read-only message, and `requests` on a rollout board prints
    `nothing waiting for the user`; 0.7 crashed (exit 1).
  - `BOARD_ACTOR=""` falls back to `agent`; 0.7 refused every write.
  - `--help` and usage errors come from a different parser: same exit codes, different wording.
  - `apply` on a file that is not JSON keeps `<file>: invalid JSON (` but gives a different reason after it.
  - `hint` and `setup-agent` print `bash <launcher>` (or `devboard` when installed on the PATH) instead of
    `python3 <path>/devboard.py`.

## 0.7.0
- Linked cards: a board can show cards of other boards next to its own, for example a delivery board.
  `devboard link-card --board <id> <board>/<card> ...` adds the links, and `unlink-card` removes them.
  board.json keeps only the references (`"links"`); nothing is copied.
- A linked card (`<board>:<card>`) shows its source card's status. Status, notes, checklist, messages,
  requests and files written through the delivery board, from the page or the CLI, go to the source card,
  and its history stays there. A manual reorder is not passed on, so the source board keeps its order.
- A source card that is gone shows in Blocked until it is unlinked, and `validate` reports it. `link-card`
  refuses missing cards, cards of the same board, and the `user` and rollout boards. `show` prints the source.

## 0.6.1
- No `bin/` folder: claude.ai-hosted marketplaces refuse plugins that ship one. The launcher moved to
  `scripts/devboard` (`install.sh` links it as before); the hooks run it with `bash`; in Claude Code the
  skill calls `devboard.py` by its full path.
- No `.cmd` in the repo (antivirus flags them): `install.ps1` writes the Windows shim itself.

## 0.6.0
- Who a card is for: `--for user|agent|agent:<name>|agent@<repo>|agent:<name>@<repo>` on `add` and `set`
  (`--para` is an alias, `--unassign` clears it), shown on the card and changeable from the page.
- Agents ask the person: `devboard ask <card> "text"` assigns the card to the user until they answer on the page;
  the answer hands the card back to the agent that asked. `devboard requests` (`--all` for every board) lists them;
  `apply` takes an `ask` op.
- The automatic **For you** board (`user`, read-only, built on each read): every open card from every active board
  that is for the user or waits for their answer. It comes first on the home screen while it has cards. The board
  id `user` is now reserved.
- Desktop notice when an agent hands something to the person (Windows toast, macOS Notification Center,
  `notify-send`), or any command in `DEVBOARD_NOTIFY_CMD`; `DEVBOARD_NOTIFY=0` turns it off.
- The Claude Code hook also runs on every prompt and tells the agent only what is new: messages from people,
  cards assigned to it, and the person's answers to its requests.
- Manual order: drag a card up or down inside its column (`rank`; `move --rank` in the CLI). A reorder inside the
  card's own column does not pin it there.
- Columns scroll on their own, so a long column no longer stretches the page.

## 0.5.0
- Agent icons on claims and in the history, picked from the first word of the agent's name (Claude, Gemini,
  GitHub Copilot, Cursor; Codex and unknown names get a neutral icon). Built by `docs/make-agent-icons.py`
  from Simple Icons (CC0) at a pinned version.

## 0.4.1
- French, German, Italian, Japanese and Simplified Chinese; default column names follow the page language.
- A test checks that every translation keeps the placeholders and the markup of the English text.
- Font stack falls back to the system's Japanese and Chinese fonts.

## 0.4.0
- Logo and favicon (original pixel mascot holding a kanban card), light and dark.
- Page polish: tab title with the board and waiting messages, keyboard shortcuts (`/`, `Esc`, `Ctrl/Cmd+Enter`),
  drop hint in empty columns, a flash on the moved card, relative times, focus rings, reduced-motion support.
- Languages are discovered from `web/i18n/*.json`; Spanish added.

## 0.3.0
- Agents claim cards: `claim` (renew by claiming again, expires after `--ttl`, `--force` logged), `release --note`
  for handoffs, `who`; shown on the page, in `summary` and in the session-start line. Writes on a card held by
  another agent warn instead of failing.
- Windows: `msvcrt` lock, `devboard.cmd`, `install.ps1` (`irm … | iex`); the hook finds `python3`, `python` or `py`.
  CI on Linux, macOS and Windows.
- The skill ships a full working protocol (identity, inbox first, claim, record, hand off); `setup-agent` blocks carry it.

## 0.2.0
- Works with other agents: `install.sh` (CLI on the PATH, skill linked for Codex and Copilot, blocks for
  Codex and Gemini) and `devboard setup-agent <codex|gemini|cursor|copilot|agents>`.
- `devboard hint` defaults to the current folder.

## 0.1.0
- First public release: board, home screen, async messages, attachments, rollout ledgers, SessionStart hook,
  translatable UI.
