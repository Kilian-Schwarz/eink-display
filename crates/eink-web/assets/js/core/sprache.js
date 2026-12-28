// Language of the interface. The English sentence in the code is the key; German comes from js/texte-de.js,
// which the page loads before any module (put together from texte/de/*.json at build time).
// Keys are always literal strings, otherwise the check cannot find them: node --expose-internals dev/sprache/wandeln.mjs pruefen
const root = globalThis.document?.documentElement;
export const lang = root?.lang === 'en' ? 'en' : 'de';
/** For every Intl format. British order: day before month, 24 hours. */
export const locale = lang === 'en' ? 'en-GB' : 'de-DE';
const table = globalThis.texteDe || {};
let display = root?.dataset?.display === 'en' ? 'en' : 'de';
/** Language of the frame, once known from its status. */
export function setDisplay(name) { if (name === 'de' || name === 'en') display = name; }

// "Open|verb": the part after | only tells equal English words apart.
const find = (key, to) => (to === 'de' && table[key]) || key.replace(/\|[^|]*$/, '');
/** Numbers get the separators of the language: 1.440, 1,440. Years go in as text. */
const shown = (value, to) => (typeof value === 'number' ? new Intl.NumberFormat(to === 'en' ? 'en-GB' : 'de-DE').format(value) : String(value));
const put = (text, values, to = lang) => (values ? text.replace(/\{(\w+)\}/g, (all, name) => (name in values ? shown(values[name], to) : all)) : text);

/** t('Delete {name}', { name }) */
export const t = (key, values) => put(find(key, lang), values);
/** tn(count, '{n} page', '{n} pages', values): {n} is the formatted count. */
export function tn(count, one, many, values) {
  const pair = (lang === 'de' && table[`${one} || ${many}`]) || [one, many];
  return put(pair[count === 1 ? 0 : 1], { n: new Intl.NumberFormat(locale).format(count), ...values });
}
/** Like t, but values may be elements. Gives a list for h() and fill(). */
export const tx = (key, values) => find(key, lang).split(/(\{\w+\})/).filter(Boolean).map((part) => { const name = /^\{(\w+)\}$/.exec(part)?.[1]; return name && name in values ? values[name] : part; });
/** Like t, in the language of the frame. Only for text that is written into a page. */
export const tDisplay = (key, values) => put(find(key, display), values, display);
/** The weekday placeholder in greetings, as the frame's language writes it. The frame knows both. */
export const weekdayMark = (to = display) => (to === 'en' ? '{weekday}' : '{wochentag}');

/** Remembers the choice for this browser and loads the page again. The server renews the cookie, so it lasts. */
export function chooseLanguage(name) {
  document.cookie = `eink_sprache=${name}; Path=/; Max-Age=31536000; SameSite=Lax${location.protocol === 'https:' ? '; Secure' : ''}`;
  location.reload();
}
