// Texte nach Tageszeit: feste Sätze zum Vorschlagen und die Übersetzung zwischen Formular und Element.
// Im Element: variants [{ part, from, to, texts }], occasions [{ on, texts }], name; text bleibt der Satz für alles andere.
// Reine Funktionen und Daten. Welcher Satz gerade gilt, entscheidet nur der Rahmen (eink-render, daytime.rs).
import { setProps, setText, textOf } from './model.js';

export const TONES = [{ value: 'schlicht', label: 'Schlicht' }, { value: 'liebevoll', label: 'Liebevoll' }, { value: 'lustig', label: 'Lustig' }];
/** Reihenfolge wie am Tag. from ist die Vorgabe, einstellbar. */
export const PARTS = {
  morgens: { label: 'Morgens', from: '05:00', say: {
    schlicht: ['Guten Morgen, {name}', 'Hab einen guten Tag', 'Schönen {wochentag}'], liebevoll: ['Guten Morgen, {name}', 'Schön, dass du da bist', 'Heute wird ein guter Tag'], lustig: ['Erst mal Kaffee', 'Schon wach, {name}?', 'Moin, moin'] } },
  mittags: { label: 'Mittags', from: '11:00', say: {
    schlicht: ['Guten Mittag, {name}', 'Mahlzeit', 'Zeit für eine Pause'], liebevoll: ['Lass es dir schmecken', 'Hast du schon gegessen?', 'Mach mal Pause, {name}'], lustig: ['Was gibt es Leckeres?', 'Halbzeit!', 'Der Magen hat das Wort'] } },
  nachmittags: { label: 'Nachmittags', from: '14:00', say: {
    schlicht: ['Schönen Nachmittag', 'Hallo, {name}', 'Schönen {wochentag} noch'], liebevoll: ['Ich denk an dich', 'Schön, dich zu sehen', 'Hallo, {name}'], lustig: ['Zeit für Kuchen', 'Fast geschafft', 'Kaffee, die zweite'] } },
  abends: { label: 'Abends', from: '18:00', say: {
    schlicht: ['Guten Abend, {name}', 'Schönen Feierabend', 'Schönen Abend'], liebevoll: ['Hast du schon gegessen?', 'Schön, dass du zu Hause bist', 'Mach es dir gemütlich, {name}'], lustig: ['Füße hoch!', 'Das Sofa wartet, {name}', 'Feierabend!'] } },
  nachts: { label: 'Nachts', from: '22:00', say: {
    schlicht: ['Gute Nacht, {name}', 'Schlaf gut', 'Bis morgen'], liebevoll: ['Gute Nacht, {name}', 'Träum was Schönes', 'Bis morgen, ich freu mich'], lustig: ['Licht aus, {name}', 'Ab in die Federn', 'Schäfchen zählen: eins, zwei …'] } },
};
/** Für Vorlagen, deren Bild nur an diesen Tagen passt. */
const ONLY = {
  sonntag: { schlicht: ['Schönen Sonntag', 'Heute ist Sonntag', 'Einen ruhigen Tag'], liebevoll: ['Schönen Sonntag, {name}', 'Bleib ruhig noch liegen', 'Heute gibt es Brötchen'], lustig: ['Sonntag: nichts tun', 'Heute bleibt der Wecker still', 'Erst mal umdrehen'] },
  wochenende: { schlicht: ['Schönes Wochenende', 'Endlich Wochenende', 'Zwei freie Tage'], liebevoll: ['Schönes Wochenende, {name}', 'Jetzt ist Zeit für uns', 'Endlich ausschlafen'], lustig: ['Wochenende!', 'Der Wecker hat frei', 'Plan für heute: keiner'] },
};
export const sayFor = (key) => PARTS[key]?.say || ONLY[key];
export const OCCASIONS = [['12-24', 'Frohe Weihnachten, {name}'], ['12-25', 'Frohe Weihnachten, {name}'], ['12-26', 'Frohe Weihnachten, {name}'], ['12-31', 'Guten Rutsch, {name}'], ['01-01', 'Frohes neues Jahr, {name}'], ['easter', 'Frohe Ostern, {name}']];
const BIRTHDAY = 'Alles Gute zum Geburtstag, {name}!';
export const DAY = '05:00'; // Hier beginnt der neue Tag für „Jeden Tag ein anderer“

const minutes = (t) => Number(t.slice(0, 2)) * 60 + Number(t.slice(3));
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
const plain = (text, name) => (name ? text.replace(/\{name\}/gi, name) : text.replace(/[ ,]*\{name\}/gi, '').replace(/^[ ,]+/, '')).replace(/ *\{wochentag\}/gi, '');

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
  const occasions = [...(g.birthday ? [{ on: g.birthday, birthday: true, texts: [BIRTHDAY] }] : []), ...(g.special ? OCCASIONS.map(([on, text]) => ({ on, texts: [text] })) : [])];
  // Der feste Satz bleibt für ältere Fassungen und solange die Uhr nicht gestellt ist.
  const text = g.text.trim() ? g.text : plain(own[0]?.texts[0] || '', g.name.trim());
  return setText(setProps(el, { variants, occasions: occasions.length ? occasions : undefined, useBirthdays: g.useBirthdays || undefined, name: g.name.trim() || undefined }), text);
}
/** Bilder, die zu einer Tageszeit gehören (shown.part), wechseln mit den Zeiten des Grußes. */
export function followParts(elements, g) {
  const times = Object.entries(g.parts).map(([part, x]) => ({ part, from: x.from })).sort((a, b) => minutes(a.from) - minutes(b.from));
  return elements.map((el) => { const i = times.findIndex((x) => x.part === el.properties?.shown?.part); return i < 0 ? el : setProps(el, { shown: { ...el.properties.shown, from: times[i].from, to: times[(i + 1) % times.length].from } }); });
}
/** Zwei Abschnitte mit gleichem Beginn: Einer käme nie dran. */
export function clash(g) { const seen = new Map(); for (const [key, x] of Object.entries(g.parts)) { if (!lines(x.texts).length) continue; if (seen.has(x.from)) return [seen.get(x.from), key]; seen.set(x.from, key); } return null; }

const monthDay = (d) => `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
const feasts = (g) => [...(g.special ? OCCASIONS.map(([on]) => on) : []), g.birthday, ...(g.useBirthdays ? g.listDays || [] : [])];
export const isFeast = (g, now = new Date()) => feasts(g).includes(monthDay(now));
/** Zeitpunkt für die Vorschau eines Abschnitts: heute, an Festtagen der nächste gewöhnliche Tag, sonst sähe man seine Sätze nicht. */
export function momentOf(from, g, now = new Date()) { const d = new Date(now); d.setHours(0, minutes(from) + 5, 0, 0); while (isFeast(g, d)) d.setDate(d.getDate() + 1); return d.toISOString(); }
