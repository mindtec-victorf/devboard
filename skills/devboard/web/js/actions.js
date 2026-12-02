import { ops } from "./api.js";
import { t } from "./i18n.js";
import { agentIcon, h, modal } from "./ui.js";

/**
 * Asks whether to deliver a card an agent holds: the agent with its icon, the card (number and title) and what delivering does (the card goes to Done and the agent's claim ends); resolves true for Deliver, false for Cancel, Esc or a click outside.
 * @param {string} agent the agent holding the card
 * @param {{id: string, title: string}} card card view from the conflict answer
 * @returns {Promise<boolean>}
 */
function askDeliver(agent, card) {
  return modal((close) =>
    h("div.dialog.deliver", { role: "dialog", "aria-modal": "true", "aria-label": t("deliver.title") },
      h("div.who-head", {}, h("span.badge", {}, agentIcon(agent)), h("div", {}, h("h3", {}, t("deliver.title")), h("div.muted", {}, t("deliver.body", { agent })))),
      h("div.mini", {}, h("span.num", {}, `#${card.id}`), h("span.tt1", {}, card.title)),
      h("p.muted", {}, t("deliver.what", { agent })),
      h("div.acts", {}, h("button.btn.g", { onclick: () => close(false) }, t("ui.cancel")), h("button.btn", { onclick: () => close(true) }, t("deliver.yes"))))).then((v) => v === true);
}

/**
 * Moves a card to a column (and rank, when given). When an agent holds the card and the move goes to Done, asks first (see `askDeliver`) and, on yes, sends the move again with `force`. Resolves with the server answer, or null when the person said no.
 * @param {string} board board id the move is sent to (`user` for For you)
 * @param {string} card card id on that board
 * @param {string} status target column
 * @param {number} [rank]
 * @returns {Promise<object|null>}
 * @throws {{status: number, body: any}} any other failure
 */
export async function moveCard(board, card, status, rank) {
  const op = { op: "move", card, status };
  if (rank !== undefined) op.rank = rank;
  try {
    return await ops(board, [op]);
  } catch (e) {
    const agent = e.status === 409 && status === "done" && e.body?.card?.claimed_by?.agent;
    if (!agent) throw e;
    if (!(await askDeliver(agent, e.body.card))) return null;
    return ops(board, [{ ...op, force: true }]);
  }
}
