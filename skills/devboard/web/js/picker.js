import { get, ops } from "./api.js";
import { t } from "./i18n.js";
import { h, toast } from "./ui.js";

export const GRADIENTS = {
  dusk: "linear-gradient(135deg,#1e3a5f,#6b4c7a 55%,#c97b63)",
  sea: "linear-gradient(135deg,#0f4c5c,#2a7f8f 50%,#7fb7be)",
  forest: "linear-gradient(135deg,#1f3b2c,#3f6b4a 55%,#9bb38a)",
  slate: "linear-gradient(135deg,#232a33,#3d4a58 55%,#6d7f91)",
};
let builtins = null;
let front = "wA";

/**
 * Returns the built-in backgrounds listed in `/backgrounds/credits.json` ({id, by, url} each), or an empty list when there are none.
 * @returns {Promise<{id: string, by: string, url: string}[]>}
 */
export async function loadBuiltins() {
  if (!builtins) builtins = await get("/backgrounds/credits.json").catch(() => []);
  return builtins;
}

/**
 * Returns the gradient a board shows when it has no image: its chosen gradient, else one picked from the board id.
 * @param {{kind: string, id: string}|undefined} bg
 * @param {string} board
 * @returns {string}
 */
function gradientOf(bg, board) {
  if (bg?.kind === "gradient" && GRADIENTS[bg.id]) return GRADIENTS[bg.id];
  const keys = Object.keys(GRADIENTS);
  return GRADIENTS[keys[[...String(board)].reduce((a, c) => a + c.charCodeAt(0), 0) % keys.length]];
}

/**
 * Returns the CSS `background-image` value of a board background: a built-in photo (downloaded and cached by the server on first use) or the board's uploaded image, each over the board's gradient so the gradient shows when the image is missing; a chosen gradient alone; or, with nothing chosen, a built-in photo picked from the board id.
 * @param {{kind: string, id: string}|undefined} bg
 * @param {string} board
 * @param {number} [width] 600 asks for the small built-in variant used by tiles and the picker
 * @returns {string}
 */
export function backgroundCss(bg, board, width) {
  const under = gradientOf(bg, board);
  if (bg?.kind === "builtin") return `url("/backgrounds/${bg.id}${width && width <= 600 ? "-sm" : ""}.jpg"), ${under}`;
  if (bg?.kind === "upload") return `url("/api/b/${encodeURIComponent(board)}/background?v=${encodeURIComponent(bg.id)}"), ${under}`;
  if (bg?.kind === "gradient") return under;
  const n = [...String(board)].reduce((a, c) => a + c.charCodeAt(0), 0);
  return builtins?.length ? backgroundCss({ kind: "builtin", id: builtins[n % builtins.length].id }, board, width) : under;
}

/**
 * Shows a board's background full screen, crossfading over 600 ms: an image once it has loaded (with the photographer's credit for a built-in photo, or a link to Pexels when the photographer is unknown), its gradient alone when the image cannot load, a gradient at once. Asking for the background already shown does nothing.
 * @param {{kind: string, id: string}|undefined} bg
 * @param {string} board
 * @returns {Promise<void>}
 */
export async function applyBackground(bg, board) {
  const css = backgroundCss(bg, board);
  if (document.getElementById(front).dataset.css === css) return;
  const credit = document.getElementById("credit");
  const show = (value, by) => {
    const back = front === "wA" ? "wB" : "wA";
    const b = document.getElementById(back);
    b.style.backgroundImage = value;
    b.dataset.css = css;
    b.style.opacity = "1";
    document.getElementById(front).style.opacity = "0";
    front = back;
    const link = by && h("a", { href: by.url, target: "_blank", rel: "noopener" }, "Pexels");
    credit.replaceChildren(...(!by ? [] : by.by === "Pexels" ? [t("bg.credit_site"), link] : [t("bg.credit", { by: by.by }), " · ", link]));
  };
  const url = /^url\("([^"]*)"\)/.exec(css)?.[1];
  if (!url) return show(css);
  const photo = /^\/backgrounds\/(p\d+)\.jpg$/.exec(url)?.[1];
  const info = photo ? (await loadBuiltins()).find((x) => x.id === photo) : null;
  const img = new Image();
  img.onload = () => show(css, info);
  img.onerror = () => show(css.replace(/^url\("[^"]*"\),\s*/, ""));
  img.src = url;
}

/**
 * Opens or closes the background picker of a board: built-in photos, gradients and "+ Upload"; a choice writes a `background` op and calls `done`.
 * @param {string} board
 * @param {{kind: string, id: string}|undefined} current
 * @param {() => void} done
 * @returns {Promise<void>}
 */
export async function togglePicker(board, current, done) {
  const el = document.getElementById("picker");
  if (el.classList.contains("on")) return closePicker();
  const pick = async (value) => {
    try {
      await ops(board, [{ op: "background", value }]);
      done();
    } catch (e) {
      toast(t("toast.fail", { err: e.body?.error || e.status }));
    }
  };
  const file = h("input", { type: "file", accept: "image/*", hidden: true, onchange: async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    const r = await fetch(`/api/b/${encodeURIComponent(board)}/background`, { method: "POST", headers: { "X-Board": "1", "X-Filename": encodeURIComponent(f.name) }, body: f });
    if (!r.ok) return toast(t("toast.fail", { err: (await r.json().catch(() => ({}))).error || r.status }));
    done();
  } });
  const on = (kind, id) => current?.kind === kind && current?.id === id;
  const photos = (await loadBuiltins()).map((b) => h("button", { "aria-label": t("bg.photo_by", { by: b.by }), class: on("builtin", b.id) ? "on" : "", style: `background-image:${backgroundCss({ kind: "builtin", id: b.id }, board, 600)}`, onclick: () => pick({ kind: "builtin", id: b.id }) }));
  const grads = Object.entries(GRADIENTS).map(([id, css]) => h("button", { "aria-label": t("bg.gradient", { name: id }), class: on("gradient", id) ? "on" : "", style: `background-image:${css}`, onclick: () => pick({ kind: "gradient", id }) }));
  el.replaceChildren(h("h4", {}, t("bg.title")), h("p", {}, photos.length ? t("bg.sub") : t("bg.sub_plain")),
    h("div.pg", {}, photos, grads, h("button.up", { onclick: () => file.click() }, t("bg.upload")), file));
  el.classList.add("on");
  el.querySelector("button")?.focus();
}

/**
 * Closes the background picker.
 * @returns {void}
 */
export function closePicker() {
  document.getElementById("picker").classList.remove("on");
}
