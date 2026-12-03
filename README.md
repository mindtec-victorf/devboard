<p align="center">
  <img src="docs/media/logo.svg" width="112" alt="AnyBoard logo">
</p>

<h1 align="center">AnyBoard</h1>

<p align="center"><strong>A local Kanban board that your AI agents keep up to date.</strong></p>
<p align="center">They track the work. You see it at a glance, drag cards and leave them messages.</p>

<p align="center">
  <a href="https://github.com/mindtec-victorf/anyboard/actions/workflows/tests.yml"><img src="https://github.com/mindtec-victorf/anyboard/actions/workflows/tests.yml/badge.svg" alt="tests"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows-lightgrey" alt="Linux, Windows">
  <img src="https://img.shields.io/badge/single%20binary-Rust-orange" alt="Single binary, written in Rust">
</p>

![AnyBoard: a board with glass columns over a landscape, cards with status pills and the agent working on one](docs/screenshots/board.png)

---

> **AnyBoard** (the `devboard` command) gives every project a board of cards with checklists, history, attachments and
> messages. Agents update it from the command line; you use it in the browser.

## Why

Long projects with AI agents lose track of themselves. Each new session starts by re-reading a
growing progress file or by you explaining, again, where things stand.

devboard replaces that with a board:

- **Agents resume in seconds.** One command prints one line per card instead of a page of notes.
- **You talk to them without being in the chat.** Leave a message on a card; the agent answers it at
  the start of its next session.
- **Several agents can share a project.** Each one claims the card it works on, so the others pick
  something else.

## Features

- 🤖 **Works with Claude Code, Codex, Gemini CLI, Cursor, GitHub Copilot** and any agent that reads `AGENTS.md`
- 🗂️ **Kanban in the browser.** Drag cards between columns and up or down inside one, tick checklists, switch to a sortable table, pick a background for each board
- ⌨️ **Keyboard first.** `Ctrl K` jumps to any board or card and runs actions; `j`/`k`/`h`/`l` move, `1`–`5` move a card, `?` lists the keys
- 🔎 **One query language** for the filter, `devboard search` and the API: `for:me is:blocked tag:x p:high col:doing claimed:<agent> board:<id> has:files` plus any words
- ⚡ **Live.** The page updates as agents write, without reloading
- 💬 **Messages both ways.** You leave messages for your agents; they ask you for decisions, credentials or tests with `devboard ask`
- 👤 **Who a card is for.** `--for user` or `--for agent[:<name>][@<repo>]`; everything that is for you lands on an automatic **For you** board, across all projects
- 🔔 **Notices.** A desktop notification when an agent hands you something; agents hear about new messages and answers on their next prompt
- 🙋 **Claims.** An agent marks the card it is working on, with its tool's icon (Claude, Gemini, Copilot, Cursor…); claims expire on their own
- 📎 **Attachments.** PRDs, screenshots, PDFs and videos, with previews
- 🧾 **Full history.** Every change records who made it and when; `devboard audit` checks nothing was edited by hand
- 🏠 **All your projects on one screen,** grouped by repository, with archiving
- 🔒 **Local and private.** One SQLite file plus plain card texts in `~/.devboard`, a page on `127.0.0.1`, no account, no cloud
- 🌍 **In your language:** English, Spanish, French, German, Italian, Japanese, Simplified Chinese
- 🪶 **One binary.** Written in Rust, no runtime to install; data in one SQLite file

## Getting started

### 1. Install

**Claude Code** (recommended, includes the session-start reminder):

```
/plugin marketplace add mindtec-victorf/anyboard
/plugin install devboard@devboard
```

**Codex, Gemini CLI, Cursor, Copilot and others:**

```bash
# macOS and Linux
curl -fsSL https://raw.githubusercontent.com/mindtec-victorf/anyboard/main/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/mindtec-victorf/anyboard/main/install.ps1 | iex
```

The installer puts a `devboard` command on your `PATH` and sets up the agents it finds. Releases ship
binaries for Linux and Windows; on a Mac, build it from source with
`cargo install --git https://github.com/mindtec-victorf/anyboard devboard` and set `DEVBOARD_BINARY` to it.
[Details per agent](#supported-agents). Claude Code users can run it too, to get the `devboard`
command in their own terminal.

### 2. Create a board

Ask your agent: *"Create a devboard for this project, one card per stage."*

Or do it yourself, from the project folder:

```bash
devboard init checkout --title "Checkout v2" --repo .
devboard add 1 --title "Payments API" --next "write the refund endpoint"
devboard add 2 --title "Fraud checks" --priority 1
```

### 3. Open it

Ask your agent to *"open the devboard"*, or run:

```bash
devboard serve
```

Then go to <http://127.0.0.1:8765>.

### Or use the desktop app

The release page has installers for Windows (`.msi`, `-setup.exe`) and Linux (`.AppImage`, `.deb`).
The app shows the same boards in its own window, reading the same data folder the CLI writes, so your agents keep
working as before. It lives in the tray: closing the window keeps it there, a click on the icon brings it back, and
its menu turns *Start with the system* on or off. Notices from agents still come from the CLI, as desktop notifications.

The installers are not signed yet: Windows SmartScreen asks you to confirm the first run (*More info → Run anyway*).

## Working with AI agents

The skill teaches every agent the same routine:

1. **Pick a name** for the session: `export DEVBOARD_AGENT=claude-main`. The first word picks the icon on the page
   (`claude`, `gemini`, `copilot`, `cursor`, `codex`; anything else gets a generic one).
2. **Read your messages first:** `devboard inbox`, then `devboard reply <card> <n> "what I did"`.
3. **Look at the board:** `devboard summary` and `devboard who`.
4. **Claim a free card:** `devboard claim <card> --note "what I'm about to do"`.
5. **Record progress as it happens:** `devboard note`, `devboard check`, `devboard attach`, `devboard set --next`.
6. **Hand off when done:** `devboard release <card> --note "done / next / watch out"`.

In Claude Code, the plugin reminds the agent at the start of each session that a board exists and how
many messages are waiting. After that, each prompt brings only what is new since the agent last heard:
a message from you, a card assigned to it, your answer to its request.

### Handing work to the person

When only you can do something (decide, sign in to a panel, pay, test by hand), the agent asks on the card:

```console
$ devboard ask 4 "Which domain should the passkey use?"
4#1 asked the user; the card is assigned to user until they answer
```

The card is now **for you**: it shows on the **For you** board and your desktop shows a notice. You answer
on the card page; the card goes back to the agent that asked, and that agent reads your answer on its next
prompt. Without a question, `devboard set 4 --for user --note "needs the Render card"` hands the card over.

Who a card is for:

| `--for` | Meaning |
|---|---|
| `user` | the person driving the board |
| `agent` | any agent working in the board's folders |
| `agent:<name>` | one agent, by its `DEVBOARD_AGENT` name |
| `agent@<repo>` · `agent:<name>@<repo>` | an agent working in that folder |

`--para` is an alias of `--for`; `--unassign` clears it.

### Several agents at once

```console
$ devboard who
   3 claude-main until 18:30 — tuning the fraud threshold  (Fraud checks)
   6 codex-tests until 17:55 — load test at 2x Black Friday  (Load testing)

$ DEVBOARD_AGENT=claude-review devboard claim 3
conflict: card '3' is claimed by claude-main until 18:30 (tuning the fraud threshold); pick another card or use --force
```

A claim lasts 2 hours unless the agent renews it, so an agent that crashes never blocks a card.
Claims coordinate; they don't lock anything. You can still change any card from the page.

## Working in the browser

| Board | Card |
|---|---|
| ![Board](docs/screenshots/board.png) | ![Card](docs/screenshots/card.png) |

- **Drag** a card to change its column, or up and down to reorder it. Long columns scroll on their own.
- **Tick** checklist items; the progress bar follows.
- **Drop files** on a card to attach them, or paste a screenshot into an answer.
- **Leave a message** for the agent; you'll see its reply on the card.
- **See who** is working on a card, until when, and why, and **who it is for**; change it from the card.
- **Answer the agents' requests** right on the card. The **For you** board, first on the home screen,
  gathers every card that is for you or waits for your answer, from all your boards.

The home screen lists every board you have, grouped by repository:

![Home screen](docs/screenshots/home.png)

## Supported agents

| Agent | Setup |
|---|---|
| Claude Code | The plugin ([install](#1-install)). Nothing else to do. |
| OpenAI Codex | The installer adds the skill to `~/.codex/skills` and instructions to `~/.codex/AGENTS.md`. |
| Gemini CLI | The installer adds instructions to `~/.gemini/GEMINI.md`. |
| GitHub Copilot | The installer adds the skill to `~/.copilot/skills`. In each project: `devboard setup-agent copilot`. |
| Cursor | In each project: `devboard setup-agent cursor`. |
| Anything else | In each project: `devboard setup-agent agents` writes `AGENTS.md`. `--print` shows the text to paste elsewhere. |

Running `setup-agent` again updates the instructions in place.

### MCP and HTTP API

Any app that takes MCP servers gets the board as twelve tools (`summary`, `show`, `update`, `ask`, `claim`, ...):

```bash
claude mcp add anyboard -- devboard mcp                                    # stdio
claude mcp add --transport http anyboard http://127.0.0.1:8765/mcp         # while the page or the app runs
```

Scripts and services use the HTTP API: `GET /api/boards`, `GET /api/b/<board>`, `POST /api/ops` and a live
`GET /api/events` stream. Both are described in [docs/api.md](docs/api.md).

## Reference

<details>
<summary><strong>Commands</strong></summary>

| Command | What it does |
|---|---|
| `init <id> --title T --repo <folder>` | Create a board linked to a folder |
| `add <card> --title T` | Add a card (`--priority`, `--tag`, `--estimate`, `--due`, `--next`, `--for`) |
| `set <card> ...` | Change a card (`--progress`, `--block`, `--wait`, `--next`, `--spent`, `--status`, `--for`/`--unassign`, `--note`) |
| `note <card> "text"` | Record a milestone |
| `check <card> <n>` | Tick checklist item *n* (`--undo` to untick) |
| `move <card> <column>` | Move a card: `todo`, `blocked`, `doing`, `final`, `done` (`--rank` sets its place; lower goes first) |
| `claim <card>` · `release <card>` · `who` | Claim a card, release it, list claims |
| `inbox` · `reply <card> <n> "text"` | Read messages · answer one (`inbox --watch` keeps printing as messages arrive) |
| `ask <card> "text"` · `requests` | Ask the person for something · list what waits for them (`--all`: every board) |
| `attach <card> <file>` · `files <card>` · `detach <card> <name>` | Attachments (`--link` keeps the file where it is) |
| `summary` · `show <card>` · `history` · `pending` | Read the board (`--json` for scripts; `summary --watch` reprints on every change) |
| `search "<query>"` | Find cards across boards: `for:me is:blocked tag:x p:high col:doing claimed:<agent> board:<id> has:files` and free text |
| `boards` · `archive <id>` · `unarchive <id>` | Manage boards |
| `apply <file.json>` | Run many changes at once; nothing is written if one is invalid |
| `validate` · `audit` | Check the files · check the history matches them |
| `serve` | Start the page (`--port`, default 8765) |
| `hint` · `setup-agent <agent>` | One-line status for this folder · instructions for an agent |

Every command has `--help`. Exit codes: `0` ok, `1` problems found, `2` usage error, `3` conflict.

</details>

<details>
<summary><strong>Configuration</strong></summary>

| Variable | Default | What it sets |
|---|---|---|
| `DEVBOARD_HOME` | `~/.devboard` | Where boards are stored |
| `DEVBOARD_AGENT` | — | The agent's name, used for claims and to sign changes |
| `DEVBOARD_AGENT_CMD` | `claude` | The agent the card's robot button opens in a new terminal, in the board's repository folder, with the card as its request (`codex`, `claude --model opus`…) |
| `DEVBOARD_LANG` | `en` | Language of the page: `en`, `es`, `fr`, `de`, `it`, `ja`, `zh-CN`. Each file in `skills/devboard/web/i18n/` is a language; to add one, copy `en.json` and translate it |
| `DEVBOARD_TEMPLATE` | `stages` | Template used by `init` |
| `DEVBOARD_ROLLOUTS` | `~/.devboard/rollouts` | Folders scanned for rollout ledgers |
| `DEVBOARD_NOTIFY` | `1` | `0` turns off the desktop notice when an agent hands you something |
| `DEVBOARD_APP` | `%LOCALAPPDATA%\AnyBoard\devboard-app.exe` | Windows: the desktop app that shows the notice and opens the card when it is clicked |
| `DEVBOARD_NOTIFY_CMD` | — | A shell command to run instead of the desktop notice (phone push, chat webhook…); it gets `DEVBOARD_NOTIFY_TITLE` and `DEVBOARD_NOTIFY_BODY` |

In Claude Code you can set them in `settings.json`, under `"env"`.

</details>

<details>
<summary><strong>Where the data lives</strong></summary>

Everything is plain files under `~/.devboard`, never inside your repositories:

```
~/.devboard/devboard.db                boards, cards and their append-only history (SQLite)
~/.devboard/<board>/cards/<id>.md      long text: goal, context, checklist, decisions
~/.devboard/<board>/files/<id>/        attachments
```

Back it up by copying the folder, or keep a readable copy with `devboard export --format files --to <folder>`.

</details>

<details>
<summary><strong>Security</strong></summary>

devboard is a local tool for one person's machine.

- The page only listens on `127.0.0.1` and rejects requests for any other host name.
- Changes from the page need a header that other websites cannot send.
- Attachments open in a sandbox, so an attached HTML file can't act on the board.
- Attachment names are cleaned of paths and unsafe characters.

There are no user accounts. Don't run `devboard serve` on a shared server.

</details>

<details>
<summary><strong>Linked cards (delivery board)</strong></summary>

A board can show cards of other boards next to its own, for example a delivery board that follows work
done in several projects:

```bash
devboard link-card billing/12 api:7 --board delivery   # board/card or board:card
devboard unlink-card billing/12 --board delivery       # the source card stays
```

- Linked cards show as `<board>:<card>`, after the board's own cards, in the order you linked them.
- Nothing is copied: every write on a linked card (set, check, note, message, move) goes to the source board, and its history stays there. Moving a linked card never changes the source board's order.
- You can link only existing cards of another regular board, not the same board, `user` or a rollout. Linking twice does nothing.
- If the source card is deleted, the link shows in Blocked and `validate` reports it until you unlink it.

</details>

<details>
<summary><strong>Rollout ledgers</strong></summary>

If you apply one change across many repositories or tickets, a `STATUS.json` ledger shows up as a
read-only board, one card per unit and one column per phase:

```json
{"meta": {"project": "Upgrade logging", "phases": ["read", "apply", "done"]},
 "units": {"billing-api": {"phase": "apply", "status": "in_progress", "blockers": [], "result": {"tests": "41/41"}}}}
```

Put it in `~/.devboard/rollouts/<name>/STATUS.json`, or run `devboard link-rollout <path>`.

</details>

## Storage, upgrades and going back

- **Where:** `~/.devboard/devboard.db` (SQLite) holds boards, cards and history. Card texts stay in
  `<board>/cards/<card>.md`, so editing them with any editor still works, and attachments stay in
  `<board>/files/`. Set `DEVBOARD_HOME` to use another folder.
- **Upgrading from 0.x:** the first command imports the old files and moves them to `_legacy-0.x/`. Nothing
  is deleted. `devboard migrate --dry-run` shows what would be imported.
- **Going back to 0.7:** `devboard export --format files` writes the 0.7 files back into the data folder and
  moves the database aside. `--to <folder>` writes a copy somewhere else instead, which also works as a backup.
- **Backup in git:** `devboard backup --to <folder>` writes every board as text into a git folder (created and
  initialised when needed) and commits; with a remote, it also pushes. While the page or the desktop app runs,
  it backs up again within a minute of any change. `devboard backup` runs it now, `--off` stops it.
- **Shared folders:** a data folder on a network share, a synced folder, or used from both Windows and WSL
  (`/mnt/c/...`) works: devboard detects it and switches to a slower, lock-protected mode. Force it with
  `DEVBOARD_SHARED=1` (or off with `0`).
- **Offline machines:** set `DEVBOARD_BINARY` to a downloaded devboard binary; the launcher then never
  goes online.

## Development

```bash
git clone https://github.com/mindtec-victorf/anyboard && cd devboard
cargo test                                # unit, golden (output identical to 0.7), migration, hook and server tests
bash tests/launcher.sh                    # the plugin launcher and the Python entry point
python3 tests/golden/record.py <case>     # record a golden case against devboard 0.7.0 (git tag v0.7.0)
cargo run --manifest-path app/Cargo.toml  # the desktop app (Tauri 2; on Linux it needs libwebkit2gtk-4.1-dev)
```

Tests run on Linux and Windows on every push.

## Credits

The idea and the design come from **Rogério Dornelas**, who built a development-only page that shows
a JSON file his AI agent keeps updated. devboard turns it into a plugin anyone can install.

The mascot is an original pixel character made for devboard. Agent icons come from
[Simple Icons](https://simpleicons.org) (CC0); the trademarks belong to their owners and only identify each tool. Font: Nunito Sans, © The Nunito Sans
Project Authors, SIL Open Font License 1.1.

## License

[MIT](LICENSE)
