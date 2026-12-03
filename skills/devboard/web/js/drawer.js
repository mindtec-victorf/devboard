import { moveCard } from "./actions.js";
import { get, ops, sendToAgent, upload } from "./api.js";
import { COLUMNS } from "./board.js";
import { t } from "./i18n.js";
import { agentIcon, ago, confirmDialog, forLabel, h, icon, prioLabel, statusOf, toast } from "./ui.js";

const IMG = /\.(png|jpe?g|gif|webp|svg|avif)$/i;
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
 * Opens (or refreshes) the drawer for a card of a board, on tab `tab` (default General, kept when the same card refreshes).
 * @param {string} board board id as routed (`user` for For you)
 * @param {string} card card id as shown on that board
 * @param {{onClose: () => void, onChanged: () => void, readonly: boolean, tab?: string, compose?: boolean}} o
 * @returns {Promise<void>}
 */
export async function openDrawer(board, card, o) {
  const same = state && state.board === board && state.card === card;
  const d = await get(`/api/b/${encodeURIComponent(board)}/cards/${encodeURIComponent(card)}?events=0`);
  state = { board, card, d, o, ro: o.readonly, tab: o.tab || (same ? state.tab : "general"), all: same ? state.all : false, editing: same ? state.editing : false };
  render();
  const el = document.getElementById("drawer");
  el.classList.add("on");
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
 * Renders the drawer for the current state.
 * @returns {void}
 */
function render() {
  const { d } = state;
  const el = document.getElementById("drawer");
  const st = statusOf(d);
  const col = h("select.dd", { "aria-label": t("drawer.column"), disabled: state.ro || null, onchange: (e) => moveTo(e.target.value) },
    COLUMNS.map((c) => h("option", { value: c, selected: c === d.column || null }, t(`col.${c}`))));
  const tabs = [["general", t("tab.general"), null], ["messages", t("tab.messages"), (d.messages || []).length || null], ["files", t("tab.files"), (d.files || []).length || null], ["history", t("tab.history"), null]];
  el.replaceChildren(
    h("div.dh", {},
      h("div.dtop", {}, `#${d.source_id || d.id}`, d.source_title ? ` · ${d.source_title}` : "", h("span.st", { class: st.cls, style: "margin-left:8px" }, st.text),
        h("span.r", {}, col,
          state.ro ? null : h("button.ib#to-agent", { "aria-label": t("agent.send"), title: t("agent.send"), onclick: toAgent }, icon("bot")),
          h("button.ib", { "aria-label": t("drawer.expand"), onclick: () => el.classList.toggle("wide") }, icon("exp")),
          h("button.ib#drawer-close", { "aria-label": t("drawer.close"), onclick: () => state.o.onClose() }, icon("x")))),
      h("h1", {}, d.title),
      h("div.tabs", { role: "tablist" }, tabs.map(([k, label, n]) =>
        h("button", { role: "tab", "aria-selected": String(k === state.tab), class: k === state.tab ? "on" : "", dataset: { tab: k }, onclick: () => { state.tab = k; render(); } }, label, n ? h("span.k", {}, n) : null)))),
    h("div.db", { role: "tabpanel" }, { general, messages, files, history }[state.tab]()));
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
 * Renders the General tab: the open request first (answer with text and files picked, pasted or dropped; "Not now" hides it for this session), then the fields (Edit turns them into inputs), next and situation, the checklist and the card text.
 * @returns {HTMLElement[]}
 */
function general() {
  const d = state.d;
  const out = [];
  const req = openRequest();
  if (req) out.push(h("div.sec", {}, answerBox(req)));
  out.push(fieldsSection());
  if (d.next || d.situation) out.push(h("div.sec", {}, h("div.sh", {}, t("f.next")), h("div.md", {}, d.next || "", d.situation ? h("div.muted", {}, t("drawer.now", { text: d.situation })) : null)));
  const items = checklist(d.md || "");
  if (items.length) {
    const done = items.filter((x) => x.done).length;
    out.push(h("div.sec", {}, h("div.sh", {}, t("f.checklist"), h("span.a", {}, t("drawer.of", { done, total: items.length }))),
      h("ul.cl", {}, items.map((x, i) => h("li", { class: x.done ? "d" : "" },
        h("button", { role: "checkbox", "aria-checked": String(x.done), disabled: state.ro || null, onclick: () => write([{ op: "check", item: i + 1, done: !x.done, etag: d.etag }]) }, h("span.bx", { class: x.done ? "on" : "" }), h("span", {}, x.text)))))));
  }
  const text = renderMd(d.md || "");
  if (text.childElementCount) out.push(h("div.sec", {}, h("div.sh", {}, t("drawer.text")), text));
  return out;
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
  const area = h("textarea", { id: "answer", "aria-label": t("req.placeholder"), placeholder: t("drawer.answer_hint", { agent: req.by }),
    onpaste: (e) => e.clipboardData.files.length && (e.preventDefault(), addFiles([...e.clipboardData.files])) });
  const pick = h("input", { type: "file", multiple: true, hidden: true, onchange: (e) => addFiles([...e.target.files]) });
  const box = h("div.qa", {
    ondragover: (e) => { e.preventDefault(); box.classList.add("drop"); },
    ondragleave: () => box.classList.remove("drop"),
    ondrop: (e) => { e.preventDefault(); box.classList.remove("drop"); addFiles([...e.dataTransfer.files]); },
  },
  h("div.m", {}, t("drawer.asked", { agent: req.by, when: ago(req.ts) })), req.text, area,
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
 * Renders the Fields section; "Edit" swaps the values for inputs and "Save" writes the changed ones with the card's etag.
 * @returns {HTMLElement}
 */
function fieldsSection() {
  const d = state.d;
  const editing = state.editing;
  const claim = d.claimed_by ? h("span", {}, agentIcon(d.claimed_by.agent), " ", d.claimed_by.agent, d.claimed_by.until ? ` · ${t("drawer.until", { time: String(d.claimed_by.until).slice(11, 16) })}` : "") : "—";
  const view = (k) => ({ priority: d.priority ? prioLabel(d.priority) : "—", due: d.due || "—", estimate: d.estimate || "—", spent: d.spent || "—", assignee: forLabel(d.assignee) || "—", blocked: d.blocked || "—", waiting: d.waiting || "—" })[k];
  const input = (k) => k === "assignee"
    ? h("select", { name: k }, [["", t("assign.none")], ["user", t("assign.user")], ["agent", t("assign.agent")]].map(([v, l]) => h("option", { value: v, selected: (d.assignee || "") === v || null }, l)), d.assignee && !["user", "agent"].includes(d.assignee) ? h("option", { value: d.assignee, selected: true }, forLabel(d.assignee)) : null)
    : h("input", { name: k, value: d[k] ?? "", type: k === "priority" ? "number" : k === "due" ? "date" : "text", min: k === "priority" ? "1" : null });
  const f = (k, ic, label) => h("div.f", {}, h("div.l", {}, icon(ic), label), editing && !state.ro ? input(k) : view(k));
  const grid = h("div.grid", {},
    h("div.f", {}, h("div.l", {}, icon("bot"), t("f.held_by")), claim),
    f("assignee", "user", t("f.for")), f("priority", "flag", t("f.priority")), f("due", "cal", t("f.due")), f("estimate", "lock", t("f.estimate")), f("spent", "play", t("f.spent")),
    editing || d.blocked ? f("blocked", "flag", t("f.blocked")) : null, editing || d.waiting ? f("waiting", "lock", t("f.waiting")) : null,
    editing ? f("next", "play", t("f.next")) : null, editing ? f("situation", "check", t("f.situation")) : null);
  const save = async () => {
    const changes = {};
    for (const el of grid.querySelectorAll("[name]")) {
      const k = el.name;
      let v = el.value.trim();
      v = v === "" ? null : k === "priority" ? Number(v) : v;
      if ((d[k] ?? null) !== v) changes[k] = v;
    }
    state.editing = false;
    if (Object.keys(changes).length) await write([{ op: "set", changes, etag: d.etag }]);
    else render();
  };
  const act = state.ro ? null : editing
    ? h("span", { style: "margin-left:auto;display:flex;gap:6px" }, h("button.a", { onclick: () => { state.editing = false; render(); } }, t("ui.cancel")), h("button.btn", { onclick: save }, t("ui.save")))
    : h("button.a", { onclick: () => { state.editing = true; render(); } }, t("ui.edit"));
  return h("div.sec", {}, h("div.sh", {}, t("drawer.fields"), act), grid);
}

/**
 * Renders the Messages tab: every message with its answer, and a box to write to the agents.
 * @returns {HTMLElement[]}
 */
function messages() {
  const ms = state.d.messages || [];
  const area = h("textarea", { id: "compose", "aria-label": t("ask.title"), placeholder: t("ask.placeholder") });
  const send = async () => {
    const text = area.value.trim();
    if (!text) return toast(t("ask.empty"));
    if (await write([{ op: "message", text }])) toast(t("toast.sent"));
  };
  return [
    ms.length ? h("div.sec", {}, ms.map((m) => h("div.msg", {}, h("div.m", {}, `#${m.n} · ${m.by} → ${m.to === "user" ? t("for.you") : t("for.agent")} · ${ago(m.ts)}`), m.text,
      m.reply ? h("div.rep", {}, h("div.m", {}, `${m.reply.by} · ${ago(m.reply.ts)}`), m.reply.text) : null))) : h("p.muted", {}, t("drawer.no_messages")),
    state.ro ? null : h("div.compose", {}, area, h("div.acts", {}, h("button.btn", { onclick: send }, t("ask.send")))),
  ];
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
 * Renders the History tab: the newest 5 events, then "Show all (N)" for the rest.
 * @returns {HTMLElement[]}
 */
function history() {
  const evs = [...(state.d.events || [])].reverse();
  const shown = state.all ? evs : evs.slice(0, 5);
  return [
    evs.length ? shown.map((e) => h("div.ev", {}, h("time", { datetime: e.ts, title: e.ts }, ago(e.ts)), h("span", {}, h("b", {}, e.by), " ", describe(e)))) : h("p.muted", {}, t("tl.empty")),
    !state.all && evs.length > 5 ? h("button.more", { onclick: () => { state.all = true; render(); } }, t("history.all", { n: evs.length })) : null,
  ];
}

/**
 * Describes one history event in words.
 * @param {object} e event as stored (ts, by, kind, then its own keys)
 * @returns {string}
 */
function describe(e) {
  const ch = e.changes || {};
  switch (e.kind) {
    case "create": return t("ev.create");
    case "message": return t(e.to === "user" ? "ev.request" : "ev.message", { text: e.text });
    case "reply": return t("ev.answered", { text: e.text });
    case "claim": return e.forced_from ? t("ev.claim_forced", { agent: e.agent, from: e.forced_from, until: String(e.until || "").slice(11, 16) }) : t("ev.claim", { agent: e.agent, until: String(e.until || "").slice(11, 16) });
    case "release": return e.forced_from ? t("ev.release_forced", { agent: e.agent }) : t("ev.release", { agent: e.agent });
    case "attach": return t("ev.attach", { name: e.name });
    case "detach": return t("ev.detach", { name: e.name });
    case "note": return e.note || "";
    default: {
      if ("status" in ch) return t("ev.moved", { col: t(`col.${ch.status[1]}`) });
      const keys = Object.keys(ch);
      return [keys.length ? t("ev.updated", { fields: keys.join(", ") }) : "", e.note || ""].filter(Boolean).join(" · ");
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

/**
 * Renders a card text as plain elements (headings, list items, code blocks, paragraphs), leaving out the title line, the checklist (shown elsewhere) and headings with nothing under them; nothing is parsed as HTML.
 * @param {string} md
 * @returns {HTMLElement}
 */
function renderMd(md) {
  const out = h("div.md");
  let para = [];
  let code = null;
  const flush = () => {
    if (para.length) out.append(h("p", {}, para.join(" ")));
    para = [];
  };
  const lines = md.split(/\r?\n/);
  lines.forEach((l, i) => {
    if (code) {
      if (/^```/.test(l)) {
        out.append(h("pre", {}, code.join("\n")));
        code = null;
      } else code.push(l);
      return;
    }
    if (/^```/.test(l)) return (flush(), (code = []));
    if (/^\s*[-*] \[( |x|X)\] /.test(l) || (i === 0 && /^# /.test(l))) return flush();
    const hd = /^(#{1,6}) (.*)$/.exec(l);
    if (hd) return (flush(), out.append(h("h3", {}, hd[2])));
    const li = /^\s*[-*] (.*)$/.exec(l);
    if (li) return (flush(), out.append(h("div", {}, "• ", li[1])));
    if (!l.trim()) return flush();
    para.push(l.trim());
  });
  flush();
  if (code) out.append(h("pre", {}, code.join("\n")));
  for (const hd of [...out.querySelectorAll("h3")]) if (!hd.nextElementSibling || hd.nextElementSibling.tagName === "H3") hd.remove();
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
