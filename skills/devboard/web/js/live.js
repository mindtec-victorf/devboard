import { get } from "./api.js";

/**
 * Calls `fn` for every change the server reports: `{kind: "ev", board, card, seq}`, `{kind: "md_changed", board, card}` or `{kind: "reset"}`. Uses Server-Sent Events from `/api/events`; after the stream fails twice it polls `/api/rev` of `currentBoard()` every 3 s instead and reports a change of that board as `{kind: "poll", board}`.
 * @param {(change: object) => void} fn
 * @param {() => string|undefined} currentBoard board id the poll watches
 * @returns {void}
 */
export function subscribe(fn, currentBoard) {
  let fails = 0;
  const es = new EventSource("/api/events");
  es.addEventListener("ev", (e) => fn({ kind: "ev", ...JSON.parse(e.data) }));
  es.addEventListener("md_changed", (e) => fn({ kind: "md_changed", ...JSON.parse(e.data) }));
  es.addEventListener("reset", () => fn({ kind: "reset" }));
  es.addEventListener("open", () => { fails = 0; });
  es.addEventListener("error", () => {
    fails += 1;
    if (fails >= 2) {
      es.close();
      poll(fn, currentBoard);
    }
  });
}

/**
 * Polls `/api/rev` of the current board every 3 s and reports `{kind: "poll", board}` when its token changes.
 * @param {(change: object) => void} fn
 * @param {() => string|undefined} currentBoard
 * @returns {void}
 */
function poll(fn, currentBoard) {
  const seen = {};
  setInterval(async () => {
    const b = currentBoard();
    if (!b) return;
    const r = await get(`/api/rev?board=${encodeURIComponent(b)}`).catch(() => null);
    if (!r) return;
    if (seen[b] && seen[b] !== r.rev) fn({ kind: "poll", board: b });
    seen[b] = r.rev;
  }, 3000);
}
