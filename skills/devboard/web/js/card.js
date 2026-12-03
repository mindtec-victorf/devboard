import { t } from "./i18n.js";
import { agentBrand, h, icon, prioLabel, statusOf } from "./ui.js";

const DAY = 86400000;

/**
 * Renders a board card in two parts. The task part on top: `#id` with the message/file/checklist counters and three signal dots on its right (priority, due date, state; see `dots`), the title (clamped at three lines, whole in the tooltip), the source board's title in small muted text under it when the card comes from another board, and one row with the status pill followed by the tag chips. The responsibility part below a thin rule: the avatars of who is on the card on the left (see `people`) followed by who has it (see `holder`), the time to the due date on the right (see `dueIn`), the agent's question as a chat bubble when there is one, and at the bottom the time bar of a card with an estimate (see `timeBar`) or, without an estimate and checklist, a thin progress bar between 1 and 99 %. A card waiting for the person or held by an agent has no pill (its state dot says it; a card waiting for the person is also tinted violet with a violet border), so its row holds only the tags, and there is no row without tags.
 * @param {object} c card view from the API
 * @param {{request?: {by: string, text: string}, draggable?: boolean, selected?: boolean, sourceTitle?: string}} [o]
 * @returns {HTMLElement}
 */
export function renderCard(c, o = {}) {
  const st = statusOf(c);
  const tags = (c.tags || []).map((tag) => h("span.fv", {}, tag));
  const counters = [];
  const msgs = (c.messages_open || 0) + (c.requests_open || 0);
  if (msgs) counters.push(h("span", { title: t("chip.messages") }, icon("msg"), msgs));
  if (c.files_count) counters.push(h("span", { title: t("chip.files") }, icon("clip"), c.files_count));
  if (c.checklist) counters.push(h("span", { title: t("f.checklist") }, icon("list"), `${c.checklist[1]}/${c.checklist[0]}`));
  const you = st.cls === "you";
  const ask = o.request ? h("div.ask", {}, avatar(o.request.by), h("div.bub", {}, h("div.ah", {}, h("b", {}, o.request.by), " ", t("card.asks_short")), h("div.bt", {}, o.request.text))) : null;
  const bar = c.estimate ? timeBar(c) : !c.checklist && c.progress > 0 && c.progress < 100 ? h("div.bar", {}, h("b", { style: `width:${c.progress}%` })) : null;
  const pill = st.cls !== "you" && st.cls !== "work";
  const top = !pill && !tags.length ? null : h("div.row", {}, pill ? h("span.st", { class: st.cls }, st.text) : null, tags);
  return h("button.c", { dataset: { id: c.id }, class: [o.selected ? "sel" : "", you ? "you" : ""].join(" ").trim(), draggable: o.draggable ? "true" : null, title: c.title, "aria-label": `#${c.id} ${c.title} · ${st.text}` },
    h("div.chd", {}, h("span.num", {}, `#${c.source_id || c.id}`), counters.length ? h("span.sq", {}, counters) : null, dots(c, st)),
    h("div.tt", {}, c.title),
    c.source_title ? h("div.src", {}, c.source_title) : null,
    top,
    h("div.resp", {}, h("div.rrow", {}, people(c, o.request?.by), holder(c), dueIn(c)), ask, bar));
}

/**
 * Returns who has a card, in one muted line that ellipsizes: the agent holding it ("claude-main · working"), what it is blocked by or waits on, the agent or "any agent" it is for, or "With you".
 * @param {object} c card view
 * @returns {HTMLElement}
 */
function holder(c) {
  const a = String(c.assignee || "");
  let text = t("resp.you");
  if (c.claimed_by) text = t("resp.working", { agent: c.claimed_by.agent });
  else if (c.blocked) text = t("card.blocked_by", { text: c.blocked });
  else if (c.waiting) text = t("card.waiting_on", { text: c.waiting });
  else if (a.startsWith("agent:")) text = a.slice(6);
  else if (a === "agent") text = t("for.agent");
  return h("span.rwho", { title: text }, text);
}

/**
 * Returns the time left to a card's due date as short text on the right of its responsibility row ("in 3 days", "due today", "3 days late", red when late, amber within three days), with the date as tooltip, or null when the card has no due date.
 * @param {object} c card view
 * @returns {HTMLElement|null}
 */
function dueIn(c) {
  if (!c.due) return null;
  const today = new Date(new Date().toDateString()).getTime();
  const days = Math.round((Date.parse(`${c.due}T00:00:00`) - today) / DAY);
  const text = days < 0 ? t("due.late", { n: -days }) : days === 0 ? t("due.today") : t("due.in", { n: days });
  return h("span.rdue", { class: days < 0 ? "r" : days < 3 ? "y" : "", title: t("dot.due_g", { d: c.due }).split(" · ")[0] }, icon("cal"), text);
}

/**
 * Returns a round avatar: a known agent is its logo in white on its brand colour, an unknown agent a bot in white on a hue taken from its name, and `null` the board's owner as a person in white on a warm gradient ("You"); the tooltip and accessible name are `tip`, by default the agent's name or "You".
 * @param {string|null} agent agent name, or null for the person
 * @param {string} [tip]
 * @returns {HTMLElement}
 */
export function avatar(agent, tip) {
  const label = tip || agent || t("for.you");
  const known = agent && agentBrand(agent);
  let glyph = icon(agent ? "bot" : "user");
  let bg = "";
  if (known) {
    glyph = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    glyph.setAttribute("viewBox", "0 0 24 24");
    glyph.setAttribute("aria-hidden", "true");
    const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
    path.setAttribute("d", known.path);
    glyph.append(path);
    bg = `background:#${known.hex}`;
  } else if (agent) {
    const hue = [...agent].reduce((n, ch) => (n * 31 + ch.charCodeAt(0)) % 360, 7);
    bg = `background:linear-gradient(135deg,hsl(${hue} 70% 58%),hsl(${(hue + 40) % 360} 70% 46%))`;
  }
  return h("span.av", { class: known ? "brand" : agent ? "bot" : "me", style: bg, title: label, "aria-label": label, role: "img" }, glyph);
}

/**
 * Returns the overlapping avatars of everyone on a card, each agent once, in this order and each drawn over the next: the agent holding it (green dot and a turning ring, "working" in its tooltip), the agent it is for, the agent asking the person a question, a bot for "any agent", and the person when the card is for them, an agent is asking them, or no agent is on it.
 * @param {object} c card view
 * @param {string} [asker] agent with an open question to the person on this card
 * @returns {HTMLElement}
 */
function people(c, asker) {
  const list = [];
  const held = c.claimed_by?.agent;
  if (held) list.push(h("span.held", {}, avatar(held, `${held} · ${t("st.working")}`)));
  const a = String(c.assignee || "");
  const named = a.startsWith("agent:") ? a.slice(6) : "";
  if (named && named !== held) list.push(avatar(named));
  if (asker && asker !== held && asker !== named) list.push(avatar(asker));
  if (a === "agent") list.push(avatar("agent", t("for.agent")));
  if (!list.length || asker || a === "user" || a.startsWith("user:")) list.push(avatar(null));
  list.forEach((el, i) => { el.style.zIndex = String(list.length - i); });
  return h("span.avs", {}, list);
}

/**
 * Reads a duration such as `~40h`, `12h37`, `12h 37min`, `2d` (8 h a day), `90min` or a bare number of hours, adding up every part; a number without a unit right after an `h` part counts as minutes, any other number without a unit as hours.
 * @param {string} text
 * @returns {number|null} hours, or null when there is no number
 */
export function hours(text) {
  const s = String(text || "").toLowerCase();
  let total = 0;
  let found = false;
  for (const m of s.matchAll(/(\d+(?:[.,]\d+)?)\s*(d|h|min|m)?/g)) {
    const n = Number(m[1].replace(",", "."));
    const unit = m[2] || (found && /h\s*$/.test(s.slice(0, m.index)) ? "min" : "h");
    total += unit === "d" ? n * 8 : unit === "h" ? n : n / 60;
    found = true;
  }
  return found ? total : null;
}

/**
 * Returns the time bar of a card with an estimate: it fills with the time spent (`spent`) against the estimate, turns amber from 80 % and red past 100 % (then full), and its tooltip gives both durations and the percentage, or the estimate alone when nothing was spent.
 * @param {object} c card view with `estimate` and optional `spent`
 * @returns {HTMLElement}
 */
function timeBar(c) {
  const est = hours(c.estimate);
  const spent = hours(c.spent);
  const pct = est && spent ? Math.round((spent / est) * 100) : 0;
  const tip = spent ? t("time.bar", { spent: c.spent, est: c.estimate, pct }) : t("time.bar_none", { est: c.estimate });
  const lvl = pct > 100 ? "over" : pct >= 80 ? "near" : "";
  return h("div.tbar", { class: lvl, title: tip, "aria-label": tip, role: "img" }, h("b", { style: `width:${Math.min(pct, 100)}%` }));
}

/**
 * Returns the three signal dots of a card, each with its meaning as tooltip and accessible name: priority (high red, medium amber, low green), due date (overdue red, due within three days amber, later green) and state (blocked red, also when the card waits for the person; waiting on someone amber, held by an agent green, breathing while the agent works); a dot without a value is a hollow grey ring.
 * @param {object} c card view
 * @param {{cls: string, text: string}} st the card's status pill
 * @returns {HTMLElement}
 */
function dots(c, st) {
  const dot = (lvl, tip) => h("i", { class: lvl, title: tip, "aria-label": tip, role: "img" });
  const p = c.priority === 1 ? "r" : c.priority === 2 ? "y" : c.priority ? "g" : "";
  let d = "";
  if (c.due) {
    const left = (Date.parse(c.due) - Date.now()) / DAY;
    d = left < -1 ? "r" : left < 3 ? "y" : "g";
  }
  const s = c.blocked || st.cls === "block" ? "r" : st.cls === "wait" || st.cls === "you" ? "y" : st.cls === "work" ? "g" : "";
  return h("span.dots", {},
    dot(p, c.priority ? t("dot.priority", { v: prioLabel(c.priority) }) : t("dot.no_priority")),
    dot(d, c.due ? t(`dot.due_${d}`, { d: c.due }) : t("dot.no_due")),
    dot(st.cls === "work" && !c.blocked ? "g live" : s, s ? t("dot.state", { v: c.blocked && st.cls !== "block" ? t("st.blocked") : st.text }) : t("dot.no_state")));
}
