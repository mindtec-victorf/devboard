import { t } from "./i18n.js";

/**
 * Builds an element: `h("button.btn.g#save", {onclick, title}, "Save", child)`; attributes starting with `on` become listeners, `class`/`style`/`dataset` are applied as such, `null`/`false` children are skipped and strings become text.
 * @param {string} tag tag name with optional `.class` and `#id` parts
 * @param {Object<string, any>} [attrs]
 * @param {...(Node|string|number|null|false|Array)} kids
 * @returns {HTMLElement}
 */
export function h(tag, attrs = {}, ...kids) {
  const [name, ...rest] = tag.split(/(?=[.#])/);
  const el = document.createElement(name);
  for (const p of rest) p[0] === "." ? el.classList.add(p.slice(1)) : (el.id = p.slice(1));
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (k === "class") el.className += " " + v;
    else if (k === "dataset") Object.assign(el.dataset, v);
    else if (k === "style") el.style.cssText = v;
    else el.setAttribute(k, v === true ? "" : v);
  }
  add(el, kids);
  return el;
}

/**
 * Appends children to an element, flattening arrays and skipping `null`/`false`.
 * @param {HTMLElement} el
 * @param {Array} kids
 * @returns {void}
 */
function add(el, kids) {
  for (const k of kids) {
    if (k == null || k === false) continue;
    if (Array.isArray(k)) add(el, k);
    else el.append(k instanceof Node ? k : document.createTextNode(String(k)));
  }
}

/**
 * Returns an `<svg><use href="#i-<name>"></svg>` icon.
 * @param {string} name icon id without the `i-` prefix
 * @returns {SVGElement}
 */
export function icon(name) {
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const u = document.createElementNS("http://www.w3.org/2000/svg", "use");
  u.setAttribute("href", `#i-${name}`);
  s.append(u);
  s.setAttribute("aria-hidden", "true");
  return s;
}

/**
 * Returns the brand icon of an agent in its brand colour, or in the text colour when the brand colour is near black (from its name's first word, as `claude-main` → Claude) or a generic bot icon.
 * @param {string} agent
 * @returns {SVGElement}
 */
export function agentIcon(agent) {
  const icons = typeof AGENT_ICONS === "undefined" ? {} : AGENT_ICONS;
  const known = icons[String(agent).split(/[-_:@]/)[0].toLowerCase()];
  if (!known) return icon("bot");
  const s = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  s.setAttribute("viewBox", "0 0 24 24");
  s.setAttribute("class", "ai");
  s.setAttribute("aria-hidden", "true");
  const p = document.createElementNS("http://www.w3.org/2000/svg", "path");
  p.setAttribute("d", known.path);
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(known.hex.slice(i, i + 2), 16));
  if (0.2126 * r + 0.7152 * g + 0.0722 * b > 60) p.setAttribute("fill", `#${known.hex}`);
  s.append(p);
  return s;
}

let toastTimer = 0;

/**
 * Shows a short message at the bottom of the screen for 3.5 s.
 * @param {string} text
 * @returns {void}
 */
export function toast(text) {
  const el = document.getElementById("toast");
  el.textContent = text;
  el.classList.add("on");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove("on"), 3500);
}

/**
 * Shows a modal over the page and resolves with the value its content passes to `close`; Esc or a click outside resolves `null`, and focus returns to where it was.
 * @param {(close: (v: any) => void) => HTMLElement} build builds the dialog from a `close` function
 * @returns {Promise<any>}
 */
export function modal(build) {
  const veil = document.getElementById("veil");
  return new Promise((resolve) => {
    const prev = document.activeElement;
    const close = (v) => {
      veil.classList.remove("on");
      veil.replaceChildren();
      removeEventListener("keydown", onKey, true);
      prev?.focus?.();
      resolve(v);
    };
    const onKey = (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        close(null);
      }
    };
    veil.replaceChildren(build(close));
    veil.onclick = (e) => e.target === veil && close(null);
    veil.classList.add("on");
    addEventListener("keydown", onKey, true);
    veil.querySelector("input,button.btn,button")?.focus();
  });
}

/**
 * Asks a yes/no question in a dialog.
 * @param {string} title
 * @param {string} body
 * @param {string} yes label of the confirming button
 * @returns {Promise<boolean>}
 */
export async function confirmDialog(title, body, yes) {
  const v = await modal((close) =>
    h("div.dialog", { role: "dialog", "aria-modal": "true", "aria-label": title },
      h("h3", {}, title), h("div", {}, body),
      h("div.acts", {}, h("button.btn.g", { onclick: () => close(false) }, t("ui.cancel")), h("button.btn", { onclick: () => close(true) }, yes))));
  return v === true;
}

/**
 * Runs a DOM change inside a View Transition when the browser has them and motion is allowed, else at once.
 * @param {() => void} fn
 * @returns {Promise<void>}
 */
export async function swap(fn) {
  if (!document.startViewTransition || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    fn();
    return;
  }
  await document.startViewTransition(fn).finished.catch(() => {});
}

/**
 * Returns the status pill of a card, the most urgent first: held by an agent → Working; an open request or for the person → Waiting for you; waiting → Waiting; blocked → Blocked; final touches → its %; started → Started; done → Done; else To do.
 * @param {object} c card view
 * @returns {{cls: string, text: string}}
 */
export function statusOf(c) {
  if (c.claimed_by) return { cls: "work", text: t("st.working") };
  if (c.requests_open > 0 || c.assignee === "user" || String(c.assignee || "").startsWith("user:")) return { cls: "you", text: t("st.for_you") };
  if (c.waiting) return { cls: "wait", text: t("st.waiting") };
  if (c.blocked) return { cls: "block", text: t("st.blocked") };
  if (c.column === "final") return { cls: "final", text: `${c.progress ?? 90}%` };
  if (c.column === "done") return { cls: "done", text: t("st.done") };
  if (c.started || c.column === "doing") return { cls: "todo", text: t("st.started") };
  return { cls: "todo", text: t("st.todo") };
}

/**
 * Returns the label of a numeric priority: 1 High, 2 Medium, 3 and above Low (with the number).
 * @param {number} p
 * @returns {string}
 */
export function prioLabel(p) {
  if (p === 1) return t("prio.high");
  if (p === 2) return t("prio.medium");
  return t("prio.low", { n: p });
}

/**
 * Returns who a card is for, in words: you, any agent, an agent's name, or nothing.
 * @param {string|undefined} a assignee
 * @returns {string}
 */
export function forLabel(a) {
  if (!a) return "";
  if (a === "user" || a.startsWith("user:")) return t("for.you");
  if (a === "agent") return t("for.agent");
  return a.replace(/^agent:/, "");
}

/**
 * Returns a short relative time such as "3 min ago".
 * @param {string} ts ISO time
 * @returns {string}
 */
export function ago(ts) {
  const s = (Date.now() - Date.parse(ts)) / 1000;
  if (!Number.isFinite(s)) return "";
  if (s < 60) return t("time.just_now");
  if (s < 3600) return t("time.min", { n: Math.floor(s / 60) });
  if (s < 86400) return t("time.hours", { n: Math.floor(s / 3600) });
  if (s < 172800) return t("time.yesterday");
  return t("time.days", { n: Math.floor(s / 86400) });
}
