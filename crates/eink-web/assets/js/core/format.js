// Alle Datums-, Zeit- und Zahlenformate an einer Stelle.
import { lang, locale, t, tn } from './sprache.js';

let zone;
/** Zeitzone des Rahmens. Ohne Aufruf gilt die des Browsers. */
export function setTimezone(name) {
  try { new Intl.DateTimeFormat(locale, { timeZone: name }); zone = name; } catch { zone = undefined; }
}
const fmt = (options) => new Intl.DateTimeFormat(locale, { timeZone: zone, ...options });
const toDate = (value) => (value instanceof Date ? value : new Date(value));

/** "14:05" */
export const time = (value) => fmt({ hour: '2-digit', minute: '2-digit' }).format(toDate(value));
/** "14:05 Uhr", "14:05" */
export const clock = (value) => t('{time}|clock', { time: time(value) });
// Never 25/12: Britain and America read that differently.
const month = lang === 'en' ? { day: 'numeric', month: 'short' } : { day: '2-digit', month: '2-digit' };
/** "24.12.2026", "24 Dec 2026" */
export const date = (value) => fmt({ ...month, year: 'numeric' }).format(toDate(value));

/** Tagesabstand in der Zeitzone des Rahmens, auch über Zeitumstellungen richtig. */
export function dayOffset(value, now = new Date()) {
  const day = (d) => { const p = Object.fromEntries(fmt({ year: 'numeric', month: 'numeric', day: 'numeric' }).formatToParts(d).map((x) => [x.type, x.value])); return Date.UTC(p.year, p.month - 1, p.day) / 864e5; };
  return day(toDate(value)) - day(now);
}
/** "heute", "morgen", "gestern", sonst "Do., 24.12.", "Thu 24 Dec" (anderes Jahr mit Jahreszahl). Nie den Text vergleichen, dafür gibt es dayOffset. */
export function day(value, now = new Date()) {
  const diff = dayOffset(value, now);
  if (diff === 0) return t('today');
  if (diff === 1) return t('tomorrow');
  if (diff === -1) return t('yesterday');
  const sameYear = fmt({ year: 'numeric' }).format(toDate(value)) === fmt({ year: 'numeric' }).format(now);
  const text = fmt({ weekday: 'short', ...month, ...(sameYear ? {} : { year: 'numeric' }) }).format(toDate(value));
  return lang === 'en' ? text.replace(',', '') : text;
}
/** "heute um 14:05 Uhr", "today at 14:05" */
export const dayTime = (value, now) => t('{day} at {time}', { day: day(value, now), time: time(value) });

export const number = (value, digits = 0) => new Intl.NumberFormat(locale, { maximumFractionDigits: digits }).format(value);
/** Wie Intl.ListFormat: "A, B und C", "A, B and C" */
export const listed = (names) => new Intl.ListFormat(locale, { type: 'conjunction' }).format(names);
/** Nur noch für Stellen ohne Übersetzung, sonst tn() aus sprache.js. */
export const plural = (n, one, many) => `${number(n)} ${n === 1 ? one : many}`;
export function bytes(n) {
  if (n < 1024 * 1024) return `${number(Math.max(1, n / 1024))} KB`;
  return n < 1024 ** 3 ? `${number(n / 1024 ** 2, 1)} MB` : `${number(n / 1024 ** 3, 1)} GB`;
}
/** Dauer in Alltagssprache: 180 -> "3 Stunden", 1440 -> "1 Tag" */
export function minutes(n) {
  if (n % 1440 === 0) return tn(n / 1440, '{n} day', '{n} days');
  if (n % 60 === 0) return tn(n / 60, '{n} hour', '{n} hours');
  return tn(n, '{n} minute', '{n} minutes');
}
/** Lange Namen in der Mitte kürzen, damit die Endung lesbar bleibt. */
export function shorten(text, max = 32) {
  if (text.length <= max) return text;
  const tail = Math.floor(max / 3);
  return `${text.slice(0, max - tail - 1)}…${text.slice(-tail)}`;
}
export const WEEKDAYS = [['mo', t('Mon'), t('Monday')], ['tu', t('Tue'), t('Tuesday')], ['we', t('Wed'), t('Wednesday')], ['th', t('Thu'), t('Thursday')], ['fr', t('Fri'), t('Friday')], ['sa', t('Sat'), t('Saturday')], ['su', t('Sun'), t('Sunday')]];
/** ["mo","tu","we"] -> "Mo bis Mi", leer -> "Jeden Tag" */
export function weekdays(list) {
  const on = WEEKDAYS.map(([id]) => list.includes(id));
  if (!list.length || on.every(Boolean)) return t('Every day');
  const parts = [];
  for (let i = 0; i < 7; i++) {
    if (!on[i]) continue;
    let end = i;
    while (on[end + 1]) end++;
    if (end - i >= 2) parts.push(t('{from} to {to}', { from: WEEKDAYS[i][1], to: WEEKDAYS[end][1] }));
    else for (let k = i; k <= end; k++) parts.push(WEEKDAYS[k][1]);
    i = end;
  }
  return parts.join(', ');
}

const clocks = new Map(); // Das Anlegen dauert, bei tausend Fotos spürbar
const clockOf = (zone) => clocks.get(zone) || clocks.set(zone, new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })).get(zone);
/** { date, time } der Wanduhr im Rahmen. */
export function wallNow(zone, now = new Date()) {
  const p = Object.fromEntries(clockOf(zone).formatToParts(now).map((x) => [x.type, x.value]));
  return { date: `${p.year}-${p.month}-${p.day}`, time: `${p.hour}:${p.minute}` };
}
/** Heute als JJJJ-MM-TT, nach der Uhr dieses Geräts. */
export const todayHere = () => { const d = new Date(); const two = (n) => String(n).padStart(2, '0'); return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`; };
