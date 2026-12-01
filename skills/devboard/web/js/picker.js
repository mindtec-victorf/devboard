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
 * Returns the CSS `background-image` value of a board background: a built-in photo, the board's uploaded image, a gradient, or (with none set) a built-in photo picked from the board id, or a gradient when the built-ins are not loaded.
 * @param {{kind: string, id: string}|undefined} bg
 * @param {string} board
 * @param {number} [width] 600 asks for the small built-in variant used by tiles
 * @returns {string}
 */
export function backgroundCss(bg, board, width) {
  if (bg?.kind === "builtin") return `url("/backgrounds/${bg.id}${width && width <= 600 ? "-sm" : ""}.webp")`;
  if (bg?.kind === "upload") return `url("/api/b/${encodeURIComponent(board)}/background?v=${encodeURIComponent(bg.id)}")`;
  if (bg?.kind === "gradient" && GRADIENTS[bg.id]) return GRADIENTS[bg.id];
  const n = [...String(board)].reduce((a, c) => a + c.charCodeAt(0), 0);
  if (builtins?.length) return backgroundCss({ kind: "builtin", id: builtins[n % builtins.length].id }, board, width);
  const keys = Object.keys(GRADIENTS);
  return GRADIENTS[keys[n % keys.length]];
}

/**
 * Shows a board's background full screen: an image crossfades in over 600 ms once loaded, a gradient at once; the credit line names the photographer of a built-in photo.
 * @param {{kind: string, id: string}|undefined} bg
 * @param {string} board
 * @returns {Promise<void>}
 */
export async function applyBackground(bg, board) {
  const css = backgroundCss(bg, board);
  const back = front === "wA" ? "wB" : "wA";
  const show = () => {
    const b = document.getElementById(back);
    const f = document.getElementById(front);
    if (f.style.backgroundImage === b.style.backgroundImage && f.style.opacity === "1") return;
    b.style.backgroundImage = css;
    b.style.opacity = "1";
    f.style.opacity = "0";
    front = back;
  };
  const credit = document.getElementById("credit");
  credit.textContent = "";
  const photo = /\/backgrounds\/(p\d+)\.webp/.exec(css)?.[1];
  if (photo) {
    const info = (await loadBuiltins()).find((x) => x.id === photo);
    if (info) credit.append(t("bg.credit", { by: info.by }), " · ", h("a", { href: info.url, target: "_blank", rel: "noopener" }, "Pexels"));
  }
  const url = /^url\("(.*)"\)$/.exec(css)?.[1];
  if (!url) return show();
  const img = new Image();
  img.onload = show;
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
  const photos = (await loadBuiltins()).map((b) => h("button", { "aria-label": t("bg.photo_by", { by: b.by }), class: on("builtin", b.id) ? "on" : "", style: `background-image:url("/backgrounds/${b.id}-sm.webp")`, onclick: () => pick({ kind: "builtin", id: b.id }) }));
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
