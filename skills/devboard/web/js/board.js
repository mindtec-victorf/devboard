import { renderCard } from "./card.js";
import { t } from "./i18n.js";
import { h, icon } from "./ui.js";

export const COLUMNS = ["todo", "blocked", "doing", "final", "done"];
/** @type {number} cards above which a board lets the browser skip laying out and painting off-screen cards */
export const BIG = 150;
const ICONS = { todo: "lock", blocked: "flag", doing: "play", final: "check", done: "check" };

/**
 * Returns where a card sorts in its column: its rank when someone placed it, else after the placed ones in the board's order.
 * @param {object} c card view
 * @param {object[]} all every card of the board, in server order
 * @returns {number}
 */
export function effRank(c, all) {
  if (c.rank != null && Number.isFinite(Number(c.rank))) return Number(c.rank);
  return 1e6 + all.findIndex((x) => x.id === c.id);
}

/**
 * Returns the cards of one column: For you keeps the server order (the person's own order); other boards sort by `effRank`.
 * @param {object} data board payload from `/api/b/<id>`
 * @param {string} col column key
 * @param {Set<string>|null} only card ids the filter keeps, or null for all
 * @returns {object[]}
 */
export function columnCards(data, col, only) {
  const cs = data.cards.filter((c) => c.column === col && (!only || only.has(c.id)));
  return data.kind === "user" ? cs : cs.sort((a, b) => effRank(a, data.cards) - effRank(b, data.cards));
}

/**
 * Renders the board view: the filter field, then five 365 px glass columns (For you adds Done as an empty drop target). Cards can be dragged within and between columns; "+ Add a card" and the column menu ("Move all to…") write through `act`. Read-only boards show no drag, add or menu. A board with more than `BIG` cards gets the `big` class, so the browser skips layout and paint of the cards off screen.
 * @param {object} data board payload from `/api/b/<id>`
 * @param {{requests: Map<string, {by: string, text: string}>, selected?: string, only: Set<string>|null, filter: string, filterError?: string, act: object}} o
 *   `act` has `open(card)`, `move(card, col, rank|undefined)`, `order(ids)`, `add(col, title)`, `moveAll(from, to)` and `filter(text)`
 * @returns {HTMLElement}
 */
export function renderBoard(data, o) {
  const user = data.kind === "user";
  const ro = data.readonly && !user;
  const cols = COLUMNS.map((key) => {
    const cs = user && key === "done" ? [] : columnCards(data, key, o.only);
    const name = t(`col.${key}`);
    const head = h("div.ch", {}, icon(ICONS[key]), name, h("span.n", {}, cs.length),
      ro || user ? null : h("button.dots", { "aria-label": t("col.menu", { col: name }), "aria-haspopup": "menu", onclick: (e) => menu(e, key, o.act) }, "···"));
    const add = ro || user ? null : h("button.add", { onclick: (e) => addForm(e.currentTarget, key, o.act) }, t("col.add"));
    const list = h("div.cards", {}, cs.map((c) => renderCard(c, { request: o.requests.get(c.id), draggable: !ro, selected: c.id === o.selected })),
      cs.length ? null : h("div.empty", {}, user && key === "done" ? t("col.deliver") : t("col.empty")));
    return h("section.col", { dataset: { col: key }, "aria-label": name }, head, add, list);
  });
  const big = data.cards.length > BIG;
  const board = h("section.board", { id: "board", class: [user ? "foryou" : "", big ? "big" : ""].join(" ").trim() }, cols);
  for (const el of board.querySelectorAll(".c")) el.addEventListener("click", () => o.act.open(el.dataset.id));
  if (!ro) wireDrag(board, data, o);
  const input = h("input", { id: "filter", type: "search", value: o.filter, placeholder: t("filter.placeholder"), "aria-label": t("filter.label"), spellcheck: "false", oninput: (e) => o.act.filter(e.target.value) });
  const bar = h("div.filter", {}, icon("filter"), input, o.filterError ? h("span.err", { role: "alert" }, o.filterError) : null);
  return h("div", { style: "height:100%" }, bar, board);
}

/**
 * Opens the column menu with "Move all to…" one entry per other column; it closes on a choice, Esc or a click elsewhere.
 * @param {MouseEvent} e
 * @param {string} key column key
 * @param {object} act board actions
 * @returns {void}
 */
function menu(e, key, act) {
  e.stopPropagation();
  const head = e.currentTarget.parentElement;
  head.querySelector(".menu")?.remove();
  const close = () => {
    m.remove();
    removeEventListener("click", close);
  };
  const m = h("div.menu", { role: "menu", onkeydown: (ev) => ev.key === "Escape" && (close(), e.target.focus()) },
    h("div.mh", {}, t("col.move_all")),
    COLUMNS.filter((c) => c !== key).map((c) => h("button", { role: "menuitem", onclick: () => { close(); act.moveAll(key, c); } }, t(`col.${c}`))));
  head.append(m);
  m.querySelector("button").focus();
  setTimeout(() => addEventListener("click", close), 0);
}

/**
 * Replaces "+ Add a card" with a title field: Enter adds the card to the column, Esc or leaving it empty cancels.
 * @param {HTMLElement} btn
 * @param {string} key column key
 * @param {object} act board actions
 * @returns {void}
 */
function addForm(btn, key, act) {
  const input = h("input", { "aria-label": t("col.add_title"), placeholder: t("col.add_title") });
  const form = h("div.addf", {}, input);
  const back = () => form.replaceWith(btn);
  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      back();
    }
    if (e.key === "Enter" && input.value.trim()) act.add(key, input.value.trim());
  });
  input.addEventListener("blur", () => !input.value.trim() && back());
  btn.replaceWith(form);
  input.focus();
}

/**
 * Returns where a drop lands in a column: the index before the first card whose middle is below the pointer.
 * @param {HTMLElement} col
 * @param {number} y pointer position
 * @param {string} dragId
 * @returns {number}
 */
function dropIndex(col, y, dragId) {
  const els = [...col.querySelectorAll(".c")].filter((el) => el.dataset.id !== dragId);
  const i = els.findIndex((el) => {
    const r = el.getBoundingClientRect();
    return y < r.top + r.height / 2;
  });
  return i < 0 ? els.length : i;
}

/**
 * Wires drag and drop: a drop in another column moves the card there with a rank between its new neighbours; a drop in the same column only changes the rank. On For you a same-column drop stores the person's order and a drop on Done delivers the card. Linked cards only change column.
 * @param {HTMLElement} board
 * @param {object} data
 * @param {object} o
 * @returns {void}
 */
function wireDrag(board, data, o) {
  let dragId = null;
  for (const el of board.querySelectorAll(".c[draggable=true]")) {
    el.addEventListener("dragstart", (e) => {
      dragId = el.dataset.id;
      el.classList.add("dragging");
      e.dataTransfer.setData("text/plain", dragId);
      e.dataTransfer.effectAllowed = "move";
    });
    el.addEventListener("dragend", () => {
      el.classList.remove("dragging");
      dragId = null;
    });
  }
  for (const col of board.querySelectorAll(".col")) {
    col.addEventListener("dragover", (e) => {
      if (!dragId) return;
      e.preventDefault();
      col.classList.add("drop");
    });
    col.addEventListener("dragleave", (e) => !col.contains(e.relatedTarget) && col.classList.remove("drop"));
    col.addEventListener("drop", (e) => {
      e.preventDefault();
      col.classList.remove("drop");
      const id = dragId;
      dragId = null;
      const c = id && data.cards.find((x) => x.id === id);
      if (!c) return;
      const key = col.dataset.col;
      const i = dropIndex(col, e.clientY, id);
      const others = columnCards(data, key, null).filter((x) => x.id !== id);
      if (data.kind === "user") {
        if (key !== c.column) return o.act.move(id, key);
        const ids = data.cards.map((x) => x.id).filter((x) => x !== id);
        const at = others[i] ? ids.indexOf(others[i].id) : ids.indexOf(others[others.length - 1]?.id) + 1;
        ids.splice(at, 0, id);
        return o.act.order(ids);
      }
      if (c.column === key && columnCards(data, key, null).indexOf(c) === i) return;
      const prev = others[i - 1];
      const next = others[i];
      const rank = c.source_board ? undefined : prev && next ? (effRank(prev, data.cards) + effRank(next, data.cards)) / 2 : prev ? effRank(prev, data.cards) + 1 : next ? effRank(next, data.cards) - 1 : 0;
      if (c.column === key && rank === undefined) return;
      o.act.move(id, key, rank);
    });
  }
}
