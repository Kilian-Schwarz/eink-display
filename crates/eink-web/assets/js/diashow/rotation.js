// Regeln der Diashow, ohne Dokument und Netz. Welches Foto wann dran ist, rechnet eink-render (page.rs, pick) genauso;
// Test mit Werten aus dem Rust-Programm: .test/rotation.test.mjs
import { wallNow } from '../plan/model.js';
import { isVisible, paintOrder, setProps } from '../pages/model.js';

export const ALL = 'alle';
export const EVERY = [[1440, 'Jeden Tag'], [180, 'Alle 3 Stunden'], [60, 'Jede Stunde'], [10080, 'Jede Woche']];
export const ORDERS = [['shuffle', 'Gemischt'], ['date', 'Älteste zuerst'], ['name', 'Nach Dateiname']];
export const DEFAULTS = { album: ALL, every: 1440, order: 'shuffle' };

/** "Jeden Tag", "Alle 45 Minuten" */
export function everyText(m) {
  const known = EVERY.find(([n]) => n === m);
  if (known) return known[1];
  if (m % 1440 === 0) return `Alle ${m / 1440} Tage`;
  if (m === 720) return 'Zweimal am Tag';
  return m % 60 === 0 ? `Alle ${m / 60} Stunden` : `Alle ${m} Minuten`;
}

const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
/** Sichtbare Fotos eines Albums in fester Reihenfolge; ein gelöschtes Album ist leer. photos: Liste vom Rahmen. */
export function photosOf(id, { photos, albums }, order = 'name') {
  const names = id === ALL ? null : new Set(albums.find((a) => a.id === id)?.photos);
  const list = photos.filter((p) => !p.hidden && (!names || names.has(p.filename)));
  const taken = (p) => Date.parse(p.taken_at || p.uploaded_at) || 0;
  return list.sort((a, b) => (order === 'date' ? taken(a) - taken(b) : 0) || compare(a.filename, b.filename));
}

/** Minuten der Wanduhr seit 1970 (Vertrag 4.2). */
function wallMinutes(zone, now) {
  const { date, time } = wallNow(zone, now);
  return Date.parse(`${date}T${time}:00Z`) / 6e4;
}
export function nextChange(every, zone, now = new Date()) {
  const left = every - (wallMinutes(zone, now) % every);
  return new Date((Math.floor(now.getTime() / 6e4) + left) * 6e4);
}

const U64 = (1n << 64n) - 1n;
function shuffled(n, id, cycle) {
  let seed = 0xcbf29ce484222325n;
  const bytes = new Uint8Array(8);
  new DataView(bytes.buffer).setBigInt64(0, BigInt(cycle), true);
  for (const b of [...new TextEncoder().encode(id), ...bytes]) seed = ((seed ^ BigInt(b)) * 0x100000001b3n) & U64;
  const next = () => {
    seed = (seed + 0x9e3779b97f4a7c15n) & U64;
    let z = seed;
    z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & U64;
    z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & U64;
    return z ^ (z >> 31n);
  };
  const order = Array.from({ length: n }, (_, i) => i);
  for (let i = n - 1; i > 0; i--) { const k = Number(next() % BigInt(i + 1)); [order[i], order[k]] = [order[k], order[i]]; }
  return order;
}
/** Stelle (0..n-1) in der Liste aus photosOf, die in dieser Runde dran ist. */
export function position(n, { album, every, order, round, shift = 0 }) {
  const r = round + shift;
  const cycle = Math.floor(r / n);
  const at = r - cycle * n;
  if (order === 'date' || order === 'name' || order === 'listed') return at;
  const list = shuffled(n, album, cycle);
  if (n > 1 && list[0] === shuffled(n, album, cycle - 1).at(-1)) [list[0], list[1]] = [list[1], list[0]];
  return list[at];
}
export const roundAt = (every, zone, now = new Date()) => Math.floor(wallMinutes(zone, now) / every);

/** Mehrere Felder mit demselben Album: Das zweite zeigt das übernächste Foto. Zählweise wie der Renderer. */
export const sharing = (elements, el) => paintOrder(elements).filter((x) => isVisible(x) && x.type === 'image' && x.properties?.source?.album === el.properties.source.album);

/** Stand eines Diashow-Felds: { photos, at, photo, next, gone, fields } */
export function slideState(el, elements, context, zone, now = new Date()) {
  const { album, everyMinutes = 180, order = 'shuffle' } = el.properties.source;
  const photos = photosOf(album, context, order);
  const fields = sharing(elements, el);
  const shift = Math.max(0, fields.findIndex((x) => x.id === el.id));
  const at = photos.length ? position(photos.length, { album, every: everyMinutes, order, round: roundAt(everyMinutes, zone, now), shift }) : -1;
  return { photos, at, photo: photos[at] || null, next: nextChange(everyMinutes, zone, now), gone: album !== ALL && !context.albums.some((a) => a.id === album), fields };
}

/** Warum die Diashow gerade nicht wechselt oder doppelt zeigt; null = alles in Ordnung. */
export function slideNote(state) {
  if (state.gone) return { kind: 'warning', text: 'Diese Fotosammlung wurde gelöscht. Bis du andere Fotos wählst, bleibt ein Foto stehen.' };
  if (!state.photos.length) return { kind: 'warning', text: 'Hier ist kein sichtbares Foto dabei. Wähle andere Fotos oder füge welche hinzu.' };
  if (state.photos.length === 1) return { kind: 'info', text: 'Es ist nur ein Foto dabei, darum wechselt nichts. Nimm weitere dazu.' };
  const timing = (x) => `${x.properties.source.everyMinutes ?? 180}|${x.properties.source.order ?? 'shuffle'}`;
  if (state.fields.length > state.photos.length) return { kind: 'info', text: `${state.fields.length} Felder teilen sich ${state.photos.length} Fotos. Einige zeigen darum dasselbe.` };
  if (new Set(state.fields.map(timing)).size > 1) return { kind: 'info', text: 'Mehrere Felder nutzen dieselben Fotos, wechseln aber verschieden. Mit gleichem Wechsel und gleicher Reihenfolge zeigen sie verschiedene Fotos.' };
  return null;
}

// Ausschnitt und Regler, die nur zum bisherigen Foto passen. In der Diashow gelten die Angaben des jeweiligen Fotos.
const OWN = ['image', 'src', 'cropX', 'cropY', 'cropW', 'cropH', 'adjust', 'resizeMode'];
const none = Object.fromEntries(OWN.map((key) => [key, undefined]));

/** Ein Foto -> wechselnde Fotos. Das bisherige liegt samt Ausschnitt unter "single" und bleibt das Ersatzbild. */
export function toSlides(el, source, first = '') {
  const p = el.properties || {};
  const before = Object.fromEntries(OWN.filter((key) => p[key] !== undefined).map((key) => [key, p[key]]));
  const image = p.image || p.src || '';
  return setProps(el, { ...none, image: image || first, resizeMode: p.resizeMode === 'contain' ? 'contain' : 'cover', source, slides: undefined, single: image ? before : undefined });
}
/** Zurück zu einem Foto: das von vorher, sonst das gerade gezeigte. Die Einstellungen der Diashow bleiben gemerkt. */
export function toSingle(el, shown = '') {
  const p = el.properties;
  return setProps(el, p.single ? { ...none, ...p.single, source: undefined, slides: p.source, single: undefined } : { source: undefined, slides: p.source, image: shown || p.image || '' });
}
/** Für die Vorschau: dieses Feld zeigt genau dieses Foto. Wird nie gespeichert. */
export const withPeek = (elements, peek) => (peek.size ? elements.map((el) => (peek.has(el.id) && el.properties?.source ? setProps(el, { source: undefined, image: peek.get(el.id) }) : el)) : elements);

/** Folgen eines Takts, nur mit bekannten Werten. color: Farbdisplay; perDay: Zähler des Rahmens. */
export function costText(every, { color = false, perDay = null } = {}) {
  if (every >= 1440) return null;
  const n = Math.round(1440 / every);
  const now = perDay >= 1 ? ` Bisher sind es im Schnitt ${Math.round(perDay)} ganze Bilder am Tag.` : '';
  return `Das sind bis zu ${n} neue Bilder am Tag. ${color ? 'Dein Farbdisplay flackert bei jedem rund 22 Sekunden. ' : 'Bei jedem flackert das Display kurz. '}Jedes neue Bild nutzt es ein wenig ab.${now}`;
}

/** "Diashow", "Diashow 2" … */
export function freeName(name, taken) {
  const used = new Set(taken.map((x) => x.toLowerCase()));
  let next = name;
  for (let i = 2; used.has(next.toLowerCase()); i++) next = `${name} ${i}`;
  return next;
}
