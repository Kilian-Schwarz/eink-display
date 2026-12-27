// Müllabfuhr: Regeln ohne Oberfläche. Die Termine stehen als `pickups` ([{ day: 'JJJJ-MM-TT', title }]) im Element,
// oder `icalUrl` nennt den Kalender des Entsorgers. Eine Datei geht vor, wie in eink-render/src/widgets.rs.
const WEEKDAYS = ['So', 'Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa'];
/** So lange vor dem Ende fragt die Oberfläche nach dem neuen Kalender. */
export const WARN_DAYS = 28;

export const ownDays = (p) => (Array.isArray(p?.pickups) ? p.pickups : []);
export const hasPickups = (p) => ownDays(p).length > 0 || !!p?.icalUrl;
/** Die Einstellungen zu einer Wahl, passend für setProps. */
export const pickupProps = (v) => (v?.pickups?.length ? { pickups: v.pickups, icalUrl: '' } : { pickups: undefined, icalUrl: v?.icalUrl || '' });

const stamp = (day) => Date.UTC(Number(day.slice(0, 4)), Number(day.slice(5, 7)) - 1, Number(day.slice(8)));
const between = (from, to) => Math.round((stamp(to) - stamp(from)) / 864e5);
export const fullDay = (day) => `${day.slice(8)}.${day.slice(5, 7)}.${day.slice(0, 4)}`;
export const shortDay = (day) => `${WEEKDAYS[new Date(stamp(day)).getUTCDay()]}, ${day.slice(8)}.${day.slice(5, 7)}.`;
export const andList = (names) => (names.length > 1 ? `${names.slice(0, -1).join(', ')} und ${names.at(-1)}` : names[0] || '');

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
  const todo = file ? 'Lade ihn beim Entsorger herunter und verbinde ihn neu.' : 'Viele Entsorger vergeben jedes Jahr eine neue Adresse. Verbinde den Kalender damit neu.';
  const last = lastDay(p, box);
  // Ohne Tag: Der Kalender kam an, es steht aber nichts mehr darin.
  if (!last) return box?.state === 'hidden' ? `Im Müllkalender steht kein Termin mehr. Der neue fehlt noch. ${todo}` : null;
  const left = between(today, last);
  if (left < 0) return `Der Müllkalender ging nur bis ${fullDay(last)}. Der neue fehlt noch. ${todo}`;
  return left <= WARN_DAYS ? `Der Müllkalender geht nur bis ${fullDay(last)}. Der neue fehlt noch. ${todo}` : null;
}

/** Warum gerade nichts zu sehen ist. */
export function quietText(p, box, today) {
  if (!hasPickups(p)) return 'Es fehlt noch der Kalender der Müllabfuhr. Bis dahin ist das Element unsichtbar.';
  const [next] = byDay(ownDays(p), today);
  const when = next ? ` Als Nächstes: ${andList(next.titles)} am ${shortDay(next.day)}` : '';
  if (p.layout === 'list' || !lastDay(p, box)) return 'Gerade steht kein Termin an, deshalb ist das Element unsichtbar.';
  return `Das Element erscheint am Tag vor der Abfuhr ab ${p.fromHour ?? 12} Uhr. Bis dahin ist es unsichtbar.${when}`;
}
