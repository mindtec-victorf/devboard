import { search } from "./api.js";
import { t } from "./i18n.js";
import { h, modal } from "./ui.js";

/**
 * Opens the command palette: typing searches cards across boards (the query language; plain words are free text) and board titles, and lists actions on the selected card; ↑/↓ move, Enter runs, Esc closes.
 * @param {{boards: {id: string, title: string, cards?: number}[], actions: {label: string, hint?: string, run: () => void}[], openCard: (board: string, card: string) => void, openBoard: (board: string) => void}} o
 * @returns {Promise<void>}
 */
export async function openPalette(o) {
  let items = [];
  let at = 0;
  let timer = 0;
  let seq = 0;
  const input = h("input", { "aria-label": t("pal.label"), placeholder: t("pal.placeholder"), role: "combobox", "aria-expanded": "true", "aria-controls": "pal-list", autocomplete: "off", spellcheck: "false" });
  const list = h("div.list#pal-list", { role: "listbox" });
  const draw = (groups) => {
    items = groups.flatMap((g) => g.items);
    at = Math.min(at, Math.max(0, items.length - 1));
    list.replaceChildren(...groups.filter((g) => g.items.length).flatMap((g) => [h("div.g", {}, g.label),
      ...g.items.map((it) => {
        const i = items.indexOf(it);
        return h("button.it", { role: "option", id: `pal-${i}`, "aria-selected": String(i === at), class: i === at ? "on" : "", onclick: () => it.run(), onmousemove: () => { if (at !== i) { at = i; mark(); } } }, it.label, it.hint ? h("small", {}, it.hint) : null);
      })]));
    if (!items.length) list.append(h("div.g", {}, t("pal.empty")));
    input.setAttribute("aria-activedescendant", items.length ? `pal-${at}` : "");
  };
  const mark = () => {
    for (const el of list.querySelectorAll(".it")) {
      const on = el.id === `pal-${at}`;
      el.classList.toggle("on", on);
      el.setAttribute("aria-selected", String(on));
      if (on) el.scrollIntoView({ block: "nearest" });
    }
    input.setAttribute("aria-activedescendant", `pal-${at}`);
  };
  return modal((close) => {
    const wrap = (fn) => () => { close(null); fn(); };
    const actions = o.actions.map((a) => ({ label: a.label, hint: a.hint, run: wrap(a.run) }));
    const refresh = async () => {
      const q = input.value.trim();
      const mine = ++seq;
      const boards = o.boards.filter((b) => !q || b.title.toLowerCase().includes(q.toLowerCase()) || b.id.includes(q.toLowerCase())).slice(0, 6)
        .map((b) => ({ label: b.title, hint: b.cards != null ? t("home.n_cards", { n: b.cards }) : "", run: wrap(() => o.openBoard(b.id)) }));
      let cards = [];
      let err = null;
      if (q) {
        try {
          cards = (await search(q)).slice(0, 12).map((r) => ({ label: `#${r.card.id} ${r.card.title}`, hint: `${o.boards.find((b) => b.id === r.board)?.title || r.board} · ${t(`col.${r.card.column}`)}`, run: wrap(() => o.openCard(r.board, r.card.id)) }));
        } catch (e) {
          err = e.body?.error || String(e.status);
        }
      }
      if (mine !== seq) return;
      const acts = actions.filter((a) => !q || a.label.toLowerCase().includes(q.toLowerCase()));
      draw([{ label: err ? `${t("pal.cards")} — ${err}` : t("pal.cards"), items: cards }, { label: t("pal.boards"), items: boards }, { label: t("pal.actions"), items: q && cards.length ? acts.slice(0, 3) : acts }]);
    };
    input.addEventListener("input", () => {
      clearTimeout(timer);
      at = 0;
      timer = setTimeout(refresh, 120);
    });
    input.addEventListener("keydown", (e) => {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        if (items.length) at = (at + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length;
        mark();
      } else if (e.key === "Enter") {
        e.preventDefault();
        items[at]?.run();
      }
    });
    refresh();
    setTimeout(() => input.focus(), 0);
    return h("div.pal", { role: "dialog", "aria-modal": "true", "aria-label": t("pal.label") }, input, list,
      h("div.ft", {}, h("span", {}, t("pal.move")), h("span", {}, t("pal.open")), h("span", {}, t("pal.try"))));
  });
}
