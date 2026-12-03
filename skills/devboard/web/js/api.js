/**
 * Reads a JSON route of the server.
 * @param {string} path route such as `/api/b/checkout`
 * @returns {Promise<any>} the parsed body
 * @throws {{status: number, body: any}} when the server answers 4xx or 5xx
 */
export async function get(path) {
  const r = await fetch(path, { cache: "no-store" });
  const body = await r.json().catch(() => null);
  if (!r.ok) throw { status: r.status, body };
  return body;
}

/**
 * Sends one batch of page ops to `POST /api/ops`; the server applies all of them or none.
 * @param {string} board board id (`user` for For you)
 * @param {object[]} list ops such as `{op: "move", card: "3", status: "done"}`
 * @returns {Promise<{applied: number, seq: number, cards: Object<string, object>}>}
 * @throws {{status: number, body: any}} 400 invalid op, 405 read-only board, 409 conflict with `body.card`
 */
export async function ops(board, list) {
  const r = await fetch("/api/ops", { method: "POST", headers: { "Content-Type": "application/json", "X-Board": "1" }, body: JSON.stringify({ board, ops: list }) });
  const body = await r.json().catch(() => null);
  if (!r.ok) throw { status: r.status, body };
  return body;
}

/**
 * Opens a terminal with the agent on a card through `POST /api/b/<board>/cards/<card>/agent`, in the board's repository folder.
 * @param {string} board board id
 * @param {string} card card id
 * @returns {Promise<{dir: string, prompt: string}>}
 * @throws {{status: number, body: any}} 409 when the board has no repository folder here, 500 when no terminal starts
 */
export async function sendToAgent(board, card) {
  const r = await fetch(`/api/b/${encodeURIComponent(board)}/cards/${encodeURIComponent(card)}/agent`, { method: "POST", headers: { "X-Board": "1" } });
  const body = await r.json().catch(() => null);
  if (!r.ok) throw { status: r.status, body };
  return body;
}

/**
 * Creates a board through `POST /api/boards`.
 * @param {string} id board id (lowercase letters, digits and `-`)
 * @param {string} title board title
 * @returns {Promise<{id: string}>}
 * @throws {{status: number, body: any}} 400 with `body.error` for an invalid or taken id
 */
export async function createBoard(id, title) {
  const r = await fetch("/api/boards", { method: "POST", headers: { "Content-Type": "application/json", "X-Board": "1" }, body: JSON.stringify({ id, title }) });
  const body = await r.json().catch(() => null);
  if (!r.ok) throw { status: r.status, body };
  return body;
}

/**
 * Puts a board in a home-screen group through `POST /api/boards/<id>/group`; null or empty goes back to the automatic group (its repository folder).
 * @param {string} id board id
 * @param {string|null} group group name
 * @returns {Promise<object>} the board metadata
 * @throws {{status: number, body: any}} when the server refuses it
 */
export async function setGroup(id, group) {
  const r = await fetch(`/api/boards/${encodeURIComponent(id)}/group`, { method: "POST", headers: { "Content-Type": "application/json", "X-Board": "1" }, body: JSON.stringify({ group }) });
  const body = await r.json().catch(() => null);
  if (!r.ok) throw { status: r.status, body };
  return body;
}

/**
 * Uploads a file as an attachment of a card (on its source board).
 * @param {string} board board id
 * @param {string} card card id
 * @param {File|Blob} file the bytes; a Blob without a name is sent as `pasted-<time>.png`
 * @returns {Promise<object>} the attachment record
 * @throws {{status: number, body: any}} when the server refuses it
 */
export async function upload(board, card, file) {
  const name = file.name || `pasted-${Date.now()}.png`;
  const r = await fetch(`/api/b/${encodeURIComponent(board)}/cards/${encodeURIComponent(card)}/files`, { method: "POST", headers: { "X-Board": "1", "X-Filename": encodeURIComponent(name) }, body: file });
  const body = await r.json().catch(() => null);
  if (!r.ok) throw { status: r.status, body };
  return body;
}

/**
 * Runs a query of the search language across boards.
 * @param {string} q query such as `is:blocked p:high`
 * @returns {Promise<{board: string, card: object}[]>}
 * @throws {{status: number, body: any}} 400 with `body.error` for a query it cannot parse
 */
export function search(q) {
  return get(`/api/search?q=${encodeURIComponent(q)}`);
}
