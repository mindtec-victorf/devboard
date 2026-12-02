# Phase 2 (1.1, new page) — rulings

Decisions taken by the owner before the phase 2 plan, where the design, the mockup and PR #4 left a gap.

| # | Question | Ruling |
|---|---|---|
| 1 | Board-level Messages, Pending and History tabs of 0.7 | Dropped from the board. Messages and history live only in the card drawer. |
| 2 | Filter box (`/`) absent from the mockup | A separate filter field above the columns, apart from the top search (which opens the ⌘K palette). |
| 3 | Query vocabulary (`for:me`, `p:high`) | Priority stays numeric. The query accepts `me` as `user` and `high`/`medium`/`low` as `p:1`/`p:2`/`p:>=3`. Old forms keep working; when a format changes, old data is migrated to the final one. |
| 4 | Changes with no event (archive, background, For you order) | Every change becomes an event in `events`, so SSE needs no side channel. |
| 5 | Page writes in 1.1 | `POST /api/ops` moves forward from 1.2 to 1.1; the new page writes only through it. |
| 6 | Dropping a card claimed by an agent on For you Done | The page asks first ("<agent> holds this card. Deliver anyway?"); yes forces the move and logs it. |
| 7 | Card height | Variable, as in the mockup; only very long titles are clamped, full text on hover. |
| 8 | Background owner | Per board, stored with the board; uploads live in the board folder. |
| 9 | Home grouping | Group by the board's first repo folder; boards with none go to "Other"; rollouts get their own group; archived boards hide behind "Show archived"; For you first. |
| 10 | Card status pill | Most urgent wins: claimed → Working; open request or for user → Waiting for you; waiting → Waiting; blocked → Blocked; final → the %; started → Started; Done; else To do. Each label is a new i18n key. |
| 11 | Font (mockup loads Inter from Google Fonts) | Inter embedded in the binary (OFL); the page makes no network call for fonts. |
| 12 | Screens and controls the mockup does not draw (For you, drag, drawer tab contents, filter field, "+ Add a card", column "···", "Not now") | Built in the mockup's style and shown to the owner through AnyFeedback for review before they count as done. |

## Build rulings

Decisions taken while building phase 2, beyond the plan.

| Area | Ruling | Cost if wrong |
|---|---|---|
| `/api/ops` | The batch is validated as a whole (etags and claims checked first) and then run op by op, as `apply` does; it is not one SQLite transaction. | A write by another process between validation and run is not re-checked. |
| `/api/ops` | A 409 answers with the card view; the claim is in `card.claimed_by`. Forced delivery logs a `release` signed by the person with `forced_from`, then the move. | — |
| For you | Done is drawn by the page as a drop target; the server's `user` board keeps its four columns, so CLI output does not change. | — |
| Card text | No `md` op in 1.1: the drawer shows the `.md` read-only; editing stays with file tools and the CLI. | Owner may want inline editing. |
| Replies with files | Files upload through the 0.7 route; the answer lists their names. | — |
| Live updates | SSE polls `events.seq` and `.md` stamps every 500 ms; no `notify` crate. tokio gains its `time` feature. `--watch` stops on Ctrl-C with the platform's exit code. | Many open pages each poll the database. |
| Query | Accents fold for Latin-1 letters only; `has:messages` counts open messages and requests; unknown values are usage errors. | Rare letters (ł, ő) do not fold. |
| Font | Inter subset (Latin, punctuation, arrows; 100 KB) built from the owner's copy of InterVariable, OFL. | CJK text uses system fonts. |
| i18n | New strings in `en.json` and `pt-BR.json`; the other six languages fall back to English per key. | Six languages show English for new text. |
| Filter | The page filter asks the server (`/api/search` with `board:<id>`), one parser for page, CLI and API. | A request per pause in typing. |
| Backgrounds | Owner's choice: photos download from Pexels with `curl` on first use into `<home>/_backgrounds/`; without network or curl the board shows its gradient. `DEVBOARD_BACKGROUNDS_URL` replaces the source (tests use local files). Uploads: png/jpg/jpeg/webp/gif/avif up to 10 MB, versioned by hash. | Machines without curl never show photos; a 0.7 export does not copy an uploaded image. |
| Motion | Owner's review: views switch at once and their columns, rows or tiles rise in with CSS; View Transitions (whole-screen crossfade, tile-to-board) are gone. Drawer, palette and background crossfade stay. | Overrides the approved mockup's motion. |
| Page details from review | Card hover/selection ring drawn inside the card; redraws keep scroll and wait while a card is held; home groups named by folder (full path when names repeat); agent icons in brand colour in the table; a fuller delivery dialog. | — |
| Tests | Golden cases run in a WSL clone (they are Unix-only; the Windows checkout's CRLF breaks them on `/mnt/d`). Browser tests ignore Chromium's console lines for 4xx answers the page handles; contrast is checked with a WCAG ratio script, not axe. | Other axe rules are not checked. |
| README | `demo.gif` (0.7 page) removed; the hero image is `board.png`. | No animation in the README. |
