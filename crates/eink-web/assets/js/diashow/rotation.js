// Regeln der Diashow, ohne Dokument und Netz. Welches Foto wann dran ist, rechnet eink-render (page.rs, pick) genauso;
// Test mit Werten aus dem Rust-Programm: .test/rotation.test.mjs
import { wallNow } from '../core/format.js';
import { isVisible, paintOrder, setProps } from '../pages/model.js';
import { memories, memoriesOf, memoryDays } from './erinnerungen.js';
import { t } from '../core/sprache.js';

export const ALL = 'alle';
export const EVERY = [[1440, t('Every day')], [180, t('Every 3 hours')], [60, t('Every hour')], [10080, t('Every week')]];
export const ORDERS = [['shuffle', t('Shuffled')], ['date', t('Oldest first')], ['name', t('By file name')]];
export const DEFAULTS = { album: ALL, every: 1440, order: 'shuffle' };

/** "Jeden Tag", "Alle 45 Minuten" */
export function everyText(m) {
  const known = EVERY.find(([n]) => n === m);
  if (known) return known[1];
  if (m % 1440 === 0) return t('Every {n} days', { n: m / 1440 });
  if (m === 720) return t('Twice a day');
  return m % 60 === 0 ? t('Every {n} hours', { n: m / 60 }) : t('Every {m} minutes', { m });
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
export function wallMinutes(zone, now) {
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
const FRESH_MAX = 10;
/** Runden bis last, die neuen Fotos gehören. photos: [Runde, Zeit, Stelle], nach Zeit sortiert. */
function turnsOf(photos, last) {
  const out = []; const queue = [];
  let next = 0; let turn = -Infinity;
  for (;;) {
    if (!queue.length) {
      if (next >= photos.length) return out;
      turn = Math.max(turn, photos[next][0] + 1);
    }
    while (next < photos.length && photos[next][0] < turn) queue.push(photos[next++][2]);
    if (queue.length > FRESH_MAX) queue.splice(0, queue.length - FRESH_MAX);
    if (turn > last) return out;
    out.push([turn, queue.shift()]);
    turn++;
  }
}
/** Neue Fotos zuerst, jedes einmal. Gleiche Regel wie eink-core/src/fresh.rs. added: [[Runde, Zeit]] in Reihenfolge der Liste. */
export function freshFirst(added, round, ahead, mixed) {
  const known = added.map((_, i) => i).filter((i) => added[i][0] !== round); // Zukunft: falsche Uhr, gilt als alt
  const slot = round + ahead;
  const byTime = (list) => list.sort((a, b) => added[a][1] - added[b][1] || a - b);
  if (!known.length) return byTime(added.map((_, i) => i)).reverse()[ahead % added.length];
  const turns = turnsOf(byTime(known.filter((i) => added[i][0] < round)).map((i) => [...added[i], i]), slot);
  if (turns.at(-1)?.[0] === slot) return turns.at(-1)[1];
  const n = known.length;
  const recent = turns.filter(([t]) => slot - t < n).reverse();
  let pick = known[mixed(n, slot)];
  for (let k = 0; k < n; k++) {
    const hit = recent.find(([, i]) => i === pick);
    if (!hit) break;
    pick = known[mixed(n, hit[0])];
  }
  return pick;
}
/** Runde und Zeitpunkt des Hinzufügens, für position(). */
export const addedOf = (photos, every, zone) => photos.map((p) => { const at = new Date(Date.parse(p.uploaded_at) || 0); return [Math.floor(wallMinutes(zone, at) / every), at.getTime()]; });

/** Stelle (0..n-1) in der Liste aus photosOf, die in dieser Runde dran ist. Mit added (aus addedOf) kommen neue Fotos vorab. */
export function position(n, { album, every, order, round, shift = 0, added }) {
  if (added && !['date', 'name', 'listed'].includes(order)) return freshFirst(added, round, shift, (m, r) => position(m, { album, every, order, round: r }));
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

/** Stand eines Diashow-Felds: { photos, at, photo, next, gone, fields }, bei Erinnerungen dazu memory { fits, days, line, spare }. */
export function slideState(el, elements, context, zone, now = new Date()) {
  const { album, everyMinutes = 180, order = 'shuffle' } = el.properties.source;
  const memory = memoriesOf(album);
  const fits = memory ? memories(photosOf(ALL, context), zone, now) : [];
  const spare = memory && photosOf(memory.spare, context, order);
  const photos = fits.length ? fits.map((x) => x.photo) : spare?.length ? spare : photosOf(memory ? ALL : album, context, order);
  const rule = fits.length ? { album, order: 'shuffle' } : { album: memory?.spare ?? album, order };
  const fields = sharing(elements, el);
  const shift = Math.max(0, fields.findIndex((x) => x.id === el.id));
  const at = photos.length ? position(photos.length, { ...rule, every: everyMinutes, round: roundAt(everyMinutes, zone, now), shift, added: addedOf(photos, everyMinutes, zone) }) : -1;
  const known = (id) => id === ALL || context.albums.some((a) => a.id === id);
  return { photos, at, photo: photos[at] || null, next: nextChange(memory ? Math.min(everyMinutes, 1440) : everyMinutes, zone, now), gone: !memory && !known(album), fields, memory: memory && { fits: fits.length, days: memoryDays(photosOf(ALL, context), zone, now), line: memory.line ? fits[at]?.line || '' : '', spare: known(memory.spare) ? memory.spare : ALL } };
}

/** Warum die Diashow gerade nicht wechselt oder doppelt zeigt; null = alles in Ordnung. */
export function slideNote(state) {
  if (state.gone) return { kind: 'warning', text: t('This photo collection was deleted. One photo stays up until you choose other photos.') };
  if (!state.photos.length) return { kind: 'warning', text: t('There’s no visible photo here. Choose other photos or add some.') };
  if (state.memory && !state.memory.fits) return { kind: 'info', text: state.memory.days ? t('There’s no matching photo today. Until then the frame shows your backup photos.') : t('None of your photos match a day yet, so the frame shows your backup photos.') };
  if (state.photos.length === 1 && !state.memory) return { kind: 'info', text: t('There’s only one photo, so nothing changes. Add more.') };
  const timing = (x) => `${x.properties.source.everyMinutes ?? 180}|${x.properties.source.order ?? 'shuffle'}`;
  if (state.fields.length > state.photos.length) return { kind: 'info', text: t('{fields} spots share {photos} photos, so some show the same one.', { fields: state.fields.length, photos: state.photos.length }) };
  if (new Set(state.fields.map(timing)).size > 1) return { kind: 'info', text: t('Several spots use the same photos but change differently. With the same timing and order they show different photos.') };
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
  const flicker = color ? t('Your color display flickers for about 22 seconds each time.') : t('The display flickers briefly each time.');
  const parts = [t('That’s up to {n} new pictures a day.', { n }), flicker, t('Each new picture wears it a little.')];
  if (perDay >= 1) parts.push(t('So far it’s {n} full pictures a day on average.', { n: Math.round(perDay) }));
  return parts.join(' ');
}

/** "Diashow", "Diashow 2" … */
export function freeName(name, taken) {
  const used = new Set(taken.map((x) => x.toLowerCase()));
  let next = name;
  for (let i = 2; used.has(next.toLowerCase()); i++) next = `${name} ${i}`;
  return next;
}
