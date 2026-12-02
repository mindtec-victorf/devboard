import { t } from "./i18n.js";
import { agentIcon, forLabel, h, prioLabel, statusOf } from "./ui.js";

const ORDER = { todo: 0, blocked: 1, doing: 2, final: 3, done: 4 };

/**
 * Returns the sortable columns of the table: `# · Title · Status · For · Priority · Due · Estimate · Held by`, with Board first when the cards come from several boards; agents in For and Held by show with their icon.
 * @param {boolean} withBoard
 * @returns {{key: string, label: string, value: (c: object) => any, show: (c: object) => any}[]}
 */
function columns(withBoard) {
  const cols = [
    { key: "id", label: "#", value: (c) => [Number.parseInt(c.source_id || c.id, 10) || 1e9, c.source_id || c.id], show: (c) => c.source_id || c.id },
    { key: "title", label: t("f.title"), value: (c) => c.title.toLowerCase(), show: (c) => c.title },
    { key: "status", label: t("f.status"), value: (c) => ORDER[c.column] ?? 9, show: (c) => { const s = statusOf(c); return h("span.st", { class: s.cls }, s.text); } },
    { key: "for", label: t("f.for"), value: (c) => forLabel(c.assignee), show: (c) => (String(c.assignee || "").startsWith("agent:") ? h("span.agent", {}, agentIcon(c.assignee.slice(6)), forLabel(c.assignee)) : forLabel(c.assignee) || "—") },
    { key: "priority", label: t("f.priority"), value: (c) => c.priority || 99, show: (c) => (c.priority ? prioLabel(c.priority) : "—") },
    { key: "due", label: t("f.due"), value: (c) => c.due || "9999", show: (c) => c.due || "—" },
    { key: "estimate", label: t("f.estimate"), value: (c) => c.estimate || "", show: (c) => c.estimate || "—" },
    { key: "held", label: t("f.held_by"), value: (c) => c.claimed_by?.agent || "", show: (c) => (c.claimed_by ? h("span.agent", {}, agentIcon(c.claimed_by.agent), c.claimed_by.agent) : "") },
  ];
  if (withBoard) cols.unshift({ key: "board", label: t("f.board"), value: (c) => c.source_title || "", show: (c) => c.source_title || "" });
  return cols;
}

/**
 * Compares two sort values, arrays element by element.
 * @param {any} a
 * @param {any} b
 * @returns {number}
 */
function cmp(a, b) {
  if (Array.isArray(a)) return cmp(a[0], b[0]) || cmp(a[1], b[1]);
  return a < b ? -1 : a > b ? 1 : 0;
}

/**
 * Renders the table view of a board's cards (filtered by `only`); a header click sorts by that column ascending, a second click descending. A row click opens the card.
 * @param {object} data board payload
 * @param {{only: Set<string>|null, sort: {key: string, dir: 1|-1}|null, selected?: string, onSort: (s: {key: string, dir: 1|-1}) => void, open: (id: string) => void}} o
 * @returns {HTMLElement}
 */
export function renderTable(data, o) {
  const cols = columns(data.kind === "user");
  let rows = data.cards.filter((c) => !o.only || o.only.has(c.id));
  if (o.sort) {
    const col = cols.find((c) => c.key === o.sort.key);
    if (col) rows = [...rows].sort((a, b) => cmp(col.value(a), col.value(b)) * o.sort.dir);
  }
  const head = h("tr", {}, cols.map((c) => {
    const on = o.sort?.key === c.key;
    return h("th", { "aria-sort": on ? (o.sort.dir === 1 ? "ascending" : "descending") : null },
      h("button", { onclick: () => o.onSort({ key: c.key, dir: on && o.sort.dir === 1 ? -1 : 1 }) }, c.label, on ? (o.sort.dir === 1 ? " ↑" : " ↓") : ""));
  }));
  const body = rows.map((r) => h("tr.r", { dataset: { id: r.id }, class: r.id === o.selected ? "sel" : "", tabindex: "0", onclick: () => o.open(r.id), onkeydown: (e) => e.key === "Enter" && o.open(r.id) },
    cols.map((c) => h("td", {}, c.show(r)))));
  return h("div.tablewrap", { id: "table" }, h("table", {}, h("tbody", {}, head, body)));
}
