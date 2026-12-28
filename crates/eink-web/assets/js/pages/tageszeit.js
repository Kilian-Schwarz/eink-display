// Texte nach Tageszeit: feste Sätze zum Vorschlagen und die Übersetzung zwischen Formular und Element.
// Im Element: variants [{ part, from, to, texts }], occasions [{ on, texts }], name; text bleibt der Satz für alles andere.
// Reine Funktionen und Daten. Welcher Satz gerade gilt, entscheidet nur der Rahmen (eink-render, daytime.rs).
import { setProps, setText, textOf } from './model.js';
import { t, tDisplay, weekdayMark } from '../core/sprache.js';

export const TONES = [{ value: 'schlicht', label: t('Simple') }, { value: 'liebevoll', label: t('Warm') }, { value: 'lustig', label: t('Funny') }];
/** Reihenfolge wie am Tag. from ist die Vorgabe, einstellbar. */
export const PARTS = {
  morgens: { label: t('Morning'), from: '05:00', say: () => ({
    schlicht: [tDisplay('Good morning, {name}'), tDisplay('Have a good day'), tDisplay('Happy {weekday}', { weekday: weekdayMark() })], liebevoll: [tDisplay('Good morning, {name}'), tDisplay('Glad you’re here'), tDisplay('Today will be a good day')], lustig: [tDisplay('Coffee first'), tDisplay('Up already, {name}?'), tDisplay('Rise and shine')] }) },
  mittags: { label: t('Midday'), from: '11:00', say: () => ({
    schlicht: [tDisplay('Lunchtime, {name}'), tDisplay('Enjoy your lunch'), tDisplay('Time for a break')], liebevoll: [tDisplay('Enjoy your meal'), tDisplay('Have you eaten yet?'), tDisplay('Take a break, {name}')], lustig: [tDisplay('What’s for lunch?'), tDisplay('Halfway there!'), tDisplay('Your stomach is calling')] }) },
  nachmittags: { label: t('Afternoon'), from: '14:00', say: () => ({
    schlicht: [tDisplay('Good afternoon'), tDisplay('Hello, {name}'), tDisplay('Enjoy your {weekday}', { weekday: weekdayMark() })], liebevoll: [tDisplay('Thinking of you'), tDisplay('Good to see you'), tDisplay('Hello, {name}')], lustig: [tDisplay('Time for cake'), tDisplay('Almost there'), tDisplay('Coffee, round two')] }) },
  abends: { label: t('Evening'), from: '18:00', say: () => ({
    schlicht: [tDisplay('Good evening, {name}'), tDisplay('Done for the day'), tDisplay('Have a nice evening')], liebevoll: [tDisplay('Have you eaten yet?'), tDisplay('Good to have you home'), tDisplay('Get cozy, {name}')], lustig: [tDisplay('Feet up!'), tDisplay('The couch is waiting, {name}'), tDisplay('Time to relax!')] }) },
  nachts: { label: t('Night'), from: '22:00', say: () => ({
    schlicht: [tDisplay('Good night, {name}'), tDisplay('Sleep well'), tDisplay('See you tomorrow')], liebevoll: [tDisplay('Good night, {name}'), tDisplay('Sweet dreams'), tDisplay('Can’t wait for tomorrow')], lustig: [tDisplay('Lights out, {name}'), tDisplay('Time to hit the hay'), tDisplay('Counting sheep: one, two…')] }) },
};
/** Für Vorlagen, deren Bild nur an diesen Tagen passt. */
const ONLY = {
  sonntag: () => ({ schlicht: [tDisplay('Happy Sunday'), tDisplay('It’s Sunday'), tDisplay('Have a quiet day')], liebevoll: [tDisplay('Happy Sunday, {name}'), tDisplay('Stay in bed a little longer'), tDisplay('Pancakes for breakfast')], lustig: [tDisplay('Sunday: do nothing'), tDisplay('No alarm today'), tDisplay('Just five more minutes')] }),
  wochenende: () => ({ schlicht: [tDisplay('Have a nice weekend'), tDisplay('Finally the weekend'), tDisplay('Two days off')], liebevoll: [tDisplay('Have a nice weekend, {name}'), tDisplay('Time for us'), tDisplay('Sleep in at last')], lustig: [tDisplay('Weekend!'), tDisplay('The alarm has the day off'), tDisplay('Plan for today: none')] }),
};
/** Sprache des Rahmens, darum erst beim Aufruf übersetzt: Sie steht manchmal erst nach dem Laden fest. */
export const sayFor = (key) => (PARTS[key]?.say || ONLY[key])?.();
export const occasions = () => [['12-24', tDisplay('Merry Christmas, {name}')], ['12-25', tDisplay('Merry Christmas, {name}')], ['12-26', tDisplay('Merry Christmas, {name}')], ['12-31', tDisplay('Happy New Year’s Eve, {name}')], ['01-01', tDisplay('Happy New Year, {name}')], ['easter', tDisplay('Happy Easter, {name}')]];
const birthdayText = () => tDisplay('Happy birthday, {name}!');
export const DAY = '05:00'; // Hier beginnt der neue Tag für „Jeden Tag ein anderer“

const minutes = (at) => Number(at.slice(0, 2)) * 60 + Number(at.slice(3));
const clock = (m) => `${String(Math.floor(m / 60) % 24).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
export const lines = (value) => String(value || '').split('\n').map((l) => l.trim()).filter(Boolean);

/** Beginnt die Ruhezeit vor 22:15, kommt „Gute Nacht“ eine Stunde davor: In der Ruhezeit wechselt das Bild nicht. */
export function partTimes(quiet) {
  const times = Object.fromEntries(Object.entries(PARTS).map(([key, p]) => [key, p.from]));
  if (quiet?.from && quiet.from > quiet.to && minutes(quiet.from) < 22 * 60 + 15) times.nachts = clock(Math.max(minutes(quiet.from) - 60, minutes(times.abends) + 60));
  return times;
}
/** Liegt der Beginn in der Ruhezeit, erscheint der Satz dort nicht mehr. */
export const asleep = (from, quiet) => !!quiet?.from && !!quiet?.to && quiet.from !== quiet.to && (quiet.from < quiet.to ? from >= quiet.from && from < quiet.to : from >= quiet.from || from < quiet.to);

/** Formular zu einem Element. mode: 'fixed' | 'parts' | 'daily'. only: Vorlage, deren Bild nur zu einer Tageszeit passt. */
export function readGreeting(el, { quiet } = {}) {
  const p = el.properties || {}; const only = sayFor(p.askPart) ? p.askPart : ''; const variants = Array.isArray(p.variants) ? p.variants : [];
  const times = partTimes(quiet); const parts = {}; const other = [];
  for (const key of Object.keys(PARTS)) parts[key] = { from: times[key], texts: '' };
  let daily = '';
  for (const v of variants) { const texts = lines([...(v.texts || []), v.text || ''].join('\n')).join('\n'); if (v.part === 'taeglich') daily = texts; else if (parts[v.part]) parts[v.part] = { from: v.from, texts }; else other.push(v); }
  const occasions = Array.isArray(p.occasions) ? p.occasions : []; const born = occasions.find((o) => o.birthday);
  return { mode: variants.length ? (daily ? 'daily' : 'parts') : 'fixed', only, text: textOf(el), name: p.name || '', parts, daily, other, special: !variants.length || occasions.some((o) => !o.birthday), birthday: born?.on || '', useBirthdays: p.useBirthdays === true };
}
/** Beim ersten Umschalten: der bisherige Text bleibt der erste Satz seiner Tageszeit, der Rest sind Vorschläge. */
export function fillIn(g, tone = 'liebevoll') {
  const say = (key) => sayFor(key)[tone].join('\n');
  if (g.mode === 'daily' && !lines(g.daily).length) return { ...g, daily: [...new Set([...lines(g.text).slice(0, 1), ...(g.only ? sayFor(g.only)[tone] : [])])].join('\n') };
  if (g.mode === 'parts' && !Object.values(g.parts).some((x) => lines(x.texts).length)) return { ...g, parts: Object.fromEntries(Object.entries(g.parts).map(([key, x]) => [key, { ...x, texts: say(key) }])) };
  return g;
}
const plain = (text, name) => (name ? text.replace(/\{name\}/gi, name) : text.replace(/[ ,]*\{name\}/gi, '').replace(/^[ ,]+/, '')).replace(/ *\{(?:wochentag|weekday)\}/gi, '');

/** Abschnitte in Tagesfolge; jeder reicht bis zum nächsten, der Sätze hat. */
export function sections(g) {
  if (g.mode === 'daily') return lines(g.daily).length ? [{ part: 'taeglich', from: DAY, to: DAY, texts: lines(g.daily) }] : [];
  if (g.mode !== 'parts') return [];
  const used = Object.entries(g.parts).map(([part, x]) => ({ part, from: x.from, texts: lines(x.texts) })).filter((x) => x.texts.length && x.from).sort((a, b) => minutes(a.from) - minutes(b.from));
  return used.map((x, i) => ({ part: x.part, from: x.from, to: used[(i + 1) % used.length].from, texts: x.texts }));
}
export function writeGreeting(el, g) {
  const own = sections(g); const variants = [...own, ...(g.mode === 'fixed' ? [] : g.other)];
  if (!variants.length) return setText(setProps(el, { variants: undefined, occasions: undefined, useBirthdays: undefined, name: g.name.trim() || undefined }), g.text);
  const days = [...(g.birthday ? [{ on: g.birthday, birthday: true, texts: [birthdayText()] }] : []), ...(g.special ? occasions().map(([on, text]) => ({ on, texts: [text] })) : [])];
  // Der feste Satz bleibt für ältere Fassungen und solange die Uhr nicht gestellt ist.
  const text = g.text.trim() ? g.text : plain(own[0]?.texts[0] || '', g.name.trim());
  return setText(setProps(el, { variants, occasions: days.length ? days : undefined, useBirthdays: g.useBirthdays || undefined, name: g.name.trim() || undefined }), text);
}
/** Bilder, die zu einer Tageszeit gehören (shown.part), wechseln mit den Zeiten des Grußes. */
export function followParts(elements, g) {
  const times = Object.entries(g.parts).map(([part, x]) => ({ part, from: x.from })).sort((a, b) => minutes(a.from) - minutes(b.from));
  return elements.map((el) => { const i = times.findIndex((x) => x.part === el.properties?.shown?.part); return i < 0 ? el : setProps(el, { shown: { ...el.properties.shown, from: times[i].from, to: times[(i + 1) % times.length].from } }); });
}
/** Zwei Abschnitte mit gleichem Beginn: Einer käme nie dran. */
export function clash(g) { const seen = new Map(); for (const [key, x] of Object.entries(g.parts)) { if (!lines(x.texts).length) continue; if (seen.has(x.from)) return [seen.get(x.from), key]; seen.set(x.from, key); } return null; }

const monthDay = (d) => `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const feasts = (g) => [...(g.special ? occasions().map(([on]) => on) : []), g.birthday, ...(g.useBirthdays ? g.listDays || [] : [])];
export const isFeast = (g, now = new Date()) => feasts(g).includes(monthDay(now));
/** Zeitpunkt für die Vorschau eines Abschnitts: heute, an Festtagen der nächste gewöhnliche Tag, sonst sähe man seine Sätze nicht. */
export function momentOf(from, g, now = new Date()) { const d = new Date(now); d.setHours(0, minutes(from) + 5, 0, 0); while (isFeast(g, d)) d.setDate(d.getDate() + 1); return d.toISOString(); }
