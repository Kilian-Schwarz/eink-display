// Müllabfuhr: Regeln ohne Oberfläche. Die Termine stehen als `pickups` ([{ day: 'JJJJ-MM-TT', title }]) im Element,
// oder `icalUrl` nennt den Kalender des Entsorgers. Eine Datei geht vor, wie in eink-render/src/widgets.rs.
import { listed, WEEKDAYS } from './format.js';
import { lang, t } from './sprache.js';

export const MONTHS = [t('January'), t('February'), t('March'), t('April'), t('May'), t('June'), t('July'), t('August'), t('September'), t('October'), t('November'), t('December')];
/** So lange vor dem Ende fragt die Oberfläche nach dem neuen Kalender. */
export const WARN_DAYS = 28;

export const ownDays = (p) => (Array.isArray(p?.pickups) ? p.pickups : []);
export const hasPickups = (p) => ownDays(p).length > 0 || !!p?.icalUrl;
/** Die Einstellungen zu einer Wahl, passend für setProps. */
export const pickupProps = (v) => (v?.pickups?.length ? { pickups: v.pickups, icalUrl: '' } : { pickups: undefined, icalUrl: v?.icalUrl || '' });

const stamp = (day) => Date.UTC(Number(day.slice(0, 4)), Number(day.slice(5, 7)) - 1, Number(day.slice(8)));
const between = (from, to) => Math.round((stamp(to) - stamp(from)) / 864e5);
// Plain calendar days, so no time zone may shift them. English never as 25/12.
const dayMonth = (day) => (lang === 'en' ? `${Number(day.slice(8))} ${MONTHS[Number(day.slice(5, 7)) - 1].slice(0, 3)}` : `${day.slice(8)}.${day.slice(5, 7)}.`);
/** "24.12.2026", "24 Dec 2026" */
export const fullDay = (day) => `${dayMonth(day)}${lang === 'en' ? ' ' : ''}${day.slice(0, 4)}`;
/** "Do, 24.12.", "Thu 24 Dec" */
export const shortDay = (day) => `${WEEKDAYS[(new Date(stamp(day)).getUTCDay() + 6) % 7][1]}${lang === 'en' ? ' ' : ', '}${dayMonth(day)}`;
/** Same as listed() from format.js; pages/tonnen.js still uses this name. */
export const andList = listed;

/** Termine ab heute, je Tag einer: [{ day, titles }] */
export function byDay(list, today) {
  const days = new Map();
  for (const { day, title } of [...list].sort((a, b) => a.day.localeCompare(b.day))) if (day >= today) days.set(day, [...(days.get(day) || []), title]);
  return [...days].map(([day, titles]) => ({ day, titles }));
}
/** Letzter bekannter Tag. Bei einer Adresse kennt ihn nur der Rahmen (box.ends). */
export const lastDay = (p, box) => (ownDays(p).length ? ownDays(p).map((x) => x.day).sort().at(-1) : box?.ends || null);

/** Was vor dem Ende des Kalenders zu sagen ist, oder null. */
export function endText(p, box, today) {
  if (!hasPickups(p)) return null;
  const file = ownDays(p).length > 0;
  const todo = file ? t('Download it from your waste collection service and connect it again.') : t('Many waste collection services use a new address every year. Connect the calendar again with the new one.');
  const last = lastDay(p, box);
  // Ohne Tag: Der Kalender kam an, es steht aber nichts mehr darin.
  if (!last) return box?.state === 'hidden' ? t('The trash calendar has no more dates. The new one is still missing. {todo}', { todo }) : null;
  const left = between(today, last);
  if (left < 0) return t('The trash calendar ended on {last}. The new one is still missing. {todo}', { last: fullDay(last), todo });
  return left <= WARN_DAYS ? t('The trash calendar ends on {last}. The new one is still missing. {todo}', { last: fullDay(last), todo }) : null;
}

/** Warum gerade nichts zu sehen ist. */
export function quietText(p, box, today) {
  if (!hasPickups(p)) return t('The trash calendar is still missing. Until then the element is invisible.');
  const [next] = byDay(ownDays(p), today);
  const when = next ? ` ${t('Next: {titles} on {day}', { titles: listed(next.titles), day: shortDay(next.day) })}` : '';
  if (p.layout === 'list' || !lastDay(p, box)) return t('No collection is coming up right now, so the element is invisible.');
  return `${t('The element appears the day before collection, from {hour}:00. Until then it is invisible.', { hour: p.fromHour ?? 12 })}${when}`;
}
