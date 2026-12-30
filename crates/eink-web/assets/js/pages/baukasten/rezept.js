// Baukasten: aus Aufteilung, Inhalten und Stil wird eine Seite, und aus der Seite wieder das Rezept.
// Das Rezept steckt vollständig in `properties` der Elemente (layoutId, styleId, slot, part, cellKind).
// Ein Feld ist { kind, parts: { name: Element } }. Umbauen setzt nur Lage und Aussehen neu; Inhalte und
// Unbekanntes am Element bleiben. Was gerade keinen Platz hat, bleibt unsichtbar auf der Seite liegen (shelf).
import { kindOf } from '../catalog.js';
import { followPlace, usesPlace } from '../model.js';
import { photoProps } from './felder.js';
import { FIRST, KINDS } from './inhalte.js';
import { borders, cellsOf, merge, split } from './raster.js';
import { styleOf } from './stile.js';

const LOOK = ['fontSize', 'fontFamily', 'fontWeight', 'fontStyle', 'textAlign', 'verticalAlign', 'color', 'onColor', 'minFontSize', 'fit', 'layout', 'maxEvents', 'maxItems', 'days', 'askMax', 'layoutId', 'styleId', 'slot', 'part', 'cellKind', 'shelf'];
const FRAME = 'rahmen'; // Grund, Linien, Karten
const SHELF = 'ablage';
const shape = (part, x, y, width, height, fill, color, more = {}) => ({ part, type: 'shape', x: Math.round(x), y: Math.round(y), width: Math.round(width), height: Math.round(height), rotation: 0, properties: { fill, stroke: fill, strokeWidth: 0, rx: 0, ry: 0, ...(color ? { onColor: { fill: color, stroke: color } } : {}), ...more } });

/** Leicht schief um die Mitte des Felds; große und kleine Felder nach verschiedenen Seiten. */
function tilt(e, c) { const g = c.w * c.h > 150000 ? -1.5 : 2; const a = (g * Math.PI) / 180; const mx = c.x + c.w / 2; const my = c.y + c.h / 2; const dx = e.x - mx; const dy = e.y - my; return { ...e, x: Math.round(mx + dx * Math.cos(a) - dy * Math.sin(a)), y: Math.round(my + dx * Math.sin(a) + dy * Math.cos(a)), rotation: (g + 360) % 360 }; }
/** Fläche eines Felds und der Platz für seinen Inhalt. */
function room(cell, style, bleed) {
  const card = style.line === 'karte'; const gap = card ? 10 : 0;
  const plate = { x: cell.x + (cell.x ? gap / 2 : gap), y: cell.y + (cell.y ? gap / 2 : gap), w: 0, h: 0 };
  plate.w = cell.x + cell.w - (cell.x + cell.w < 800 ? gap / 2 : gap) - plate.x; plate.h = cell.y + cell.h - (cell.y + cell.h < 480 ? gap / 2 : gap) - plate.y;
  const pad = bleed ? (style.photoFrame ? 30 : 0) : Math.min(style.pad, plate.h * 0.14 + 4);
  return { plate, inner: { x: plate.x + pad, y: plate.y + pad, w: plate.w - 2 * pad, h: plate.h - 2 * pad } };
}
const plateOf = (style, i) => (style.plates ? style.plates[i % style.plates.length] : null);

/** Frische Elemente eines Felds, noch ohne übernommenen Inhalt. */
function fresh(cell, kind, style, plateIndex, tags) {
  const def = KINDS[kind]; const { inner } = room(cell, style, def.bleed); const plate = def.bleed ? null : plateOf(style, plateIndex);
  const ink = plate?.ink || style.ink; const paper = plate || style.line === 'karte';
  return def.build(inner, style).map((t) => {
    const p = { ...t.props };
    if (p.fontSize) {
      if (style.bigger && !t.plainFont) p.fontSize = Math.round(p.fontSize * style.bigger);
      const font = t.plainFont || t.boxes ? (style.font === 'Times New Roman' ? style.font : undefined) : t.title && style.title ? style.title : style.font;
      if (font) p.fontFamily = font;
      if (t.title && style.bold && style.font !== 'Eink Rund') p.fontWeight = 'bold';
      p.color = ink; const color = plate ? plate.inkColor : t.title && !paper ? style.accent : t.title ? style.accent : null;
      const accent = plate ? null : style.accent;
      if (color && color !== ink) p.onColor = { color };
      else if (accent && ['widget_calendar', 'widget_progress', 'widget_timer', 'widget_holidays'].includes(t.type)) p.onColor = { headerColor: accent, accentColor: accent };
    }
    Object.assign(p, tags, { slot: `feld-${cell.id}`, part: t.part, cellKind: kind });
    const made = { part: t.part, type: t.type, x: Math.round(t.x), y: Math.round(t.y), width: Math.round(t.width), height: Math.round(t.height), rotation: 0, off: !!t.off, properties: p };
    return t.photo && style.photoFrame ? tilt(made, cell) : made;
  });
}
/** Alter Inhalt in neuer Lage. Fehlt dort eine Angabe, ist das eine Antwort (ein Foto statt wechselnder): Die Vorgabe kommt nicht zurück. */
function adopt(old, now) {
  const properties = { ...old.properties };
  for (const key of LOOK) if (key in now.properties) properties[key] = now.properties[key]; else delete properties[key];
  return { ...old, type: old.type, x: now.x, y: now.y, width: now.width, height: now.height, rotation: now.rotation, visible: !now.off, properties };
}
const blank = (id, t) => ({ id, type: t.type, x: t.x, y: t.y, width: t.width, height: t.height, rotation: t.rotation || 0, zIndex: 0, locked: false, visible: !t.off, groupId: null, properties: t.properties });

function frame(cells, recipe, style, tags) {
  const out = [shape('grund', 0, 0, 800, 480, style.ground, style.groundColor)];
  const isPhoto = (c) => KINDS[recipe.cells[c.id]?.kind || 'empty'].bleed;
  let n = 0;
  const plateIndex = {};
  for (const c of cells) {
    if (isPhoto(c)) continue;
    plateIndex[c.id] = n; const plate = plateOf(style, n++);
    if (plate) out.push(shape(`flaeche-${c.id}`, c.x, c.y, c.w, c.h, plate.fill, plate.color));
  }
  if (style.line === 'karte') for (const c of cells) { const { plate } = room(c, style); if (!isPhoto(c)) out.push(shape(`karte-${c.id}`, plate.x, plate.y, plate.w, plate.h, '#FFFFFF', null, { rx: 18, ry: 18 })); }
  if (style.photoFrame) for (const c of cells) if (isPhoto(c)) out.push(...[shape(`schatten-${c.id}`, c.x + 23, c.y + 24, c.w - 36, c.h - 36, '#AAAAAA'), shape(`rand-${c.id}`, c.x + 18, c.y + 18, c.w - 36, c.h - 36, '#FFFFFF', null, { stroke: '#000000', strokeWidth: 2 }), shape(`streifen-${c.id}`, c.x + c.w / 2 - 55, c.y + 8, 110, 30, '#AAAAAA', '#FFFF00')].map((e) => tilt(e, c)));
  const lines = ['linie', 'doppelt', 'strichel'].includes(style.line) ? borders(cells, isPhoto) : [];
  lines.forEach((b, i) => {
    const up = b.w === 0; const inset = 20; const long = (up ? b.h : b.w) - 2 * inset;
    const put = (part, shift, thick) => out.push(up ? shape(part, b.x + shift, b.y + inset, thick, long, style.ink, style.accent) : shape(part, b.x + inset, b.y + shift, long, thick, style.ink, style.accent));
    if (style.line === 'linie') put(`linie-${i}`, -1, 3);
    if (style.line === 'doppelt') { put(`linie-${i}`, -3, 4); put(`fein-${i}`, 4, 1); }
    if (style.line === 'strichel') { const count = Math.floor((long + 14) / 34); const from = (up ? b.y : b.x) + inset + (long - (count * 34 - 14)) / 2; for (let k = 0; k < count; k++) out.push(up ? shape(`strich-${i}-${k}`, b.x - 2, from + k * 34, 4, 20, style.ink, style.accent, { rx: 2, ry: 2 }) : shape(`strich-${i}-${k}`, from + k * 34, b.y - 2, 20, 4, style.ink, style.accent, { rx: 2, ry: 2 })); }
  });
  for (const e of out) Object.assign(e.properties, tags, { slot: FRAME, part: e.part });
  return { shapes: out, plateIndex };
}

/** recipe: { layout, style, cells: { a: { kind, parts } }, shelf: [{ kind, parts }], foreign: [Elemente ohne Feld] } -> Elemente */
export function build(recipe) {
  const cells = cellsOf(recipe.layout); const style = styleOf(recipe.style); const tags = { layoutId: recipe.layout, styleId: recipe.style };
  const { shapes, plateIndex } = frame(cells, recipe, style, tags);
  const out = shapes.map((s) => blank(`bk-${s.part}`, s));
  const used = new Set([...out.map((e) => e.id), ...(recipe.foreign || []).map((e) => e.id)]);
  const free = (wish) => { let id = wish; for (let i = 2; used.has(id); i++) id = `${wish}-${i}`; used.add(id); return id; };
  const over = out.filter((e) => /^streifen-/.test(e.properties.part)); for (const e of over) out.splice(out.indexOf(e), 1);
  for (const c of cells) {
    const cell = recipe.cells[c.id] || { kind: 'empty', parts: {} };
    const now = fresh(c, cell.kind, style, plateIndex[c.id] || 0, tags);
    for (const t of now) { const old = cell.parts?.[t.part]; out.push(old ? { ...adopt(old, t), id: free(old.id) } : blank(free(`bk-${cell.kind}-${t.part}`), t)); }
    for (const [part, old] of Object.entries(cell.parts || {})) if (!now.some((t) => t.part === part)) out.push({ ...old, id: free(old.id), visible: false, properties: { ...old.properties, ...tags, slot: `feld-${c.id}`, part, cellKind: cell.kind } });
  }
  (recipe.shelf || []).slice(-8).forEach((cell, i) => { for (const [part, old] of Object.entries(cell.parts)) out.push({ ...old, id: free(old.id), visible: false, properties: { ...old.properties, ...tags, slot: `${SHELF}-${i}`, part, cellKind: cell.kind } }); });
  out.push(...over);
  out.forEach((e, i) => { e.zIndex = i + 1; });
  const top = out.length;
  return [...out, ...(recipe.foreign || []).map((e, i) => ({ ...e, zIndex: top + i + 1 }))];
}

/** Rezept aus einer Seite, oder null, wenn sie nicht aus dem Baukasten stammt. */
export function read(elements) {
  const tag = (elements || []).find((e) => e.properties?.layoutId && cellsOf(e.properties.layoutId))?.properties;
  if (!tag) return null;
  const recipe = { layout: tag.layoutId, style: tag.styleId, cells: {}, shelf: [], foreign: [] };
  const shelf = new Map();
  for (const e of elements) {
    const p = e.properties || {}; const [what, id] = String(p.slot || '').split(/-(.+)/);
    if (p.qrOf || (p.slot === FRAME && p.layoutId)) continue;
    const mine = p.cellKind && KINDS[p.cellKind] && p.part;
    if (mine && what === 'feld') { const cell = recipe.cells[id] ||= { kind: p.cellKind, parts: {} }; if (cell.kind === p.cellKind && !cell.parts[p.part]) { cell.parts[p.part] = e; continue; } }
    if (mine && what === SHELF) { const cell = shelf.get(id) || { kind: p.cellKind, parts: {} }; shelf.set(id, cell); cell.parts[p.part] = e; continue; }
    // Kopien und eigene Elemente aus dem freien Editor
    recipe.foreign.push(e);
  }
  recipe.shelf = [...shelf.values()];
  for (const c of cellsOf(recipe.layout)) recipe.cells[c.id] ||= { kind: 'empty', parts: {} };
  return recipe;
}
const near = (a, b) => Math.abs(a - b) < 0.6;
/** Gleicher Wert, unabhängig von der Reihenfolge der Schlüssel: Der Rahmen speichert sie sortiert. */
const flat = (v) => JSON.stringify(v, (k, x) => (x && typeof x === 'object' && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort(([a], [b]) => (a < b ? -1 : 1))) : x));
/** Was im freien Editor an Lage oder Aussehen verändert wurde: { changed, removed, added }. Inhalte zählen nicht. */
export function handmade(elements) {
  const recipe = read(elements); if (!recipe) return { changed: 0, removed: 0, added: 0 };
  const want = new Map(build(recipe).map((e) => [e.id, e])); const have = new Map(elements.filter((e) => !e.properties?.qrOf).map((e) => [e.id, e]));
  let changed = 0; let removed = 0;
  for (const [id, w] of want) {
    const e = have.get(id); if (recipe.foreign.includes(e) || recipe.foreign.some((f) => f.id === id)) continue;
    if (!e) { removed++; continue; }
    const look = LOOK.concat(e.type === 'shape' ? ['fill', 'stroke', 'strokeWidth', 'rx', 'ry'] : []);
    if (!['x', 'y', 'width', 'height'].every((k) => near(e[k], w[k])) || !near(e.rotation || 0, w.rotation || 0) || (e.visible !== false) !== (w.visible !== false) || look.some((k) => flat(e.properties[k]) !== flat(w.properties[k]))) changed++;
  }
  return { changed, removed, added: recipe.foreign.length };
}

/* --- Umbauen: jede Funktion liefert ein neues Rezept --- */
const copy = (r) => ({ ...r, cells: { ...r.cells }, shelf: [...(r.shelf || [])] });
const hasParts = (cell) => cell && cell.kind !== 'empty' && Object.keys(cell.parts || {}).length > 0;
const store = (r, cell) => { if (hasParts(cell)) r.shelf.push(cell); };
/** Holt den zuletzt abgelegten Inhalt dieser Art zurück. */
const fetch = (r, kind) => { const i = r.shelf.findLastIndex((c) => c.kind === kind); return i < 0 ? { kind, parts: {} } : r.shelf.splice(i, 1)[0]; };

export function setKind(recipe, id, kind) { if (recipe.cells[id]?.kind === kind) return recipe; const r = copy(recipe); store(r, r.cells[id]); r.cells[id] = kind === 'empty' ? { kind, parts: {} } : fetch(r, kind); return r; }
export function swap(recipe, a, b) { const r = copy(recipe); [r.cells[a], r.cells[b]] = [r.cells[b], r.cells[a]]; return r; }
export const setStyle = (recipe, style) => ({ ...recipe, style });
/** Neue Aufteilung: Felder behalten der Reihe nach ihren Inhalt, Überzähliges kommt in die Ablage und von dort zurück. */
export function setLayout(recipe, layout) {
  const r = copy(recipe); const before = cellsOf(recipe.layout).map((c) => c.id); const after = cellsOf(layout).map((c) => c.id);
  const filled = before.map((id) => r.cells[id]).filter((c) => c && c.kind !== 'empty');
  r.layout = layout; r.cells = {};
  for (const id of after) r.cells[id] = filled.shift() || r.shelf.pop() || null;
  // Was nicht mehr passt, der Reihe nach ablegen, sodass das Wichtigste zuerst zurückkommt
  for (const cell of filled.reverse()) if (hasParts(cell)) r.shelf.push(cell);
  const taken = new Set(Object.values(r.cells).filter(Boolean).map((c) => c.kind));
  for (const id of after) if (!r.cells[id]) { const kind = FIRST.find((k) => !taken.has(k)) || 'empty'; taken.add(kind); r.cells[id] = { kind, parts: {} }; }
  return r;
}
export function mergeCells(recipe, a, b) { const [keep, gone] = [a, b].sort(); const r = copy(recipe); const first = r.cells[a]?.kind === 'empty' ? b : a; store(r, r.cells[first === a ? b : a]); r.cells[keep] = r.cells[first]; delete r.cells[gone]; r.layout = merge(r.layout, a, b); return r; }
export function splitCells(recipe) { const r = copy(recipe); const had = new Set(cellsOf(r.layout).map((c) => c.id)); r.layout = split(r.layout); for (const c of cellsOf(r.layout)) if (!had.has(c.id)) r.cells[c.id] = r.shelf.pop() || { kind: 'empty', parts: {} }; return r; }

/** Nach dem Umbau: Elemente neu bauen und die neuen Teile mit Bekanntem füllen. */
export function rebuild(recipe, known = {}) {
  const elements = build(recipe);
  return elements.map((e) => {
    const p = e.properties;
    if (usesPlace(e) && known.place && (p.latitude === undefined || p.latitude === '')) return followPlace(e, known.place);
    if (e.type === 'widget_calendar' && !p.icalUrl && known.calendar) return { ...e, properties: { ...p, icalUrl: known.calendar } };
    if (e.type === 'widget_holidays' && known.state && p.state === 'DE') return { ...e, properties: { ...p, state: known.state } };
    if (kindOf(e) === 'image' && p.source?.kind === 'album' && !p.image && known.photo) return { ...e, properties: { ...p, ...photoProps({ ...p.source, first: known.photo.first }) } };
    return e;
  });
}
export const start = (layout, style = 'klar') => setLayout({ layout: 'ganz', style, cells: { a: { kind: 'empty', parts: {} } }, shelf: [], foreign: [] }, layout);
/** Eine Seite aus dem Baukasten für die Vorschau der Stile oder Aufteilungen. */
export const sample = (layout, style) => build(start(layout, style));
