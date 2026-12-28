// Eine Seite als Daten: ändern, ohne etwas zu verlieren, das diese Oberfläche nicht kennt.
// Alle Funktionen liefern Neues und lassen die Eingabe unberührt.
import { isMark } from '../core/marken.js';
import { memoriesOf } from '../diashow/erinnerungen.js';
import { ELEMENTS, countsUp, kindOf } from './catalog.js';
import { t, tDisplay } from '../core/sprache.js';

export const isVisible = (el) => el.visible !== false;
/** Was der Editor verändert und was Rückgängig betrifft. Alles andere am Design bleibt unberührt. */
export const content = ({ name, canvas, elements }) => ({ name, canvas, elements });
export const withContent = (design, part) => ({ ...design, ...part });
/** Zeichenreihenfolge wie im Rahmen: zIndex, bei Gleichstand Platz in der Liste. Vorderstes zuletzt. */
export const paintOrder = (elements) => elements.map((el, i) => ({ el, i })).sort((a, b) => (a.el.zIndex || 0) - (b.el.zIndex || 0) || a.i - b.i).map(({ el }) => el);
export const pick = (elements, ids) => { const set = new Set(ids); return elements.filter((el) => set.has(el.id)); };

/** Ändert nur die genannten Elemente. fn(el) liefert das neue Element. */
export const update = (elements, ids, fn) => { const set = new Set(ids); return elements.map((el) => (set.has(el.id) ? fn(el) : el)); };
/** Ersetzt Elemente durch gleichnamige aus der Liste. */
export const replace = (elements, changed) => { const by = new Map(changed.map((el) => [el.id, el])); return elements.map((el) => by.get(el.id) || el); };
/** Setzt Einstellungen eines Elements; undefined entfernt sie. */
export function setProps(el, change) {
  const properties = { ...el.properties };
  for (const [key, value] of Object.entries(change)) if (value === undefined) delete properties[key]; else properties[key] = value;
  return { ...el, properties };
}
/** Ältere Seiten führen den Text unter "content". Gelesen wird zuerst "text", geschrieben, wo er steht. */
export const textOf = (el) => String(el.properties?.text || el.properties?.content || '');
export function setText(el, value) {
  const has = (key) => el.properties && key in el.properties;
  return setProps(el, { ...(has('text') || !has('content') ? { text: value } : {}), ...(has('content') ? { content: value } : {}) });
}

export function freeId(elements, make) { const used = new Set(elements.map((el) => el.id)); let id; do id = `el-${make()}`; while (used.has(id)); return id; }

/** Neues Element in der Mitte, vor allen anderen; liegt dort schon etwas genauso, etwas versetzt. */
export function create(type, elements, canvas, makeId, properties = {}) {
  const kind = ELEMENTS[type];
  const [width, height] = kind.size;
  let x = Math.round((canvas.width - width) / 2); let y = Math.round((canvas.height - height) / 2);
  while (elements.some((el) => Math.abs(el.x - x) < 4 && Math.abs(el.y - y) < 4) && x + width + 20 <= canvas.width && y + height + 20 <= canvas.height) { x += 20; y += 20; }
  return { id: freeId(elements, makeId), type, x, y, width, height, rotation: 0, zIndex: topIndex(elements) + 1, locked: false, visible: true, groupId: null, properties: structuredClone({ ...kind.start, ...properties }) };
}
const topIndex = (elements) => elements.reduce((max, el) => Math.max(max, el.zIndex || 0), 0);

/** Kopien liegen 20 Punkte versetzt über allem, in derselben Reihenfolge untereinander. */
export function duplicate(elements, ids, makeId) {
  const all = [...elements];
  let z = topIndex(elements);
  const added = paintOrder(pick(elements, ids)).map((el) => {
    const copy = { ...structuredClone(el), id: freeId(all, makeId), x: Math.round(el.x + 20), y: Math.round(el.y + 20), zIndex: ++z, locked: false };
    all.push(copy);
    return copy;
  });
  return { elements: all, ids: added.map((el) => el.id) };
}
/** Gesperrtes bleibt stehen. */
export function remove(elements, ids) {
  const set = new Set(ids);
  const kept = elements.filter((el) => !set.has(el.id) || el.locked);
  return { elements: kept, locked: kept.filter((el) => set.has(el.id)).map((el) => el.id) };
}
/** to: 'front' | 'back' | 'up' | 'down'. Vergibt zIndex nur neu, wenn sich die Reihenfolge ändert. */
export function reorder(elements, ids, to) {
  const order = paintOrder(elements);
  const set = new Set(ids);
  const next = [...order];
  if (to === 'front' || to === 'back') {
    const chosen = order.filter((el) => set.has(el.id)); const rest = order.filter((el) => !set.has(el.id));
    next.splice(0, next.length, ...(to === 'front' ? [...rest, ...chosen] : [...chosen, ...rest]));
  } else {
    const step = to === 'up' ? 1 : -1;
    for (let i = to === 'up' ? next.length - 2 : 1; i >= 0 && i < next.length; i -= step) {
      const other = i + step;
      if (set.has(next[i].id) && !set.has(next[other].id)) [next[i], next[other]] = [next[other], next[i]];
    }
  }
  if (next.every((el, i) => el === order[i])) return elements;
  const z = new Map(next.map((el, i) => [el.id, i + 1]));
  return elements.map((el) => (el.zIndex === z.get(el.id) ? el : { ...el, zIndex: z.get(el.id) }));
}
export const canReorder = (elements, ids, to) => reorder(elements, ids, to) !== elements;

const short = (text, max = 28) => { const s = text.replace(/\s+/g, ' ').trim(); return s.length > max ? `${s.slice(0, max - 1).trimEnd()}…` : s; };
/** Name eines Elements nach seinem Inhalt, damit drei Texte nicht dreimal "Text" heißen. */
export function nameOf(el, { photos = {}, albums = [] } = {}) {
  const p = el.properties || {};
  const type = kindOf(el);
  const base = type === 'widget_timer' && countsUp(p) ? t('Counter') : ELEMENTS[type]?.name || t('Unknown element');
  if (type === 'text') return textOf(el).trim() ? t('{kind} “{name}”', { kind: base, name: short(textOf(el)) }) : base;
  if (type === 'image') {
    if (p.source?.kind === 'album') return p.source.album === 'alle' ? t('Slideshow, all photos') : memoriesOf(p.source.album) ? t('Memories') : t('Slideshow “{name}”', { name: short(albums.find((a) => a.id === p.source.album)?.name || t('unknown')) });
    const file = p.image || p.src;
    return file ? t('Photo “{short}”', { short: short(photos[file] || file) }) : base;
  }
  const detail = { widget_timer: p.label, widget_hass: p.label, widget_weather: p.locationName, widget_forecast: p.locationName, widget_umbrella: p.locationName }[type];
  return detail ? t('{kind} “{name}”', { kind: base, name: short(String(detail)) }) : base;
}

/* --- Ort: einmal für den ganzen Rahmen, Ausnahmen je Element --- */
const PLACE_TYPES = ['widget_weather', 'widget_forecast', 'widget_umbrella'];
/** Zweiter Ort einer Vorlage (slot "ort-2", …): bekommt eine eigene Frage und folgt nie dem Ort des Rahmens. */
export const secondPlace = (el) => /^ort-/.test(el.properties?.slot || '');
export const usesPlace = (el) => PLACE_TYPES.includes(kindOf(el));
const samePlace = (p, place) => Math.abs(Number(p.latitude) - place.lat) < 0.02 && Math.abs(Number(p.longitude) - place.lon) < 0.02;
/** 'frame' = Ort des Rahmens, 'own' = eigener Ort, 'none' = noch keiner */
export function placeState(el, place) {
  const p = el.properties || {};
  const has = p.latitude !== undefined && p.latitude !== '' && p.longitude !== undefined && p.longitude !== '';
  if (!has) return 'none';
  if (isMark(p.latitude)) return place && (p.usePlace || p.locationName === place.name) ? 'frame' : 'own';
  return place && samePlace(p, place) ? 'frame' : 'own';
}
/** usePlace merkt dem Element an, dass es dem Rahmen folgt; die Koordinaten stehen für ältere Fassungen dabei. */
export const followPlace = (el, place) => (place.lat === undefined ? el : setProps(el, { latitude: place.lat, longitude: place.lon, locationName: place.name, usePlace: true })); // unterwegs ist vom Ort des Rahmens nur der Name bekannt
export const ownPlace = (el, place) => setProps(el, { latitude: place.lat, longitude: place.lon, locationName: place.name, usePlace: undefined });
/** Neuer Ort des Rahmens: Wer ihm bisher folgte oder noch keinen Ort hatte, zieht mit; bewusst Abweichendes bleibt. */
export const movePlace = (elements, before, after) => elements.map((el) => (usesPlace(el) && !secondPlace(el) && (el.properties?.usePlace || placeState(el, before) !== 'own') ? followPlace(el, after) : el));
export const otherPlaces = (elements, place) => elements.filter((el) => usesPlace(el) && placeState(el, place) === 'own');

/** Kalenderadressen, die auf anderen Seiten schon benutzt werden. */
export function calendarsIn(designs) {
  const found = new Map();
  for (const d of designs) for (const el of d.elements || []) {
    if (el.type === 'widget_pickups') continue; // Der Müllkalender ist keiner für eigene Termine.
    const list = Array.isArray(el.properties?.calendars) ? el.properties.calendars : [];
    for (const link of [el.properties?.icalUrl, ...list.map((c) => c?.icalUrl), el.properties?.target?.icalUrl]) if (link && !isMark(link) && !found.has(link)) found.set(link, d.name);
  }
  return [...found].map(([link, page]) => ({ url: link, page }));
}
/** 'MM-TT' -> nächstes passendes Datum */
export function nextDay(md, now = new Date()) { if (!md) return ''; const iso = (y) => `${y}-${md}`; const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`; return iso(now.getFullYear()) >= today ? iso(now.getFullYear()) : iso(now.getFullYear() + 1); }
/** Neuer Zähler „seit einem Datum“. finishedText bleibt leer, damit eine ältere Fassung dort nichts Falsches zeigt. */
export const sinceProps = (label = tDisplay('together'), date = `${new Date().getFullYear() - 1}-06-01`) => ({ layout: 'days_only', label, target: { kind: 'since', date, unit: 'days' }, finishedText: '' });
/** Zieltag eines Countdowns als { day: 'JJJJ-MM-TT', time: 'hh:mm' }; ältere Seiten enthalten auch TT.MM.JJJJ. */
export function readTarget(text) {
  const m = /^\s*(?:(\d{4})-(\d{1,2})-(\d{1,2})|(\d{1,2})\.(\d{1,2})\.(\d{4}))(?:[T ]+(\d{1,2}:\d\d))?/.exec(text || '');
  if (!m) return null;
  const two = (n) => n.padStart(2, '0');
  return { day: m[1] ? `${m[1]}-${two(m[2])}-${two(m[3])}` : `${m[6]}-${two(m[5])}-${two(m[4])}`, time: m[7] ? m[7].padStart(5, '0') : '' };
}
/** Prüft eine Kalender- oder Feed-Adresse. Liefert einen Hinweis oder null. */
export function urlProblem(text, { calendar = false } = {}) {
  const value = String(text || '').trim();
  if (!value) return calendar ? t('Paste the address of your calendar.') : t('Paste an address.');
  let parsed;
  try { parsed = new URL(value); } catch { return t('This address is not complete. It starts with https://'); }
  if (!(calendar ? ['http:', 'https:', 'webcal:'] : ['http:', 'https:']).includes(parsed.protocol)) return t('The address must start with https://.');
  if (calendar && /(^|\.)calendar\.google\.com$/.test(parsed.hostname) && !parsed.pathname.includes('/ical/')) return t('This is the calendar’s web page. You need the “Secret address in iCal format” from the calendar settings.');
  return null;
}

/* --- Rückgängig --- */
/** push(stand, schlüssel): gleicher Schlüssel kurz hintereinander (Tippen, Pfeiltasten) wird ein Schritt. */
export function createUndo(first, { limit = 100, pause = 900, clock = () => Date.now() } = {}) {
  let list = [structuredClone(first)];
  let at = 0;
  let last = { key: null, time: 0 };
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  return {
    get canUndo() { return at > 0; },
    get canRedo() { return at < list.length - 1; },
    push(state, key = null) {
      if (same(state, list[at])) return false;
      const now = clock();
      const merge = key !== null && key === last.key && now - last.time < pause && at === list.length - 1 && at > 0;
      last = { key, time: now };
      if (merge) list[at] = structuredClone(state);
      else { list = [...list.slice(0, at + 1), structuredClone(state)].slice(-limit); at = list.length - 1; }
      return true;
    },
    undo() { last.key = null; if (at > 0) at--; return structuredClone(list[at]); },
    redo() { last.key = null; if (at < list.length - 1) at++; return structuredClone(list[at]); },
  };
}
