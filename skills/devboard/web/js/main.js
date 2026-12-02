import { moveCard } from "./actions.js";
import { get, ops, search } from "./api.js";
import { COLUMNS, columnCards, renderBoard } from "./board.js";
import { closeDrawer, drawerOpen, openDrawer } from "./drawer.js";
import { loadHome, renderHome } from "./home.js";
import { load, t } from "./i18n.js";
import { installKeys, showHelp } from "./keys.js";
import { subscribe } from "./live.js";
import { openPalette } from "./palette.js";
import { applyBackground, closePicker, loadBuiltins, togglePicker } from "./picker.js";
import { go, onRoute } from "./router.js";
import { renderTable } from "./table.js";
import { h, icon, modal, swap, toast } from "./ui.js";

const S = {
  route: { name: "home" },
  data: null,
  requests: new Map(),
  home: null,
  showArchived: false,
  filter: "",
  only: null,
  filterError: "",
  sort: null,
  sel: null,
  view: localStorage.getItem("devboard.view") === "table" ? "table" : "board",
  rows: [],
  rendered: "",
};
const $ = (s) => document.querySelector(s);
const board = () => S.route.board;

/**
 * Applies the saved theme (light or dark) or, with none saved, follows the system.
 * @returns {void}
 */
function applyTheme() {
  const saved = localStorage.getItem("devboard.theme");
  document.documentElement.dataset.theme = saved || (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
}

/**
 * Renders the top bar: logo, board switcher (to home), background (on a regular board), board/table toggle, the ⌘K search, For you with its count, and the theme toggle.
 * @returns {void}
 */
function renderTop() {
  const fy = S.rows.find((r) => r.kind === "user");
  const onBoard = S.route.name !== "home" && S.data;
  const title = S.route.name === "foryou" ? t("home.for_you") : S.data?.board?.title || board();
  $("#top").replaceChildren(...[
    h("button.logo", { "aria-label": t("top.home"), onclick: () => go("#/") }, "db"),
    onBoard ? h("button.pill", { "aria-label": t("top.switch"), onclick: () => go("#/") }, icon("board"), title, h("span.chev", {}, icon("chev"))) : h("span.pill", {}, icon("board"), t("home.title")),
    onBoard && S.data.kind === "board" ? h("button.pill", { onclick: () => togglePicker(board(), S.data.board.background, () => { closePicker(); refresh(); }) }, icon("img"), t("bg.title")) : null,
    onBoard ? h("div.icons", { role: "group", "aria-label": t("top.view") },
      h("button", { id: "tb-board", class: S.view === "board" ? "on" : "", "aria-pressed": String(S.view === "board"), "aria-label": t("tab.board"), onclick: () => setView("board") }, icon("board")),
      h("button", { id: "tb-table", class: S.view === "table" ? "on" : "", "aria-pressed": String(S.view === "table"), "aria-label": t("tab.table"), onclick: () => setView("table") }, icon("table"))) : null,
    h("button.search", { onclick: palette, "aria-label": t("pal.label") }, icon("search"), t("top.search"), h("kbd", {}, navigator.platform.startsWith("Mac") ? "⌘K" : "Ctrl K")),
    h("button.pill.foryou-pill", { onclick: () => go("#/for-you") }, icon("inbox"), t("home.for_you"), fy?.cards ? h("b", {}, fy.cards) : null),
    h("button.pill", { "aria-label": t("top.theme"), onclick: () => { localStorage.setItem("devboard.theme", document.documentElement.dataset.theme === "dark" ? "light" : "dark"); applyTheme(); } }, icon("sun")),
  ].filter(Boolean));
}

/**
 * Switches between board and table, remembering the choice.
 * @param {"board"|"table"} v
 * @returns {void}
 */
function setView(v) {
  if (S.view === v) return;
  S.view = v;
  localStorage.setItem("devboard.view", v);
  draw(true);
}

/**
 * Loads what the current route needs: the home rows, or the board with its open requests (and the open card).
 * @returns {Promise<void>}
 */
async function fetchRoute() {
  S.rows = await get("/api/boards").catch(() => []);
  if (S.route.name === "home") {
    S.home = await loadHome();
    S.data = null;
    return;
  }
  const b = encodeURIComponent(board());
  const [data, reqs] = await Promise.all([get(`/api/b/${b}`), get(`/api/b/${b}/requests`).catch(() => [])]);
  S.data = data;
  S.requests = new Map();
  for (const m of reqs) if (!S.requests.has(m.card)) S.requests.set(m.card, { by: m.by, text: m.text });
  if (S.filter) await runFilter();
}

/**
 * Renders the current view into `#view`, keeping the focused field and its caret and, when redrawing the same view, the scroll of the board, its columns, the table and the home; `enter` animates the columns, rows or tiles in, inside a View Transition.
 * @param {boolean} [enter]
 * @returns {Promise<void>}
 */
async function draw(enter) {
  renderTop();
  const focus = document.activeElement?.id;
  const caret = document.activeElement?.selectionStart;
  let node;
  if (S.route.name === "home") {
    document.title = `${t("home.title")} · devboard`;
    applyBackground(undefined, "home");
    node = renderHome(S.home, { showArchived: S.showArchived, toggleArchived: () => { S.showArchived = !S.showArchived; draw(); }, open: openTile });
  } else {
    document.title = `${S.route.name === "foryou" ? t("home.for_you") : S.data.board.title || board()} · devboard`;
    applyBackground(S.data.board.background, board());
    node = S.view === "table"
      ? h("div", { style: "height:100%" }, filterBar(), renderTable(S.data, { only: S.only, sort: S.sort, selected: S.sel, onSort: (s) => { S.sort = s; draw(); }, open: openCard }))
      : renderBoard(S.data, { requests: S.requests, selected: S.sel, only: S.only, filter: S.filter, filterError: S.filterError, act: boardActions() });
  }
  const scrolls = enter ? [] : [...$("#view").querySelectorAll("#board, #table, .home, .col[data-col] .cards")].map((el) => [el.id || el.className, el.closest(".col")?.dataset.col, el.scrollLeft, el.scrollTop]);
  const put = () => {
    $("#view").replaceChildren(node);
    for (const [key, col, left, top] of scrolls) {
      const el = col ? node.querySelector(`.col[data-col="${col}"] .cards`) : node.querySelector(key.startsWith("home") ? ".home" : `#${key}`);
      if (el) {
        el.scrollLeft = left;
        el.scrollTop = top;
      }
    }
    if (enter) (node.matches(".board,.tablewrap,.home") ? node : node.querySelector(".board,.tablewrap"))?.classList.add("enter");
    $("#view").dataset.ready = "1";
    $("#view").dataset.route = location.hash || "#/";
    $("#view").dataset.draws = String(Number($("#view").dataset.draws || 0) + 1);
  };
  if (enter) await swap(put);
  else put();
  if (focus) {
    const el = document.getElementById(focus);
    if (el && el !== document.activeElement) {
      el.focus();
      if (caret != null && el.setSelectionRange) el.setSelectionRange(caret, caret);
    }
  }
}

/**
 * Returns the filter field used above the table (the board view draws its own).
 * @returns {HTMLElement}
 */
function filterBar() {
  return h("div.filter", {}, icon("filter"), h("input", { id: "filter", type: "search", value: S.filter, placeholder: t("filter.placeholder"), "aria-label": t("filter.label"), oninput: (e) => onFilter(e.target.value) }),
    S.filterError ? h("span.err", { role: "alert" }, S.filterError) : null);
}

let filterTimer = 0;

/**
 * Updates the filter text and, after 150 ms without typing, filters the cards.
 * @param {string} text
 * @returns {void}
 */
function onFilter(text) {
  S.filter = text;
  clearTimeout(filterTimer);
  filterTimer = setTimeout(async () => {
    await runFilter();
    draw();
  }, 150);
}

/**
 * Asks the server which cards of the current board match the filter (the query language, restricted to this board; on For you, to the person's cards) and keeps their ids; an invalid query keeps the last result and shows the error.
 * @returns {Promise<void>}
 */
async function runFilter() {
  const q = S.filter.trim();
  if (!q) {
    S.only = null;
    S.filterError = "";
    return;
  }
  try {
    const user = S.data.kind === "user";
    const found = await search(user ? q : `${q} board:${board()}`);
    S.only = new Set(found.map((r) => (user ? `${r.board}:${r.card.id}` : r.card.id)));
    S.filterError = "";
  } catch (e) {
    S.filterError = e.body?.error || String(e.status);
  }
}

/**
 * Returns the write actions of the board view.
 * @returns {object}
 */
function boardActions() {
  return {
    open: openCard,
    filter: onFilter,
    move: async (id, col, rank) => {
      try {
        if (await moveCard(board(), id, col, rank)) toast(t("toast.moved", { col: t(`col.${col}`) }));
      } catch (e) {
        toast(e.status === 409 ? t("toast.move_conflict") : t("toast.move_fail", { err: e.body?.error || e.status }));
      }
      refresh();
    },
    order: (ids) => write("user", [{ op: "user_order", cards: ids }], t("toast.reordered")),
    add: (col, title) => {
      const n = Math.max(0, ...S.data.cards.map((c) => Number.parseInt(c.id, 10)).filter(Number.isFinite)) + 1;
      write(board(), [{ op: "add", card: String(n), title, fields: col === "todo" ? {} : { status: col } }], t("toast.added", { id: n }));
    },
    moveAll: (from, to) => {
      const list = columnCards(S.data, from, null).filter((c) => !c.source_board).map((c) => ({ op: "move", card: c.id, status: to }));
      if (list.length) write(board(), list, t("toast.moved_all", { n: list.length, col: t(`col.${to}`) }));
    },
  };
}

/**
 * Sends ops and refreshes; shows `ok` on success and the server's message on failure.
 * @param {string} b board id
 * @param {object[]} list
 * @param {string} ok
 * @returns {Promise<void>}
 */
async function write(b, list, ok) {
  try {
    await ops(b, list);
    toast(ok);
  } catch (e) {
    toast(t("toast.fail", { err: e.body?.error || e.status }));
  }
  refresh();
}

/**
 * Opens a card of the current board in the drawer by changing the route.
 * @param {string} id
 * @returns {void}
 */
function openCard(id) {
  S.sel = id;
  go({ ...S.route, card: id });
}

/**
 * Opens a home tile: its tile grows into the board (one shared element in a View Transition).
 * @param {object} row home row
 * @param {HTMLElement} tile
 * @returns {void}
 */
function openTile(row, tile) {
  tile.style.viewTransitionName = "hero";
  S.heroFrom = true;
  go(row.kind === "user" ? "#/for-you" : `#/b/${encodeURIComponent(row.id)}`);
}

/**
 * Renders a route: loads its data, draws the view (animated when the view kind changes) and opens or closes the drawer.
 * @param {{name: string, board?: string, card?: string}} r
 * @returns {Promise<void>}
 */
async function show(r) {
  const key = `${r.name}:${r.board || ""}`;
  const changed = key !== S.rendered;
  if (changed) {
    S.filter = "";
    S.only = null;
    S.filterError = "";
    S.sel = null;
  }
  S.route = r;
  try {
    await fetchRoute();
  } catch (e) {
    $("#view").replaceChildren(h("div.home", {}, h("div.hero", {}, h("h2", {}, t("load.fail")), h("p", {}, e.body?.error || String(e.status || e)))));
    $("#view").dataset.ready = "1";
    $("#view").dataset.route = location.hash || "#/";
    return;
  }
  S.rendered = key;
  if (changed && S.heroFrom) {
    S.heroFrom = false;
    await swap(() => {
      draw();
      document.querySelector(".tile[style*='hero']")?.style.removeProperty("view-transition-name");
      $("#board,#table")?.style.setProperty("view-transition-name", "hero");
    });
    setTimeout(() => $("#board,#table")?.style.removeProperty("view-transition-name"), 600);
  } else await draw(changed);
  if (r.card) {
    S.sel = r.card;
    await openDrawer(board(), r.card, { readonly: !!S.data.readonly && S.data.kind !== "user", onClose: () => go({ ...S.route, card: undefined }), onChanged: refresh }).catch(() => {
      toast(t("drawer.missing", { id: r.card }));
      go({ ...S.route, card: undefined });
    });
  } else if (drawerOpen()) closeDrawer();
}

let refreshTimer = 0;
let holding = false;
let pending = false;

/**
 * Tracks whether the person holds a card (from pressing it until the mouse is released or the drag ends); a refresh asked for meanwhile runs once they let go.
 * @returns {void}
 */
function trackHolding() {
  addEventListener("pointerdown", (e) => { holding = !!e.target.closest?.(".c"); }, true);
  const release = () => {
    holding = false;
    if (pending) {
      pending = false;
      refresh();
    }
  };
  addEventListener("pointerup", release, true);
  addEventListener("dragend", release, true);
}

/**
 * Reloads the current route's data and redraws in place (no animation), at most every 250 ms and never while the person holds a card (it runs once they let go); an open drawer reloads its card.
 * @returns {void}
 */
function refresh() {
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(async () => {
    if (holding) return (pending = true);
    try {
      await fetchRoute();
    } catch {
      return;
    }
    if (holding) return (pending = true);
    await draw();
    if (S.route.card && drawerOpen()) openDrawer(board(), S.route.card, { readonly: !!S.data?.readonly && S.data?.kind !== "user", onClose: () => go({ ...S.route, card: undefined }), onChanged: refresh }).catch(() => {});
  }, 250);
}

/**
 * Returns the focusable cards of the current view, as columns of ids (the table is one column).
 * @returns {string[][]}
 */
function grid() {
  if (S.view === "table" || S.route.name === "home") return [[...document.querySelectorAll("#table tr.r")].map((r) => r.dataset.id)];
  return [...document.querySelectorAll("#board .col")].map((c) => [...c.querySelectorAll(".c")].map((el) => el.dataset.id));
}

/**
 * Moves the selection by columns (`dx`) or cards (`dy`) and focuses the selected card.
 * @param {number} dx
 * @param {number} dy
 * @returns {void}
 */
function nav(dx, dy) {
  if (S.route.name === "home") return navTiles(dx || dy);
  const g = grid();
  let ci = g.findIndex((col) => col.includes(S.sel));
  let ri = ci >= 0 ? g[ci].indexOf(S.sel) : -1;
  if (ci < 0) {
    ci = g.findIndex((col) => col.length);
    ri = 0;
    if (ci < 0) return;
  } else if (dx) {
    let n = ci + dx;
    while (n >= 0 && n < g.length && !g[n].length) n += dx;
    if (n < 0 || n >= g.length) return;
    ci = n;
    ri = Math.min(ri, g[ci].length - 1);
  } else ri = Math.max(0, Math.min(g[ci].length - 1, ri + dy));
  S.sel = g[ci][ri];
  for (const el of document.querySelectorAll(".c.sel,tr.r.sel")) el.classList.remove("sel");
  const el = document.querySelector(`.c[data-id="${CSS.escape(S.sel)}"],tr.r[data-id="${CSS.escape(S.sel)}"]`);
  el?.classList.add("sel");
  el?.focus();
  el?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

/**
 * Moves the focus between home tiles.
 * @param {number} d
 * @returns {void}
 */
function navTiles(d) {
  const tiles = [...document.querySelectorAll(".tile")];
  const i = tiles.indexOf(document.activeElement);
  tiles[Math.max(0, Math.min(tiles.length - 1, i + d))]?.focus();
}

/**
 * Opens the command palette with actions on the selected card (move to each column, assign to me, message) and on the board (archive).
 * @returns {void}
 */
function palette() {
  const c = S.data?.cards.find((x) => x.id === S.sel);
  const actions = [];
  if (c && !S.data.readonly) {
    COLUMNS.forEach((col, i) => col !== c.column && actions.push({ label: t("pal.move_to", { id: c.source_id || c.id, col: t(`col.${col}`) }), hint: String(i + 1), run: () => boardActions().move(c.id, col) }));
    actions.push({ label: t("pal.assign_me", { id: c.source_id || c.id }), hint: "A", run: () => assignTo("user") });
    actions.push({ label: t("pal.message", { id: c.source_id || c.id }), hint: "M", run: message });
  }
  if (S.data?.kind === "board") actions.push({ label: t("pal.archive", { title: S.data.board.title || board() }), run: () => write(board(), [{ op: "archive" }], t("toast.archived")).then(() => go("#/")) });
  openPalette({
    boards: S.rows.filter((r) => !r.archived && !r.error).map((r) => ({ id: r.id, title: r.kind === "user" ? t("home.for_you") : r.title || r.id, cards: r.cards })),
    actions,
    openCard: (b, id) => go(`#/b/${encodeURIComponent(b)}/c/${encodeURIComponent(id)}`),
    openBoard: (b) => go(b === "user" ? "#/for-you" : `#/b/${encodeURIComponent(b)}`),
  });
}

/**
 * Returns where a write about card `id` of the current board goes: the source card for For you, else the board itself.
 * @param {string} id
 * @returns {{b: string, id: string}}
 */
function source(id) {
  const c = S.data.cards.find((x) => x.id === id);
  return c?.source_board && S.data.kind === "user" ? { b: c.source_board, id: c.source_id } : { b: board(), id };
}

/**
 * Sets who the selected card is for.
 * @param {string|null} who `user`, `agent` or null
 * @returns {void}
 */
function assignTo(who) {
  if (!S.sel) return;
  const tg = source(S.sel);
  write(tg.b, [{ op: "set", card: tg.id, changes: { assignee: who } }], t("toast.assigned"));
}

/**
 * Asks who the selected card is for (you, any agent, nobody) and sets it.
 * @returns {Promise<void>}
 */
async function assign() {
  if (!S.sel || !S.data || S.data.readonly && S.data.kind !== "user") return;
  const who = await modal((close) => h("div.dialog", { role: "dialog", "aria-modal": "true", "aria-label": t("assign.title") }, h("h3", {}, t("assign.title")),
    h("div.acts", { style: "justify-content:flex-start" }, h("button.btn", { onclick: () => close("user") }, t("assign.user")), h("button.btn.g", { onclick: () => close("agent") }, t("assign.agent")), h("button.btn.g", { onclick: () => close("") }, t("assign.none")))));
  if (who !== null) assignTo(who || null);
}

/**
 * Opens the selected card on its Messages tab with the writing box focused.
 * @returns {void}
 */
function message() {
  if (!S.sel) return;
  go({ ...S.route, card: S.sel });
  setTimeout(() => openDrawer(board(), S.sel, { readonly: !!S.data.readonly && S.data.kind !== "user", tab: "messages", compose: true, onClose: () => go({ ...S.route, card: undefined }), onChanged: refresh }), 0);
}

/**
 * Starts the page: theme, language, keyboard, live updates and the first route.
 * @returns {Promise<void>}
 */
async function start() {
  applyTheme();
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", applyTheme);
  trackHolding();
  const cfg = await get("/api/config");
  await Promise.all([load(cfg.lang), loadBuiltins()]);
  installKeys({
    palette,
    close: () => {
      closePicker();
      if (drawerOpen()) go({ ...S.route, card: undefined });
    },
    filter: () => document.getElementById("filter")?.focus(),
    nav,
    open: () => S.sel && S.route.name !== "home" && openCard(S.sel),
    move: (i) => S.sel && S.route.name !== "home" && boardActions().move(S.sel, COLUMNS[i]),
    assign,
    message,
    home: () => go("#/"),
    foryou: () => go("#/for-you"),
    help: showHelp,
  });
  subscribe(refresh, board);
  onRoute(show);
}

start();

