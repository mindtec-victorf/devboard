import { t } from "./i18n.js";
import { h, modal } from "./ui.js";

export const HELP = [
  ["Ctrl K", "keys.palette"], ["/", "keys.filter"], ["j / k  ↑ / ↓", "keys.cards"], ["h / l  ← / →", "keys.columns"], ["Enter", "keys.open"], ["Esc", "keys.close"],
  ["1 – 5", "keys.move"], ["a", "keys.assign"], ["m", "keys.message"], ["g h", "keys.home"], ["g u", "keys.foryou"], ["?", "keys.help"],
];

/**
 * Returns whether a key event comes from a field where typing goes (input, textarea, select, editable text).
 * @param {KeyboardEvent} e
 * @returns {boolean}
 */
function typing(e) {
  const el = e.target;
  return el instanceof HTMLElement && (el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName));
}

/**
 * Installs the keyboard map. Ctrl K / ⌘K always opens the palette and Esc always closes; the other keys work only outside text fields and dialogs: `/` filter, j/k/↑/↓ cards, h/l/←/→ columns, Enter open, 1–5 move to a column, a assign, m message, g h home, g u For you, ? help.
 * @param {{palette: () => void, close: () => void, filter: () => void, nav: (dx: number, dy: number) => void, open: () => void, move: (col: number) => void, assign: () => void, message: () => void, home: () => void, foryou: () => void, help: () => void}} on
 * @returns {void}
 */
export function installKeys(on) {
  let g = 0;
  addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      return on.palette();
    }
    if (e.key === "Escape") return on.close();
    if (typing(e) || e.metaKey || e.ctrlKey || e.altKey || document.getElementById("veil").classList.contains("on")) return;
    const k = e.key;
    if (Date.now() - g < 1200) {
      g = 0;
      if (k === "h") return e.preventDefault(), on.home();
      if (k === "u") return e.preventDefault(), on.foryou();
    }
    const map = {
      "/": on.filter, "?": on.help, g: () => { g = Date.now(); },
      j: () => on.nav(0, 1), ArrowDown: () => on.nav(0, 1), k: () => on.nav(0, -1), ArrowUp: () => on.nav(0, -1),
      h: () => on.nav(-1, 0), ArrowLeft: () => on.nav(-1, 0), l: () => on.nav(1, 0), ArrowRight: () => on.nav(1, 0),
      Enter: on.open, a: on.assign, m: on.message,
    };
    if (/^[1-5]$/.test(k)) {
      e.preventDefault();
      return on.move(Number(k) - 1);
    }
    if (map[k]) {
      if (k === "Enter" && e.target instanceof HTMLButtonElement && !e.target.classList.contains("c")) return;
      e.preventDefault();
      map[k]();
    }
  });
}

/**
 * Shows the list of keys in a dialog.
 * @returns {Promise<void>}
 */
export function showHelp() {
  return modal((close) => h("div.dialog.help", { role: "dialog", "aria-modal": "true", "aria-label": t("keys.title") },
    h("h3", {}, t("keys.title")), h("dl", {}, HELP.flatMap(([k, d]) => [h("dt", {}, h("kbd", {}, k)), h("dd", { style: "margin:0" }, t(d))])),
    h("div.acts", {}, h("button.btn", { onclick: () => close(null) }, t("ui.close")))));
}
