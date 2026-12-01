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
