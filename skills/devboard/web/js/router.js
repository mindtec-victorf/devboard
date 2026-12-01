/**
 * Reads a location hash: `#/` home, `#/b/<board>` a board, `#/b/<board>/c/<card>` a card over its board, `#/for-you` the For you board, `#/for-you/c/<card>` a card over For you; anything else is home.
 * @param {string} hash such as `#/b/checkout/c/3`
 * @returns {{name: "home"|"board"|"foryou", board?: string, card?: string}}
 */
export function parse(hash) {
  const p = hash.replace(/^#\/?/, "").split("/").filter(Boolean).map(decodeURIComponent);
  if (p[0] === "b" && p[1]) return { name: "board", board: p[1], card: p[2] === "c" ? p[3] : undefined };
  if (p[0] === "for-you") return { name: "foryou", board: "user", card: p[1] === "c" ? p[2] : undefined };
  return { name: "home" };
}

/**
 * Returns the hash of a route.
 * @param {{name: string, board?: string, card?: string}} r
 * @returns {string}
 */
export function hashOf(r) {
  const card = r.card ? `/c/${encodeURIComponent(r.card)}` : "";
  if (r.name === "foryou") return `#/for-you${card}`;
  if (r.name === "board") return `#/b/${encodeURIComponent(r.board)}${card}`;
  return "#/";
}

/**
 * Navigates to a route (a hash or a route object); the `hashchange` listener renders it.
 * @param {string|{name: string, board?: string, card?: string}} to
 * @returns {void}
 */
export function go(to) {
  const h = typeof to === "string" ? to : hashOf(to);
  if (location.hash !== h) location.hash = h;
}

/**
 * Calls `fn` with the parsed route now and after every hash change.
 * @param {(r: {name: string, board?: string, card?: string}) => void} fn
 * @returns {void}
 */
export function onRoute(fn) {
  addEventListener("hashchange", () => fn(parse(location.hash)));
  fn(parse(location.hash));
}
