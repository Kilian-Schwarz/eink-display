// Mehrere Kalender in einem Element. Der erste steht wie früher in `icalUrl`, sein Name und Kürzel im ersten Eintrag
// von `calendars`, die weiteren Kalender danach. Mit nur einem Kalender gibt es `calendars` nicht.
import { tDisplay } from '../core/sprache.js';

export const MOST = 5;

const text = (v) => (typeof v === 'string' ? v : '');
/** Immer mindestens ein Eintrag: [{ icalUrl, name, mark }] */
export function calendarList(p = {}) {
  const list = (Array.isArray(p.calendars) ? p.calendars : []).slice(0, MOST);
  const all = (list.length ? list : [{}]).map((c) => ({ icalUrl: text(c?.icalUrl), name: text(c?.name), mark: text(c?.mark) }));
  all[0].icalUrl = p.icalUrl || all[0].icalUrl;
  return all;
}
/** Die Einstellungen zu einer Liste, passend für setProps. */
export const calendarProps = (list) => ({
  icalUrl: list[0]?.icalUrl || '',
  calendars: list.length > 1 ? list.map(({ icalUrl, name, mark }, i) => (i ? { icalUrl, name, mark } : { name, mark })) : undefined,
});
export const hasCalendar = (p) => calendarList(p).some((c) => c.icalUrl);
/** webcal und https meinen dieselbe Adresse. */
export const sameCalendar = (a, b) => a.trim().replace(/^webcal:/i, 'https:') === b.trim().replace(/^webcal:/i, 'https:');

/** Kürzel aus dem Namen, möglichst eines, das noch keiner hat: „Klasse 3a“ -> „K3“, „Judo“ -> „J“ */
export function suggestMark(name, taken = []) {
  const parts = name.match(/[\p{L}\p{N}]+/gu) || [];
  if (!parts.length) return '';
  const letters = [...parts[0]];
  const start = (n) => letters[0].toLocaleUpperCase('de') + letters.slice(1, n).join('');
  const ways = [parts.length > 1 && parts.slice(0, 2).map((w) => [...w][0].toLocaleUpperCase('de')).join(''), start(1), start(2), start(3)].filter(Boolean);
  return ways.find((w) => !taken.includes(w)) || ways[0];
}
const marksBut = (list, i) => list.filter((_, n) => n !== i).map((c) => c.mark);

/** Neuer Name; das Kürzel zieht mit, solange es noch das vorgeschlagene ist. */
export const renameCalendar = (list, i, name) => list.map((c, n) => {
  if (n !== i) return c;
  const others = marksBut(list, i);
  return { ...c, name, mark: !c.mark || c.mark === suggestMark(c.name, others) ? suggestMark(name, others) : c.mark };
});
/** Beim zweiten Kalender bekommt auch der erste Name und Kürzel, sonst wären die Termine nicht zu unterscheiden. */
export function addCalendar(list, icalUrl) {
  if (list.length >= MOST) return list;
  let all = [...list, { icalUrl, name: '', mark: '' }];
  all.forEach((c, i) => {
    if (c.name || c.mark) return;
    let nr = i + 1;
    while (all.some((x) => x.name === tDisplay('Calendar {nr}', { nr }))) nr += 1;
    all = renameCalendar(all, i, tDisplay('Calendar {nr}', { nr }));
  });
  return all;
}
