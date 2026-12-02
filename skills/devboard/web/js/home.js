import { get } from "./api.js";
import { t } from "./i18n.js";
import { backgroundCss } from "./picker.js";
import { ago, h } from "./ui.js";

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
 * Renders the home: a greeting with what waits for the person and how many agents work, the For you tile first, then the boards grouped by their first repository folder (named by its last folder name, or by the whole path when two groups share that name; "Other" without one), rollouts in their own group, and archived boards behind "Show archived (n)". Each tile shows its background, title, counts and badges (agents working, for you, read only).
 * @param {{rows: object[], claims: Object<string, number>, bgs: Object<string, object>}} d
 * @param {{showArchived: boolean, toggleArchived: () => void, open: (row: object, tile: HTMLElement) => void}} o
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
  return h("section.home", { id: "home" },
    h("div.hero", {}, h("h2", {}, t(hour < 12 ? "home.morning" : hour < 18 ? "home.afternoon" : "home.evening")),
      h("p", {}, t("home.summary", { waiting: user?.cards || 0, agents: working, boards: busy }))),
    h("div.tiles", {}, tile({ id: "user", kind: "user", title: t("home.for_you"), cards: user?.cards || 0, requests_open: user?.requests_open || 0 }, d, o)),
    keys.map((g) => [h("div.grp", { title: g }, name(g)), h("div.tiles", {}, groups.get(g).map((r) => tile(r, d, o)))]),
    archived ? h("button.showarch", { onclick: o.toggleArchived }, o.showArchived ? t("home.hide_archived") : t("home.show_archived", { n: archived })) : null);
}

/**
 * Renders one board tile.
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
  const el = h("button.tile", { class: [fy ? "fy" : "", r.archived ? "arch" : ""].join(" "), dataset: { board: r.id }, style: fy ? null : `background-image:${backgroundCss(d.bgs[r.id], r.id, 600)}`, onclick: () => o.open(r, el) },
    tag ? h("span.tag", {}, tag) : null, h("div.in", {}, h("b", {}, r.title || r.id), h("small", {}, sub)));
  return el;
}
