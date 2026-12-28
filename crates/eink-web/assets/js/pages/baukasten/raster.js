// Aufteilungen: Felder als Rechtecke auf 800 x 480. Reine Rechnung.
// Schreibweise einer Aufteilung mit zusammengelegten Feldern: "vier+a-b" (b gehört jetzt zu a).
import { t } from '../../core/sprache.js';
const W = 800; const H = 480;
const f = (id, x, y, w, h) => ({ id, x, y, w, h });
export const LAYOUTS = {
  'gross-links': { name: t('Big and narrow'), cells: [f('a', 0, 0, 500, H), f('b', 500, 0, 300, H)] },
  'gross-zwei': { name: t('Big and two small'), cells: [f('a', 0, 0, 470, H), f('b', 470, 0, 330, 240), f('c', 470, 240, 330, 240)] },
  'gross-streifen': { name: t('Big with strip'), cells: [f('a', 0, 0, W, 350), f('b', 0, 350, 400, 130), f('c', 400, 350, 400, 130)] },
  'gross-drei': { name: t('Big and three small'), cells: [f('a', 0, 0, 470, H), f('b', 470, 0, 330, 160), f('c', 470, 160, 330, 160), f('d', 470, 320, 330, 160)] },
  kopf: { name: t('Header and two spots'), cells: [f('a', 0, 100, 400, 380), f('b', 400, 100, 400, 380), f('c', 0, 0, W, 100)] },
  haelften: { name: t('Two halves'), cells: [f('a', 0, 0, 400, H), f('b', 400, 0, 400, H)] },
  spalten: { name: t('Three columns'), cells: [f('a', 0, 0, 266, H), f('b', 266, 0, 268, H), f('c', 534, 0, 266, H)] },
  'oben-zwei': { name: t('Wide and two below'), cells: [f('a', 0, 0, W, 240), f('b', 0, 240, 400, 240), f('c', 400, 240, 400, 240)] },
  'oben-drei': { name: t('Wide and three below'), cells: [f('a', 0, 0, W, 290), f('b', 0, 290, 266, 190), f('c', 266, 290, 268, 190), f('d', 534, 290, 266, 190)] },
  vier: { name: t('Four spots'), cells: [f('a', 0, 0, 400, 240), f('b', 400, 0, 400, 240), f('c', 0, 240, 400, 240), f('d', 400, 240, 400, 240)] },
  sechs: { name: t('Six spots'), cells: [f('a', 0, 0, 266, 240), f('b', 266, 0, 268, 240), f('c', 534, 0, 266, 240), f('d', 0, 240, 266, 240), f('e', 266, 240, 268, 240), f('f', 534, 240, 266, 240)] },
  ganz: { name: t('One spot'), cells: [f('a', 0, 0, W, H)] },
};
const parse = (code) => { const [id, ...pairs] = String(code || '').split('+'); return { id, pairs: pairs.map((p) => p.split('-')) }; };
/** Zusammen ein Rechteck? Dann dieses, sonst null. */
export function union(a, b) {
  const x = Math.min(a.x, b.x); const y = Math.min(a.y, b.y); const w = Math.max(a.x + a.w, b.x + b.w) - x; const h = Math.max(a.y + a.h, b.y + b.h) - y;
  return w * h === a.w * a.h + b.w * b.h ? { id: a.id, x, y, w, h } : null;
}
/** Felder einer Aufteilung samt Zusammenlegungen, oder null, wenn es sie nicht gibt. */
export function cellsOf(code) {
  // "gross-links" enthält selbst einen Strich, darum zählen Paare erst nach dem Plus.
  const { id, pairs } = parse(code);
  let cells = Object.hasOwn(LAYOUTS, id) ? LAYOUTS[id].cells.map((c) => ({ ...c })) : null;
  if (!cells) return null;
  for (const [a, b] of pairs) { const p = cells.find((c) => c.id === a); const q = cells.find((c) => c.id === b); const u = p && q && union(p, q); if (u) cells = cells.filter((c) => c !== q).map((c) => (c === p ? u : c)); }
  return cells;
}
export const layoutBase = (code) => parse(code).id;
/** Nachbarn, die sich mit dem Feld zu einem Rechteck verbinden lassen. */
export function partners(code, id) { const cells = cellsOf(code); const own = cells.find((c) => c.id === id); return own ? cells.filter((c) => c !== own && union(own, c)) : []; }
/** Das Feld mit dem kleineren Buchstaben bleibt. */
export const merge = (code, a, b) => `${code}+${[a, b].sort().join('-')}`;
export const canSplit = (code) => code.includes('+');
export const split = (code) => code.slice(0, code.lastIndexOf('+'));
const places = () => ({
  'links oben': t('top left'), 'links unten': t('bottom left'), 'links Mitte': t('middle left'), links: t('left'),
  'rechts oben': t('top right'), 'rechts unten': t('bottom right'), 'rechts Mitte': t('middle right'), rechts: t('right'),
  'Mitte oben': t('top center'), 'Mitte unten': t('bottom center'), Mitte: t('center'),
  oben: t('top'), unten: t('bottom'), '': t('whole page'),
});
/** Beschreibung für Knöpfe und Vorleseprogramme: "links oben". */
export function where({ x, y, w, h }) {
  const v = h >= H - 1 ? '' : y + h / 2 < H * 0.45 ? 'oben' : y + h / 2 > H * 0.55 ? 'unten' : 'Mitte';
  const u = w >= W - 1 ? '' : x + w / 2 < W * 0.45 ? 'links' : x + w / 2 > W * 0.55 ? 'rechts' : 'Mitte';
  return places()[[u, v].filter((x, i, l) => x && l.indexOf(x) === i).join(' ')];
}
/** Trennlinien zwischen benachbarten Feldern, außer an Feldern mit skip(feld): { x, y, w, h } mit Dicke 0 quer zur Linie, längs zusammengefasst. */
export function borders(cells, skip = () => false) {
  const out = [];
  for (const a of cells) for (const b of cells) {
    if (skip(a) || skip(b)) continue;
    if (a.x + a.w === b.x) { const y = Math.max(a.y, b.y); const e = Math.min(a.y + a.h, b.y + b.h); if (e > y) out.push({ x: b.x, y, w: 0, h: e - y }); }
    if (a.y + a.h === b.y) { const x = Math.max(a.x, b.x); const e = Math.min(a.x + a.w, b.x + b.w); if (e > x) out.push({ x, y: b.y, w: e - x, h: 0 }); }
  }
  for (let i = 0; i < out.length; i++) for (let j = i + 1; j < out.length; j++) {
    const [p, q] = [out[i], out[j]];
    if (p.w === 0 && q.w === 0 && p.x === q.x && (p.y + p.h === q.y || q.y + q.h === p.y)) { p.y = Math.min(p.y, q.y); p.h += q.h; out.splice(j, 1); j = i; } else if (p.h === 0 && q.h === 0 && p.y === q.y && (p.x + p.w === q.x || q.x + q.w === p.x)) { p.x = Math.min(p.x, q.x); p.w += q.w; out.splice(j, 1); j = i; }
  }
  return out;
}
