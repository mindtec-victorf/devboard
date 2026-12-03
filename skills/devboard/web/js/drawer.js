import { moveCard } from "./actions.js";
import { get, ops, sendToAgent, upload } from "./api.js";
import { COLUMNS } from "./board.js";
import { avatar } from "./card.js";
import { t } from "./i18n.js";
import { ago, confirmDialog, forLabel, h, icon, prioLabel, toast } from "./ui.js";

const IMG = /\.(png|jpe?g|gif|webp|svg|avif)$/i;
const SHOWN = 40;
const CHIPS = ["priority", "due", "estimate", "spent", "blocked", "waiting"];
const MORE = ["title", "next", "situation", "estimate", "spent", "blocked", "waiting"];
const PEOPLE = ["human", "user"];
let state = null;

/**
 * Returns where writes about the open card go: its source board and id for For you and linked cards, else the board and card shown.
 * @param {string} board
 * @param {object} d card detail
 * @returns {{board: string, card: string}}
 */
function target(board, d) {
  return d.source_board ? { board: d.source_board, card: d.source_id } : { board, card: d.id };
}

/**
 * Opens (or refreshes) the drawer for a card of a board on tab `tab` (`conversation`, the default, or `files`); refreshing the same card keeps the tab, the scroll position, the field being edited, the quote and the count of items already seen.
 * @param {string} board board id as routed (`user` for For you)
 * @param {string} card card id as shown on that board
 * @param {{onClose: () => void, onChanged: () => void, readonly: boolean, tab?: string, compose?: boolean}} o
 * @returns {Promise<void>}
 */
export async function openDrawer(board, card, o) {
  const prev = state && state.board === board && state.card === card ? state : null;
  const d = await get(`/api/b/${encodeURIComponent(board)}/cards/${encodeURIComponent(card)}?events=0`);
  state = {
    board, card, d, o, ro: o.readonly,
    tab: o.tab || prev?.tab || "conversation",
    all: prev?.all || false, full: prev?.full || false, edit: prev?.edit || null, quote: prev?.quote || null,
    threads: prev?.threads || new Set(), replying: prev?.replying ?? null,
    seen: prev ? prev.seen : null,
  };
  const el = document.getElementById("drawer");
  const top = prev ? el.querySelector(".db")?.scrollTop : 0;
  render();
  el.classList.add("on");
  const db = el.querySelector(".db");
  if (db) db.scrollTop = top || 0;
  if (o.compose) el.querySelector("#compose")?.focus();
}

/**
 * Closes the drawer without changing the route.
 * @returns {void}
 */
export function closeDrawer() {
  state = null;
  const el = document.getElementById("drawer");
  el.classList.remove("on", "wide");
}

/**
 * Returns whether the drawer shows a card.
 * @returns {boolean}
 */
export function drawerOpen() {
  return !!state;
}

/**
 * Sends ops about the open card to its write target; a conflict reloads the card with a notice, other failures show the server's message. Returns whether the write went through.
 * @param {object[]} list
 * @returns {Promise<boolean>}
 */
async function write(list) {
  const tg = target(state.board, state.d);
  try {
    await ops(tg.board, list.map((x) => ({ ...x, card: x.card ?? tg.card })));
    state.o.onChanged();
    return true;
  } catch (e) {
    if (e.status === 409) {
      toast(t("drawer.stale"));
      state.o.onChanged();
    } else toast(t("toast.fail", { err: e.body?.error || e.status }));
    return false;
  }
}

/**
 * Moves the open card to a column of its source board, asking before delivering a card an agent holds.
 * @param {string} status
 * @returns {Promise<void>}
 */
async function moveTo(status) {
  const tg = target(state.board, state.d);
  try {
    await moveCard(tg.board, tg.card, status);
  } catch (e) {
    toast(e.status === 409 ? t("drawer.stale") : t("toast.fail", { err: e.body?.error || e.status }));
  }
  state.o.onChanged();
}

/**
 * Opens a terminal with the agent on the open card (its source board and id) and says where, or why it could not.
 * @returns {Promise<void>}
 */
async function toAgent() {
  const tg = target(state.board, state.d);
  try {
    const r = await sendToAgent(tg.board, tg.card);
    toast(t("agent.opened", { dir: r.dir }));
  } catch (e) {
    toast(e.status === 409 ? t("agent.no_folder") : t("toast.fail", { err: e.body?.error || e.status }));
  }
}

/**
 * Renders the drawer for the current state: a one-line bar (title cut with an ellipsis, its full text on hover; send to an agent, full width, close), the field chips, the next step, the Conversation and Files tabs, and the open tab.
 * @returns {void}
 */
function render() {
  const { d } = state;
  const el = document.getElementById("drawer");
  const tabs = [["conversation", t("tab.conversation"), (d.messages || []).length || null], ["files", t("tab.files"), (d.files || []).length || null]];
  el.replaceChildren(
    h("div.dh", {},
      h("div.dbar", {},
        h("h1.ttl", { title: d.title }, d.title),
        state.ro ? null : h("button.ib#to-agent", { "aria-label": t("agent.send"), title: t("agent.send"), onclick: toAgent }, icon("bot")),
        h("button.ib", { "aria-label": t("drawer.expand"), title: t("drawer.expand"), onclick: () => el.classList.toggle("wide") }, icon("exp")),
        h("button.ib#drawer-close", { "aria-label": t("drawer.close"), title: t("drawer.close"), onclick: () => state.o.onClose() }, icon("x"))),
      chips(),
      d.next || d.situation ? h("div.next", {}, icon("play"), h("div", {}, h("b", {}, t("f.next"), ": "), d.next || "—", d.situation ? h("div.now", {}, t("drawer.now", { text: d.situation })) : null)) : null,
      h("div.tabs", { role: "tablist" }, tabs.map(([k, label, n]) =>
        h("button", { role: "tab", "aria-selected": String(k === state.tab), class: k === state.tab ? "on" : "", dataset: { tab: k }, onclick: () => { state.tab = k; render(); } }, label, n ? h("span.k", {}, n) : null)))),
    state.tab === "files" ? h("div.db", { role: "tabpanel" }, files()) : conversation());
}

/**
 * Returns the chip row under the title: the source board (For you and linked cards; opens the card there), the column and who the card is for (each a one-click select), open requests, the agent holding the card, one chip per filled field (click to edit), `+ Priority` and `+ Due` when empty, and a More menu for the other fields; the field being edited shows as an input that saves on Enter or change and cancels on Escape or leaving it.
 * @returns {HTMLElement}
 */
function chips() {
  const d = state.d;
  const ro = state.ro;
  const out = h("div.chips");
  if (d.source_board && state.board !== d.source_board) {
    out.append(h("a.chip.src", { href: `#/b/${encodeURIComponent(d.source_board)}/c/${encodeURIComponent(d.source_id)}`, title: t("drawer.open_board") }, icon("board"), d.source_title || d.source_board));
  }
  out.append(h("label.chip.colm", {}, h("span.dot", { class: d.column }),
    h("select", { "aria-label": t("drawer.column"), disabled: ro || null, onchange: (e) => moveTo(e.target.value) },
      COLUMNS.map((c) => h("option", { value: c, selected: c === d.column || null }, t(`col.${c}`))))));
  const to = d.assignee || "";
  out.append(h("label.chip.for", { class: to === "user" || to.startsWith("user:") ? "you" : "" }, icon("user"),
    h("select", { "aria-label": t("f.for"), disabled: ro || null, onchange: (e) => save("assignee", e.target.value || null) },
      [["", t("assign.none")], ["user", t("assign.user")], ["agent", t("assign.agent")]].map(([v, l]) => h("option", { value: v, selected: to === v || null }, l)),
      to && !["user", "agent"].includes(to) ? h("option", { value: to, selected: true }, forLabel(to)) : null)));
  if (d.requests_open > 0) out.append(h("span.chip.ask", {}, d.requests_open === 1 ? t("drawer.request_one") : t("drawer.requests", { n: d.requests_open })));
  if (d.claimed_by) out.append(h("span.chip", {}, avatar(d.claimed_by.agent), d.claimed_by.agent, d.claimed_by.until ? ` · ${t("drawer.until", { time: String(d.claimed_by.until).slice(11, 16) })}` : ""));
  for (const k of CHIPS) {
    if (state.edit === k) out.append(editor(k));
    else if (d[k]) out.append(h("button.chip", { disabled: ro || null, title: t(`f.${k}`), onclick: () => editField(k) }, `${t(`f.${k}`)}: ${k === "priority" ? prioLabel(d[k]) : d[k]}`));
    else if (!ro && (k === "priority" || k === "due")) out.append(h("button.chip.ghost", { onclick: () => editField(k) }, `+ ${t(`f.${k}`)}`));
  }
  if (state.edit && !CHIPS.includes(state.edit)) out.append(editor(state.edit));
  if (!ro) {
    out.append(h("label.chip.ghost", {}, `+ ${t("drawer.more")}`,
      h("select", { "aria-label": t("drawer.more"), onchange: (e) => editField(e.target.value) },
        h("option", { value: "", selected: true, hidden: true }, ""),
        MORE.map((k) => h("option", { value: k }, t(`f.${k}`))))));
  }
  return out;
}

/**
 * Starts editing field `k` of the open card in the chip row and focuses its input.
 * @param {string} k
 * @returns {void}
 */
function editField(k) {
  if (!k) return;
  state.edit = k;
  render();
  document.querySelector(`#drawer .chips [name="${k}"]`)?.focus();
}

/**
 * Returns the input chip for field `k`: a number for priority, a date for due, text otherwise, filled with the current value.
 * @param {string} k
 * @returns {HTMLElement}
 */
function editor(k) {
  const d = state.d;
  const done = (v) => {
    state.edit = null;
    const val = v === "" ? null : k === "priority" ? Number(v) : v;
    if ((d[k] ?? null) === val) render();
    else save(k, val);
  };
  const input = h("input", {
    name: k, value: d[k] ?? "", "aria-label": t(`f.${k}`), type: k === "priority" ? "number" : k === "due" ? "date" : "text", min: k === "priority" ? "1" : null,
    onkeydown: (e) => {
      if (e.key === "Enter") done(e.target.value.trim());
      else if (e.key === "Escape") { e.stopPropagation(); state.edit = null; render(); }
    },
    onchange: k === "due" ? (e) => done(e.target.value) : null,
    onblur: () => setTimeout(() => state?.edit === k && (state.edit = null, render()), 150),
  });
  return h("span.chip.edit", {}, h("span", {}, t(`f.${k}`)), input);
}

/**
 * Writes field `k` of the open card with the card's etag.
 * @param {string} k
 * @param {any} v
 * @returns {Promise<boolean>}
 */
function save(k, v) {
  return write([{ op: "set", changes: { [k]: v }, etag: state.d.etag }]);
}

/**
 * Returns whether `by` is the person rather than an agent.
 * @param {string} by
 * @returns {boolean}
 */
function isPerson(by) {
  return PEOPLE.includes(by) || String(by).startsWith("user:");
}

/**
 * Returns the avatar of whoever wrote something: the person's own for `human` and `user`, else the agent's.
 * @param {string} by
 * @returns {HTMLElement}
 */
function face(by) {
  return isPerson(by) ? avatar(null) : avatar(by);
}

/**
 * Returns the display name of a writer: "You" for the person, else the agent's name without `agent:`.
 * @param {string} by
 * @returns {string}
 */
function who(by) {
  return isPerson(by) ? t("drawer.you") : String(by).replace(/^agent:/, "");
}

/**
 * Renders the Conversation tab, which opens at the top: the description as the first post, then messages and history in time order with a line per day (the newest 40 items, "Show N earlier" for the rest), a "Jump to the end" pill with the count of items new since the card was opened while the end is out of view, and the message box with the quoted text, if any.
 * @returns {HTMLElement}
 */
function conversation() {
  const items = timeline();
  if (state.seen == null) state.seen = items.length;
  const shown = state.all ? items : items.slice(-SHOWN);
  const req = state.ro ? null : openRequest();
  const fmt = new Intl.DateTimeFormat(document.documentElement.lang || undefined, { day: "numeric", month: "long" });
  const list = [];
  let day = "";
  for (const it of shown) {
    const dd = fmt.format(it.at);
    if (dd !== day) list.push(h("div.day", {}, (day = dd)));
    list.push(it.msg ? bubble(it.msg, req) : line(it.ev));
  }
  const fresh = items.length - state.seen;
  const jump = h("button.jump", { onclick: () => { db.scrollTop = db.scrollHeight; } }, "↓ ", t("drawer.jump"), fresh > 0 ? h("span", {}, ` · ${t("drawer.new", { n: fresh })}`) : null);
  const st = state;
  const db = h("div.db.conv", { role: "tabpanel", onscroll: () => {
    const end = db.scrollHeight - db.scrollTop - db.clientHeight < 60;
    jump.classList.toggle("on", !end);
    if (end) st.seen = items.length;
  } },
  opening(),
  items.length > shown.length ? h("button.more", { onclick: () => { state.all = true; render(); } }, t("drawer.older", { n: items.length - shown.length })) : null,
  list, jump, state.ro ? null : composer());
  requestAnimationFrame(() => db.dispatchEvent(new Event("scroll")));
  return db;
}

/**
 * Returns the conversation items of the open card in time order, each with its time in milliseconds (`at`): one per message (with its answer) and one per history event other than the card's creation and the messages and answers themselves.
 * @returns {{at: number, msg?: object, ev?: object}[]}
 */
function timeline() {
  const d = state.d;
  const skip = new Set(["create", "message", "reply"]);
  const out = (d.messages || []).map((m) => ({ at: Date.parse(m.ts), msg: m }));
  for (const e of d.events || []) if (!skip.has(e.kind)) out.push({ at: Date.parse(e.ts), ev: e });
  return out.sort((a, b) => a.at - b.at);
}

/**
 * Returns the first post of the conversation: who created the card and when, the Description mark, the card text (cut to a few lines with "See all" when longer) and its checklist with progress; a card with neither says it has no description.
 * @returns {HTMLElement}
 */
function opening() {
  const d = state.d;
  const created = (d.events || []).find((e) => e.kind === "create");
  const items = checklist(d.md || "");
  const text = renderMd(d.md || "", true);
  const body = h("div.optext", { class: state.full ? "full" : "" }, text);
  const more = h("button.see", { onclick: () => { state.full = !state.full; render(); } }, state.full ? t("drawer.see_less") : t("drawer.see_all"));
  if (!state.full) requestAnimationFrame(() => { if (body.scrollHeight <= body.clientHeight + 2) more.remove(); });
  const done = items.filter((x) => x.done).length;
  return h("div.op", {},
    h("div.m", {}, created ? face(created.by) : null, created ? h("b", {}, who(created.by)) : null, created ? t("drawer.created", { when: ago(created.ts) }) : null, h("span.pin", {}, t("drawer.description"))),
    text.childElementCount ? [body, more] : items.length ? null : h("p.muted", {}, t("drawer.no_description")),
    items.length ? h("div.opcl", {}, h("div.sh", {}, t("f.checklist"), h("span", {}, t("drawer.of", { done, total: items.length }))),
      h("ul.cl", {}, items.map((x, i) => h("li", { class: x.done ? "d" : "" },
        h("button", { role: "checkbox", "aria-checked": String(x.done), disabled: state.ro || null, onclick: () => write([{ op: "check", item: i + 1, done: !x.done, etag: d.etag }]) }, h("span.bx", { class: x.done ? "on" : "" }), h("span", {}, x.text)))))) : null);
}

/**
 * Returns the open request to the person, if any and not set aside with "Not now" in this browser session.
 * @returns {object|undefined}
 */
function openRequest() {
  const tg = target(state.board, state.d);
  return (state.d.messages || []).find((m) => m.to === "user" && !m.reply && !sessionStorage.getItem(`notnow:${tg.board}:${tg.card}:${m.n}`));
}

/**
 * Returns a message as a bubble with its writer's avatar, the time, a mark when it asks the person something, its text as markdown, Reply and Quote buttons, and its thread under it (see `thread`); the message that is `req` carries the answer box, and the message being replied to carries a reply box.
 * @param {object} m message (n, by, to, text, ts, reply, replies)
 * @param {object|null} req the open request to the person, if any
 * @returns {HTMLElement}
 */
function bubble(m, req) {
  const asks = m.to === "user" && !m.reply;
  const canReply = !state.ro && req?.n !== m.n;
  return h("div.msg", { class: `${isPerson(m.by) ? "me" : ""} ${asks ? "ask" : ""}`, dataset: { n: m.n } },
    face(m.by),
    h("div.bub", {},
      h("div.m", {}, h("b", {}, who(m.by)), ` · ${ago(m.ts)}`, asks ? h("span.tag", {}, t("drawer.asks_you")) : null,
        canReply ? h("button.rq", { onclick: () => { state.replying = m.n; render(); document.getElementById("reply-box")?.focus(); } }, t("drawer.reply")) : null,
        state.ro ? null : h("button.q", { title: t("drawer.quote"), onclick: () => quote(m) }, t("drawer.quote"))),
      renderMd(m.text || "", false),
      thread(m),
      req?.n === m.n ? answerBox(req) : state.replying === m.n && canReply ? replyBox(m) : null));
}

/**
 * Returns the thread of message `m`: every answer in order with its writer's avatar, time and markdown text; a thread of more than two answers starts folded as one line with the avatars of who answered, "N replies" and the time of the last one, and opens on click (it stays open while the card is open).
 * @param {object} m message with `replies` (or only `reply`)
 * @returns {HTMLElement|null}
 */
function thread(m) {
  const list = m.replies || (m.reply ? [m.reply] : []);
  if (!list.length) return null;
  if (list.length > 2 && !state.threads.has(m.n)) {
    const people = [...new Set(list.map((r) => r.by))].slice(0, 3);
    return h("button.tlink", { onclick: () => { state.threads.add(m.n); render(); } },
      h("span.avs", {}, people.map(face)), t("drawer.replies", { n: list.length }), h("span", {}, ` · ${t("drawer.last", { when: ago(list[list.length - 1].ts) })}`));
  }
  return h("div.thr", {}, list.map((r) => h("div.rep", {}, face(r.by), h("div", {}, h("div.m", {}, h("b", {}, who(r.by)), ` · ${ago(r.ts)}`), renderMd(r.text || "", false)))));
}

/**
 * Returns the reply box of message `m`: a text area, Cancel and Reply; Reply adds the text to the message's thread.
 * @param {object} m
 * @returns {HTMLElement}
 */
function replyBox(m) {
  const area = h("textarea", { id: "reply-box", "aria-label": t("drawer.reply"), placeholder: t("drawer.reply_hint", { who: who(m.by) }) });
  const send = async () => {
    const text = area.value.trim();
    if (!text) return toast(t("req.empty"));
    state.replying = null;
    state.threads.add(m.n);
    if (!(await write([{ op: "reply", n: m.n, text }]))) state.replying = m.n;
  };
  return h("div.qa", {}, area, h("div.acts", {},
    h("button.btn.g", { onclick: () => { state.replying = null; render(); } }, t("drawer.cancel")),
    h("button.btn#send-reply", { onclick: send }, t("drawer.reply"))));
}

/**
 * Returns a history event as one short line: the writer's avatar, what changed, and the time.
 * @param {object} e
 * @returns {HTMLElement}
 */
function line(e) {
  return h("div.ev", {}, face(e.by), h("span", {}, h("b", {}, who(e.by)), " ", describe(e)), h("time", { datetime: e.ts, title: e.ts }, ago(e.ts)));
}

/**
 * Sets the quote of the message box to the first 200 characters of message `m` and focuses the box.
 * @param {object} m
 * @returns {void}
 */
function quote(m) {
  state.quote = { by: who(m.by), text: String(m.text || "").replace(/\s+/g, " ").slice(0, 200) };
  render();
  document.getElementById("compose")?.focus();
}

/**
 * Returns the message box to the agents: the quote being answered (removable), a text area and Send; the message starts with the quote as a markdown quote.
 * @returns {HTMLElement}
 */
function composer() {
  const area = h("textarea", { id: "compose", "aria-label": t("ask.title"), placeholder: t("ask.placeholder") });
  const send = async () => {
    const text = area.value.trim();
    if (!text) return toast(t("ask.empty"));
    const q = state.quote;
    if (await write([{ op: "message", text: q ? `> **${q.by}**: ${q.text}\n\n${text}` : text }])) {
      state.quote = null;
      toast(t("toast.sent"));
    }
  };
  return h("div.compose", {},
    state.quote ? h("div.quote", {}, h("blockquote", {}, h("b", {}, state.quote.by), `: ${state.quote.text}`),
      h("button.ib", { "aria-label": t("drawer.unquote"), title: t("drawer.unquote"), onclick: () => { state.quote = null; render(); } }, icon("x"))) : null,
    area, h("div.acts", {}, h("button.btn", { onclick: send }, t("ask.send"))));
}

/**
 * Returns the answer box of a request: a text area that also takes pasted or dropped files, a file picker, "Not now" and "Send answer"; files upload first and the answer lists their names.
 * @param {object} req open message to the person
 * @returns {HTMLElement}
 */
function answerBox(req) {
  const files = [];
  const list = h("span.files-in");
  const addFiles = (fl) => {
    files.push(...fl);
    list.textContent = files.length ? t("reply.attached", { names: files.map((f) => f.name || t("reply.pasted")).join(", ") }) : "";
  };
  const area = h("textarea", { id: "answer", "aria-label": t("req.placeholder"), placeholder: t("drawer.answer_hint", { agent: who(req.by) }),
    onpaste: (e) => e.clipboardData.files.length && (e.preventDefault(), addFiles([...e.clipboardData.files])) });
  const pick = h("input", { type: "file", multiple: true, hidden: true, onchange: (e) => addFiles([...e.target.files]) });
  const box = h("div.qa", {
    ondragover: (e) => { e.preventDefault(); box.classList.add("drop"); },
    ondragleave: () => box.classList.remove("drop"),
    ondrop: (e) => { e.preventDefault(); box.classList.remove("drop"); addFiles([...e.dataTransfer.files]); },
  },
  area,
  h("div.acts", {}, list, pick,
    h("button.btn.g", { onclick: () => pick.click() }, icon("clip"), t("files.pick_short")),
    h("button.btn.g", { onclick: () => { const tg = target(state.board, state.d); sessionStorage.setItem(`notnow:${tg.board}:${tg.card}:${req.n}`, "1"); render(); } }, t("req.not_now")),
    h("button.btn#send-answer", { onclick: () => send() }, t("req.send"))));
  const send = async () => {
    let text = area.value.trim();
    if (!text && !files.length) return toast(t("req.empty"));
    const tg = target(state.board, state.d);
    const names = [];
    for (const f of files) {
      try {
        names.push((await upload(tg.board, tg.card, f)).name);
      } catch (e) {
        return toast(t("toast.fail", { err: e.body?.error || e.status }));
      }
    }
    if (names.length) text = `${text}${text ? "\n\n" : ""}${t("reply.files", { names: names.join(", ") })}`;
    if (await write([{ op: "reply", n: req.n, text }])) toast(t("toast.answered"));
  };
  return box;
}

/**
 * Renders the Files tab: previews of every attachment with a remove button, plus a drop zone and picker that upload to the card.
 * @returns {HTMLElement[]}
 */
function files() {
  const d = state.d;
  const tg = target(state.board, d);
  const url = (n) => `/api/b/${encodeURIComponent(tg.board)}/cards/${encodeURIComponent(tg.card)}/files/${encodeURIComponent(n)}`;
  const up = async (fl) => {
    for (const f of fl) {
      try {
        await upload(tg.board, tg.card, f);
      } catch (e) {
        return toast(t("toast.fail", { err: e.body?.error || e.status }));
      }
    }
    state.o.onChanged();
  };
  const pick = h("input", { type: "file", multiple: true, hidden: true, onchange: (e) => up([...e.target.files]) });
  const grid = h("div.files", {}, (d.files || []).map((f) => h("div.file", {},
    h("a", { href: url(f.name), target: "_blank", rel: "noopener", style: "color:inherit;text-decoration:none" },
      IMG.test(f.name) ? h("div.pv", { style: `background-image:url("${url(f.name)}")` }) : h("div.pv", {}, (f.name.split(".").pop() || "").toUpperCase().slice(0, 4)),
      h("div.nm", {}, f.name, h("small", {}, `${size(f.size)} · ${f.mode === "link" ? t("file.link") : f.by || ""}`))),
    state.ro ? null : h("button.rm", { "aria-label": t("file.remove_aria", { name: f.name }), onclick: async () => (await confirmDialog(t("file.remove"), t("confirm.remove", { name: f.name }), t("file.remove"))) && write([{ op: "detach", name: f.name }]) }, icon("x")))));
  const zone = state.ro ? null : h("div.qa", {
    style: "text-align:center;background:none",
    ondragover: (e) => { e.preventDefault(); zone.classList.add("drop"); },
    ondragleave: () => zone.classList.remove("drop"),
    ondrop: (e) => { e.preventDefault(); zone.classList.remove("drop"); up([...e.dataTransfer.files]); },
  }, t("files.drop"), " ", h("button.a", { style: "color:var(--focus);font-weight:500", onclick: () => pick.click() }, t("files.pick")), pick);
  return [h("div.sec", {}, (d.files || []).length ? grid : h("p.muted", {}, t("drawer.no_files"))), zone];
}

/**
 * Describes one history event in words.
 * @param {object} e event as stored (ts, by, kind, then its own keys)
 * @returns {string}
 */
function describe(e) {
  const ch = e.changes || {};
  switch (e.kind) {
    case "claim": return e.forced_from ? t("ev.claim_forced", { agent: e.agent, from: e.forced_from, until: String(e.until || "").slice(11, 16) }) : t("ev.claim", { agent: e.agent, until: String(e.until || "").slice(11, 16) });
    case "release": return e.forced_from ? t("ev.release_forced", { agent: e.agent }) : t("ev.release", { agent: e.agent });
    case "attach": return t("ev.attach", { name: e.name });
    case "detach": return t("ev.detach", { name: e.name });
    case "note": return e.note || "";
    default: {
      if ("status" in ch) return t("ev.moved", { col: t(`col.${ch.status[1]}`) });
      const keys = Object.keys(ch);
      return [keys.length ? t("ev.updated", { fields: keys.map((k) => t(`f.${k}`)).join(", ") }) : "", e.note || ""].filter(Boolean).join(" · ");
    }
  }
}

/**
 * Returns the checklist items of a card text (`- [ ]` and `- [x]` lines), in order.
 * @param {string} md
 * @returns {{text: string, done: boolean}[]}
 */
function checklist(md) {
  return md.split(/\r?\n/).map((l) => /^\s*[-*] \[( |x|X)\] (.*)$/.exec(l)).filter(Boolean).map((m) => ({ done: m[1] !== " ", text: m[2] }));
}

const INLINE = /(\*\*[^*\n]+\*\*|`[^`\n]+`|\[[^\]\n]+\]\(https?:\/\/[^)\s]+\)|https?:\/\/[^\s)<]+|\*[^*\s][^*\n]*\*|_[^_\s][^_\n]*_)/g;

/**
 * Returns the inline markdown of one line as nodes: **bold**, *italic* or _italic_, `code`, [text](http link) and bare http links (opening in a new tab); everything else stays text, and nothing is parsed as HTML.
 * @param {string} s
 * @returns {(Node|string)[]}
 */
function inline(s) {
  const out = [];
  let at = 0;
  for (const m of s.matchAll(INLINE)) {
    if (m.index > at) out.push(s.slice(at, m.index));
    const x = m[0];
    const link = /^\[([^\]]+)\]\((.+)\)$/.exec(x);
    if (x.startsWith("**")) out.push(h("b", {}, x.slice(2, -2)));
    else if (x.startsWith("`")) out.push(h("code", {}, x.slice(1, -1)));
    else if (link) out.push(h("a", { href: link[2], target: "_blank", rel: "noopener" }, link[1]));
    else if (x.startsWith("http")) out.push(h("a", { href: x, target: "_blank", rel: "noopener" }, x));
    else out.push(h("i", {}, x.slice(1, -1)));
    at = m.index + x.length;
  }
  if (at < s.length) out.push(s.slice(at));
  return out;
}

/**
 * Renders markdown as plain elements: headings, bullet and numbered lists, `>` quotes, fenced code, paragraphs and the inline marks of `inline`; with `card` it leaves out the title line, the checklist (shown on its own) and headings with nothing under them. Nothing is parsed as HTML.
 * @param {string} md
 * @param {boolean} card
 * @returns {HTMLElement}
 */
function renderMd(md, card) {
  const out = h("div.md");
  let para = [];
  let code = null;
  let list = null;
  let quoteEl = null;
  const flush = () => {
    if (para.length) out.append(h("p", {}, inline(para.join(" "))));
    para = [];
    list = null;
    quoteEl = null;
  };
  md.split(/\r?\n/).forEach((l, i) => {
    if (code) {
      if (/^```/.test(l)) {
        out.append(h("pre", {}, code.join("\n")));
        code = null;
      } else code.push(l);
      return;
    }
    if (/^```/.test(l)) return (flush(), (code = []));
    if (card && (/^\s*[-*] \[( |x|X)\] /.test(l) || (i === 0 && /^# /.test(l)))) return flush();
    const hd = /^(#{1,6}) (.*)$/.exec(l);
    if (hd) return (flush(), out.append(h("h3", {}, inline(hd[2]))));
    const q = /^>\s?(.*)$/.exec(l);
    if (q) {
      if (!quoteEl) (flush(), out.append((quoteEl = h("blockquote"))));
      else quoteEl.append(h("br"));
      return quoteEl.append(...inline(q[1]));
    }
    const li = /^\s*(?:[-*]|(\d+)[.)]) (.*)$/.exec(l);
    if (li) {
      const tag = li[1] ? "ol" : "ul";
      if (!list || list.tagName.toLowerCase() !== tag) {
        const keep = list;
        flush();
        if (keep && keep.tagName.toLowerCase() === tag) list = keep;
        else out.append((list = h(tag)));
      }
      return list.append(h("li", {}, inline(li[2])));
    }
    if (!l.trim()) return flush();
    list = null;
    quoteEl = null;
    para.push(l.trim());
  });
  flush();
  if (code) out.append(h("pre", {}, code.join("\n")));
  if (card) for (const hd of [...out.querySelectorAll("h3")]) if (!hd.nextElementSibling || hd.nextElementSibling.tagName === "H3") hd.remove();
  return out;
}

/**
 * Returns a byte count in B, KB or MB.
 * @param {number} n
 * @returns {string}
 */
function size(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1048576) return `${Math.round(n / 1024)} KB`;
  return `${(n / 1048576).toFixed(1)} MB`;
}
