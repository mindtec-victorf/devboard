import { t } from "./i18n.js";
import { agentIcon, forLabel, h, icon, prioLabel, statusOf } from "./ui.js";

/**
 * Renders a board card as in the approved look: `#id`, the title (clamped at three lines, whole in the tooltip), labelled field chips, the status pill with message/file/checklist counters, and one context line (the agent's question, who holds it, or what it waits on); a thin bar shows progress between 1 and 99 % when there is no checklist.
 * @param {object} c card view from the API
 * @param {{request?: {by: string, text: string}, draggable?: boolean, selected?: boolean, sourceTitle?: string}} [o]
 * @returns {HTMLElement}
 */
export function renderCard(c, o = {}) {
  const st = statusOf(c);
  const fields = [];
  if (c.source_title) fields.push(chip(t("f.board"), c.source_title));
  if (c.priority) fields.push(chip(t("f.priority"), prioLabel(c.priority)));
  if (c.due) fields.push(chip(t("f.due"), c.due));
  if (c.estimate) fields.push(chip(t("f.estimate"), c.estimate));
  if (c.assignee && st.cls !== "you") fields.push(chip(t("f.for"), forLabel(c.assignee)));
  for (const tag of c.tags || []) fields.push(h("span.fv", {}, tag));
  const counters = [];
  const msgs = (c.messages_open || 0) + (c.requests_open || 0);
  if (msgs) counters.push(h("span", { title: t("chip.messages") }, icon("msg"), msgs));
  if (c.files_count) counters.push(h("span", { title: t("chip.files") }, icon("clip"), c.files_count));
  if (c.checklist) counters.push(h("span", { title: t("f.checklist") }, icon("list"), `${c.checklist[1]}/${c.checklist[0]}`));
  let line = null;
  if (o.request) line = h("div.ask", {}, t("card.asks", { agent: o.request.by, text: o.request.text }));
  else if (c.claimed_by) line = h("div.who", {}, agentIcon(c.claimed_by.agent), h("b", {}, c.claimed_by.agent), " ", t("card.working"));
  else if (c.waiting) line = h("div.who", {}, t("card.waiting_on", { text: c.waiting }));
  else if (c.blocked) line = h("div.who", {}, t("card.blocked_by", { text: c.blocked }));
  const bar = !c.checklist && c.progress > 0 && c.progress < 100 ? h("div.bar", {}, h("b", { style: `width:${c.progress}%` })) : null;
  return h("button.c", { dataset: { id: c.id }, class: o.selected ? "sel" : "", draggable: o.draggable ? "true" : null, title: c.title, "aria-label": `#${c.id} ${c.title} · ${st.text}` },
    h("div.num", {}, `#${c.source_id || c.id}`),
    h("div.tt", {}, c.title),
    fields.length ? h("div.fl", {}, fields) : null,
    h("div.row", {}, h("span.st", { class: st.cls }, st.text), counters.length ? h("span.sq", {}, counters) : null),
    line, bar);
}

/**
 * Returns a labelled field chip such as "Due 2026-12-20".
 * @param {string} label
 * @param {string} value
 * @returns {HTMLElement}
 */
function chip(label, value) {
  return h("span.fv", {}, h("i", {}, label), value);
}
