let en = {};
let cur = {};

/**
 * Loads the English strings and the strings of `lang`; keys missing in `lang` fall back to English.
 * @param {string} lang language code from `/api/config`
 * @returns {Promise<void>}
 */
export async function load(lang) {
  en = await fetch("/i18n/en.json").then((r) => r.json());
  cur = lang === "en" ? en : await fetch(`/i18n/${lang}.json`).then((r) => (r.ok ? r.json() : {})).catch(() => ({}));
  document.documentElement.lang = lang;
}

/**
 * Returns the text of `key` in the page language (else English, else the key itself) with `{name}` placeholders filled from `vars`.
 * @param {string} key
 * @param {Object<string, string|number>} [vars]
 * @returns {string}
 */
export function t(key, vars = {}) {
  const s = cur[key] ?? en[key] ?? key;
  return s.replace(/\{(\w+)\}/g, (m, k) => (k in vars ? String(vars[k]) : m));
}
