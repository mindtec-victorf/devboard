# Connecting other tools: MCP and HTTP API

AnyBoard speaks to other programs in two ways. Both run on your machine and read the same data
(`~/.devboard`), so a card written by one shows up everywhere at once.

| You have | Use |
|---|---|
| An AI agent or chat app that takes MCP servers (Claude Code, Claude Desktop, Cursor, Codex, your own) | **MCP**, below |
| A script, a service or a dashboard | **HTTP API**, further down |
| A shell | the `devboard` CLI (`devboard help`) |

## MCP

Twelve tools, named after the CLI commands they run, so rules, history and claims behave exactly as
on the command line:

| Tool | What it does |
|---|---|
| `boards` | List the boards (`all: true` includes archived ones) |
| `summary` | One line per card of a board |
| `show` | A card in full: fields, text, messages, latest events |
| `search` | Find cards across boards (`for:user is:blocked tag:x p:1 col:doing claimed:<agent> board:<id>`, free text) |
| `inbox` | Messages people left for the agents on a board |
| `requests` | Questions agents left for the person (one board, or all) |
| `update` | Write a batch of ops; all apply or none do |
| `ask` · `reply` | Ask the person on a card · answer message *n* |
| `claim` · `release` | Say you are on a card for 2 h · let it go with a note |
| `create_board` | Create a board |

The agent guide is the resource `anyboard://guide`. Writes are signed with the `by` argument, else
`DEVBOARD_AGENT`, else the MCP client's name (`CERNE Bot` writes as `cerne-bot`).

### Over stdio (one process per client)

Claude Code:

```bash
claude mcp add anyboard -- devboard mcp
```

Any client with a JSON config (Claude Desktop, Cursor and others):

```json
{"mcpServers": {"anyboard": {"command": "devboard", "args": ["mcp"]}}}
```

With the plugin and no `devboard` on the PATH, point `command` at the launcher:
`bash <plugin folder>/scripts/devboard mcp`.

### Over HTTP (the page or the desktop app is already running)

`devboard serve` and the desktop app answer MCP at `http://127.0.0.1:8765/mcp`
(Streamable HTTP, one JSON answer per request, no session):

```bash
claude mcp add --transport http anyboard http://127.0.0.1:8765/mcp
```

```bash
curl -s http://127.0.0.1:8765/mcp -H 'Content-Type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"summary","arguments":{"board":"anyboard"}}}'
```

The server listens on 127.0.0.1 only and refuses requests from web pages of other sites
(`Origin` not local) and bodies that are not `application/json`.

## HTTP API

Served by `devboard serve` (port 8765 by default) and by the desktop app. Answers are JSON.

### Read

| Request | Answer |
|---|---|
| `GET /api/boards` | Every board with counts, claims and what waits for the person |
| `GET /api/b/<board>` | `{board, kind, readonly, rev, cards: [...]}` |
| `GET /api/b/<board>/cards/<card>?events=N` | One card in full (0 = every event) |
| `GET /api/b/<board>/history?limit=N` | The board's timeline, newest first |
| `GET /api/b/<board>/pending` | Blocked and waiting cards |
| `GET /api/b/<board>/inbox` · `/requests` · `/claims` | Messages for agents · for the person · active claims |
| `GET /api/search?q=<query>` | `[{board, card}]`, same query words as `search` |
| `GET /api/rev?board=<board>` | `{rev}`, a number that changes whenever the board changes (cheap polling) |
| `GET /api/events?since=<seq>` | Server-Sent Events: one event per change, from `since` on |

### Write

`POST /api/ops` with the header `X-Board: 1` (it keeps web pages of other sites out) runs a batch:

```bash
curl -s http://127.0.0.1:8765/api/ops -H 'X-Board: 1' -H 'Content-Type: application/json' -d '{
  "board": "anyboard", "by": "cerne",
  "ops": [
    {"op": "add", "card": "30", "title": "Weekly report", "fields": {"priority": 2}},
    {"op": "note", "card": "30", "text": "draft sent"},
    {"op": "move", "card": "30", "status": "doing"}
  ]}'
```

All ops apply or none do. The answer is `{applied, seq, cards: {<id>: <card>}}`; errors are 400
(`op <n>: ...`), 409 (the card changed, or an agent holds it: send `"force": true` on a `move` to
`done`) and 405 (read-only board). The ops are those of the `update` tool, plus an optional `etag` on
each to refuse writing over a newer card.

`POST /api/boards/<board>/group` (same `X-Board: 1` header) with `{"group": "Clients"}` puts the board in that group on the home
page; `{"group": ""}` returns it to the automatic group (its repository folder).

`POST /api/b/<board>/cards/<card>/agent` (same header, no body) opens a new terminal in the board's
repository folder running the agent (`DEVBOARD_AGENT_CMD`, default `claude`) with the card as its request.
It answers 202 `{dir, prompt}`, 409 when the board has no repository folder on this machine and 404 for an
unknown card.
