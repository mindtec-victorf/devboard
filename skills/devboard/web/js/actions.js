import { ops } from "./api.js";
import { t } from "./i18n.js";
import { confirmDialog } from "./ui.js";

/**
 * Moves a card to a column (and rank, when given). When an agent holds the card and the move goes to Done, asks "<agent> holds this card. Deliver anyway?" and, on yes, sends the move again with `force`. Resolves with the server answer, or null when the person said no.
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
    if (!(await confirmDialog(t("deliver.title"), t("deliver.body", { agent }), t("deliver.yes")))) return null;
    return ops(board, [{ ...op, force: true }]);
  }
}
