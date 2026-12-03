import { createBoard, get, setGroup } from "./api.js";
import { t } from "./i18n.js";
import { backgroundCss } from "./picker.js";
import { ago, h, modal, toast } from "./ui.js";

/**
 * Loads the home rows (`/api/boards`) and, for each regular board, its active claims (to count the agents working) and its background.
 * @returns {Promise<{rows: object[], claims: Object<string, number>, bgs: Object<string, object>}>}
 */
export async function loadHome() {
  const rows = await get("/api/boards");
  const claims = {};
  const bgs = {};
  await Promise.all(rows.filter((r) => r.kind === "board" && !r.archived && !r.error).map(async (r) => {
    const [cl, b] = await Promise.all([get(`/api/b/${encodeURIComponent(r.id)}/claims`).catch(() => []), get(`/api/b/${encodeURIComponent(r.id)}`).catch(() => null)]);
    claims[r.id] = new Set(cl.map((c) => c.agent)).size;
    bgs[r.id] = b?.board?.background;
  }));
  return { rows, claims, bgs };
}

/**
 * Renders the home: a greeting with what waits for the person and how many agents work (just the greeting, then the first-run panel, while there is no active board), the For you tile first, then the boards grouped by their first repository folder (named by its last folder name, or by the whole path when two groups share that name; "Other" without one), rollouts in their own group, and archived boards behind "Show archived (n)". Each tile shows its background, title, counts and badges (agents working, for you, read only).
 * @param {{rows: object[], claims: Object<string, number>, bgs: Object<string, object>}} d
 * @param {{showArchived: boolean, toggleArchived: () => void, open: (row: object) => void, changed: () => void}} o
 * @returns {HTMLElement}
 */
export function renderHome(d, o) {
  const user = d.rows.find((r) => r.kind === "user");
  const boards = d.rows.filter((r) => r.kind !== "user");
  const visible = boards.filter((r) => o.showArchived || !r.archived);
  const working = Object.values(d.claims).reduce((a, b) => a + b, 0);
  const busy = Object.values(d.claims).filter(Boolean).length;
  const hour = new Date().getHours();
  const groups = new Map();
  for (const r of visible) {
    const g = r.kind === "rollout" ? t("home.rollouts") : r.group_label || t("home.other");
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g).push(r);
  }
  const keys = [...groups.keys()].sort((a, b) => (a === t("home.rollouts")) - (b === t("home.rollouts")) || (a === t("home.other")) - (b === t("home.other")) || a.localeCompare(b));
  const last = (g) => g.split(/[\\/]/).filter(Boolean).pop() || g;
  const name = (g) => (keys.filter((k) => last(k) === last(g)).length > 1 ? g : last(g));
  const archived = boards.filter((r) => r.archived).length;
  const first = !boards.some((r) => r.kind === "board" && !r.archived);
  return h("section.home", { id: "home" },
    h("div.hero", {}, h("h2", {}, t(hour < 12 ? "home.morning" : hour < 18 ? "home.afternoon" : "home.evening")),
      first ? h("p", {}, " ") : h("p", {}, t("home.summary", { waiting: user?.cards || 0, agents: working, boards: busy }))),
    first ? welcome(o) : null,
    h("div.tiles", {}, tile({ id: "user", kind: "user", title: t("home.for_you"), cards: user?.cards || 0, requests_open: user?.requests_open || 0 }, d, o)),
    keys.map((g) => [h("div.grp", { title: g }, name(g)), h("div.tiles", {}, groups.get(g).map((r) => tile(r, d, { ...o, regroup: (row) => regroup(row, keys.filter((k) => k !== t("home.rollouts") && k !== t("home.other")), o.changed) })))]),
    archived ? h("button.showarch", { onclick: o.toggleArchived }, o.showArchived ? t("home.hide_archived") : t("home.show_archived", { n: archived })) : null);
}

/**
 * Returns a board id made from a title: accents dropped, lowercase, every run of other characters turned into `-`, at most 40 characters; `board` when nothing is left.
 * @param {string} title
 * @returns {string}
 */
export function slug(title) {
  const s = title.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 40).replace(/-+$/, "");
  return s || "board";
}

/**
 * Renders the first-run panel shown while there is no active board: how to connect an agent (the Claude Code plugin commands and this server's MCP address, each with a copy button), a form that creates a board from its title and opens it, and the sentence to ask an agent instead.
 * @param {{open: (row: object) => void}} o home actions
 * @returns {HTMLElement}
 */
function welcome(o) {
  const line = (label, text) => h("div.wl-line", {}, h("small", {}, label), h("code", {}, text),
    h("button.wl-copy", { type: "button", onclick: () => { navigator.clipboard?.writeText(text); toast(t("welcome.copied")); } }, t("welcome.copy")));
  const input = h("input", { name: "title", placeholder: t("welcome.board_ph"), "aria-label": t("welcome.board_label"), autocomplete: "off" });
  const form = h("form.wl-form", {
    onsubmit: async (e) => {
      e.preventDefault();
      const title = input.value.trim();
      if (!title) return input.focus();
      const id = slug(title);
      try {
        await createBoard(id, title);
        o.open({ id, kind: "board" });
      } catch (err) {
        toast(err?.body?.error || t("welcome.failed"));
      }
    },
  }, input, h("button.btn", { type: "submit" }, t("welcome.create")));
  return h("section.welcome", { "aria-label": t("welcome.title") },
    h("h3", {}, t("welcome.title")), h("p", {}, t("welcome.intro")),
    h("h4", {}, "1 · ", t("welcome.connect")),
    line("Claude Code", "/plugin marketplace add mindtec-victorf/anyboard"),
    line("", "/plugin install devboard@devboard"),
    line(t("welcome.mcp"), `${location.origin}/mcp`),
    h("h4", {}, "2 · ", t("welcome.create_title")), form,
    h("p.wl-hint", {}, t("welcome.ask")));
}

/**
 * Asks for the home group of a board in a dialog (a name field suggesting the groups in use, Save, Automatic to group it by its repository folder again, Cancel) and saves the answer; `changed` runs after a save.
 * @param {object} r home row of the board
 * @param {string[]} names groups in use
 * @param {() => void} changed reloads the home
 * @returns {Promise<void>}
 */
async function regroup(r, names, changed) {
  let done = () => {};
  const input = h("input", { value: r.group_label || "", list: "grp-names", "aria-label": t("group.name"), autocomplete: "off", onkeydown: (e) => e.key === "Enter" && done(input.value.trim()) });
  const v = await modal((close) => (done = close) && h("div.dialog.group", { role: "dialog", "aria-modal": "true", "aria-label": t("group.title", { board: r.title || r.id }) },
    h("h3", {}, t("group.title", { board: r.title || r.id })), h("p.muted", {}, t("group.body")), input,
    h("datalist", { id: "grp-names" }, names.map((n) => h("option", { value: n }))),
    h("div.acts", {}, h("button.btn.g", { type: "button", onclick: () => close(null) }, t("ui.cancel")), h("button.btn.g", { type: "button", onclick: () => close("") }, t("group.auto")), h("button.btn", { type: "button", onclick: () => close(input.value.trim()) }, t("ui.save")))));
  if (v === null) return;
  try {
    await setGroup(r.id, v || null);
    changed();
  } catch (e) {
    toast(e?.body?.error || String(e));
  }
}

/**
 * Renders one board tile; a right click on a regular board's tile asks for its home group (`o.regroup`).
 * @param {object} r home row
 * @param {object} d home data
 * @param {object} o home actions
 * @returns {HTMLElement}
 */
function tile(r, d, o) {
  const fy = r.kind === "user";
  let tag = null;
  if (fy) tag = r.cards ? t("home.waiting", { n: r.cards }) : null;
  else if (r.kind === "rollout") tag = t("home.read_only");
  else if (d.claims[r.id]) tag = t("home.agents", { n: d.claims[r.id] });
  else if (r.requests_open) tag = t("home.for_you_n", { n: r.requests_open });
  const sub = fy ? t("home.fy_sub") : [t("home.n_cards", { n: r.cards ?? 0 }), r.counts?.doing ? t("home.doing", { n: r.counts.doing }) : null, r.updated ? t("home.updated", { when: ago(r.updated) }) : null].filter(Boolean).join(" · ");
  const el = h("button.tile", { class: [fy ? "fy" : "", r.archived ? "arch" : ""].join(" "), dataset: { board: r.id }, style: fy ? null : `background-image:${backgroundCss(d.bgs[r.id], r.id, 600)}`, onclick: () => o.open(r),
    oncontextmenu: r.kind === "board" && o.regroup ? (e) => { e.preventDefault(); o.regroup(r); } : null },
    tag ? h("span.tag", {}, tag) : null, h("div.in", {}, h("b", {}, r.title || r.id), h("small", {}, sub)));
  return el;
}
