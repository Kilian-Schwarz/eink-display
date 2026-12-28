// Hilfe beim Gestalten: feste Regeln, gerechnet nur im Browser und nur, solange der Editor offen ist.
// check() liefert Hinweise { rule, ids, text, label, fix }. fix(elements) gibt eine neue Liste zurück und ändert
// nur die genannten Elemente; der Editor macht daraus einen Rückgängig-Schritt.
import { kindOf } from './catalog.js';
import { bounds, distribute, enlarge, fitInside, normAngle, overhang, overlaps } from './geometry.js';
import { isVisible, paintOrder, replace, setProps, textOf } from './model.js';
import { t } from '../core/sprache.js';

export const MIN_FONT = 18; // Punkte: rund 3,7 mm auf 7,5 Zoll, aus zwei Metern gerade noch lesbar
const MIN_CONTRAST = 4.5;
const GAP = 8;
const px = Math.round;

const rgb = (c) => { const m = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(c || ''); if (!m) return null; const s = m[1].length === 3 ? [...m[1]].map((x) => x + x).join('') : m[1]; return [0, 2, 4].map((i) => parseInt(s.slice(i, i + 2), 16) / 255); };
const light = (c) => c.map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
/** Kontrast zweier Farben in Graustufen (1 bis 21), null bei unbekannter Schreibweise. */
export function contrast(a, b) { const [x, y] = [rgb(a), rgb(b)]; if (!x || !y) return null; const [p, q] = [light(x), light(y)]; return (Math.max(p, q) + 0.05) / (Math.min(p, q) + 0.05); }

const content = (el) => !['image', 'shape'].includes(kindOf(el));
/** Einzelne Zeichen (Symbol, große Zahl) und Zeilen ohne Buchstaben (– – –) sind Schmuck: Sie dürfen angeschnitten sein und anderes berühren. */
export const isOrnament = (el) => { const t = textOf(el).replace(/\s/g, ''); return kindOf(el) === 'text' && !el.properties.ask && t.length > 0 && (!/[\p{L}\p{N}]/u.test(t) || [...new Intl.Segmenter('de').segment(t)].length <= 2); };
/** Schräg gestellt (nicht 90, 180, 270 Grad): bewusst unruhig gestaltet, der umschließende Kasten ist viel größer als die Schrift. */
const tilted = (el) => Math.abs(el.rotation || 0) % 90 > 0.5;
/** Die Fläche, auf der wirklich Schrift steht: Bei einer einzelnen Zeile ist das Feld meist höher und breiter. Geschätzt, nicht gemessen. */
function written(el) {
  const b = bounds(el); const p = el.properties; const size = Number(p.fontSize) || 0; const turned = normAngle(el.rotation || 0);
  if (!size || tilted(el)) return b;
  const upright = turned % 180 === 0; const [along, across] = upright ? [b.w, b.h] : [b.h, b.w];
  // Ziffern haben keine Unterlängen.
  const high = across < size * 1.6 ? Math.min(across, size * (['widget_progress', 'widget_clock', 'widget_timer'].includes(kindOf(el)) ? 0.75 : 1)) : across;
  const t = kindOf(el) === 'text' ? textOf(el) : ''; const need = t.length * size * 0.62;
  const wide = need && !t.includes('\n') && need < along ? need : along;
  let from = p.textAlign === 'center' ? 0.5 : p.textAlign === 'right' ? 1 : 0;
  if (turned === 180 || turned === 270) from = 1 - from;
  const start = (along - wide) * from; const top = (across - high) / 2;
  return upright ? { x: b.x + start, y: b.y + top, w: wide, h: high } : { x: b.x + top, y: b.y + start, w: high, h: wide };
}
const box = (b) => ({ x: b.x, y: b.y, width: b.w, height: b.h });
const inside = (a, b) => a.x >= b.x - 1 && a.y >= b.y - 1 && a.x + a.w <= b.x + b.w + 1 && a.y + a.h <= b.y + b.h + 1;

/** Farbe hinter einem Element; null, wenn dort ein Foto liegt oder es nur teilweise auf einer Fläche steht. */
function ground(el, order, canvas) {
  const box = bounds(el);
  for (const below of order.slice(0, order.indexOf(el)).reverse()) {
    const b = bounds(below); const kind = kindOf(below);
    if (!overlaps(box, b)) continue;
    if (kind === 'image') return null;
    if (kind !== 'shape' || !below.properties.fill || below.properties.fill === 'transparent') continue;
    return inside(box, b) ? below.properties.fill : null;
  }
  return canvas.background || '#FFFFFF';
}

/** Schiebt b neben oder unter a, wo Platz ist; sonst teilen sich beide ihre gemeinsame Fläche. */
function apart(a, b, others, canvas) {
  const [p, q] = [bounds(a), bounds(b)];
  const spots = [[q.x, p.y + p.h + GAP], [q.x, p.y - q.h - GAP], [p.x + p.w + GAP, q.y], [p.x - q.w - GAP, q.y]]
    .map(([x, y]) => ({ x, y, w: q.w, h: q.h, far: Math.abs(x - q.x) + Math.abs(y - q.y) }))
    .filter((s) => s.x >= 0 && s.y >= 0 && s.x + s.w <= canvas.width && s.y + s.h <= canvas.height && !others.some((o) => overlaps(s, bounds(o))))
    .sort((s, t) => s.far - t.far);
  if (spots.length) return [{ ...b, x: px(b.x + spots[0].x - q.x), y: px(b.y + spots[0].y - q.y) }];
  if (a.rotation || b.rotation || a.locked) return null;
  const [up, down] = p.y <= q.y ? [a, b] : [b, a];
  const top = Math.min(p.y, q.y); const room = Math.max(p.y + p.h, q.y + q.h) - top - GAP;
  const first = px((room * up.height) / (up.height + down.height));
  return first < 24 || room - first < 24 ? null : [{ ...up, y: px(top), height: first }, { ...down, y: px(top) + first + GAP, height: px(room - first) }];
}

/** boxes: Kennung -> Kasten aus der Vorschau, kennt die tatsächlich gezeichnete Schriftgröße. */
export function check(elements, canvas, boxes = new Map()) {
  const order = paintOrder(elements.filter((el) => isVisible(el) && !el.properties?.qrOf));
  const free = order.filter((el) => !el.locked);
  const main = order.filter((el) => content(el) && !isOrnament(el));
  const out = [];
  const add = (rule, ids, text, label, changed) => { if (changed?.length) out.push({ rule, ids, text, label, fix: (list) => replace(list, changed) }); };

  for (const el of free.filter(content)) {
    const over = !isOrnament(el) && overhang(el, canvas);
    if (over && (tilted(el) ? Math.max(...Object.values(over)) > el.height / 2 : overhang({ ...el, rotation: 0, ...box(written(el)) }, canvas))) add('rand', [el.id], t('Sticks out over the edge of the page.'), t('Bring onto the page'), [fitInside(el, canvas)]);
    const state = boxes.get(el.id); const more = state?.state === 'truncated' && state.fitted?.need && enlarge(el, state.fitted.need, state, canvas);
    if (more) add('abgeschnitten', [el.id], t('Not everything fits.'), t('Make box bigger'), [{ ...el, ...more }]);
    const own = Number(el.properties.fontSize) || 0; const drawn = boxes.get(el.id)?.font_size || own;
    if (drawn && drawn < MIN_FONT) {
      // Das Feld wächst mit, sonst verkleinert der Rahmen die Schrift gleich wieder.
      const k = MIN_FONT / drawn; const size = Math.max(own, MIN_FONT);
      const big = setProps({ ...el, height: Math.min(canvas.height, Math.ceil(el.height * k)), width: own < MIN_FONT ? el.width : Math.min(canvas.width, Math.ceil(el.width * k)) }, own ? { fontSize: size } : {});
      add('klein', [el.id], t('The text is only {drawn} points in size. That is hard to read from a distance.', { drawn: px(drawn) }), t('Make bigger'), [el.rotation ? big : fitInside(big, canvas)]);
    }
    if (el.properties.color) {
      const back = ground(el, order, canvas); const ratio = back && contrast(el.properties.color, back);
      if (ratio && ratio < MIN_CONTRAST) { const best = contrast('#000000', back) >= contrast('#FFFFFF', back) ? '#000000' : '#FFFFFF'; add('kontrast', [el.id], t('In black and white, the text hardly stands out from the background.'), best === '#000000' ? t('Make text black') : t('Make text white'), [setProps(el, { color: best })]); }
    }
  }
  main.forEach((a, i) => main.slice(i + 1).forEach((b) => {
    const [p, q] = [written(a), written(b)];
    if (!overlaps(p, q) || (a.locked && b.locked) || (a.groupId && a.groupId === b.groupId)) return;
    const deep = Math.min(p.y + p.h, q.y + q.h) - Math.max(p.y, q.y); const wide = Math.min(p.x + p.w, q.x + q.w) - Math.max(p.x, q.x);
    // Kästen dürfen sich berühren, Schrift füllt sie nicht ganz. Gemeldet wird erst, wenn eine Zeile oder ein Drittel des Felds verdeckt ist.
    const line = Math.max(Number(a.properties.fontSize) || 24, Number(b.properties.fontSize) || 24);
    // Bei Schrägem ist der Kasten zu groß für eine Schätzung: nur melden, wenn eins mitten im anderen steht.
    const middle = (m, n) => m.x + m.w / 2 > n.x && m.x + m.w / 2 < n.x + n.w && m.y + m.h / 2 > n.y && m.y + m.h / 2 < n.y + n.h;
    if ((tilted(a) || tilted(b)) && !middle(p, q) && !middle(q, p)) return;
    if (deep < GAP || (deep < Math.min(p.h, q.h) / 3 && deep < line) || wide < Math.min(p.w, q.w) / 3) return;
    const [stay, go] = b.locked ? [b, a] : [a, b];
    add('ueberlappt', [stay.id, go.id], t('Two elements overlap.'), t('Move apart'), apart(stay, go, main.filter((x) => x !== a && x !== b), canvas));
  }));
  // Gleiche Abstände erwartet nur, wer gleich große, gleichartige Elemente reiht. Neben schrägen Formen ist Unruhe gewollt.
  const alike = (a, b) => kindOf(a) === kindOf(b) && Math.abs(a.width - b.width) <= 2 && Math.abs(a.height - b.height) <= 2 && a.properties.fontSize === b.properties.fontSize;
  if (!order.some(tilted)) for (const [axis, side] of [['y', 'x'], ['x', 'y']]) {
    const size = axis === 'x' ? 'w' : 'h'; const seen = new Set();
    for (const el of free.filter(content)) {
      if (seen.has(el.id) || el.rotation) continue;
      const line = free.filter((x) => content(x) && !x.rotation && alike(x, el) && Math.abs(bounds(x)[side] - bounds(el)[side]) <= 4).sort((x, y) => bounds(x)[axis] - bounds(y)[axis]);
      line.forEach((x) => seen.add(x.id));
      if (line.length < 3) continue;
      const gaps = line.slice(1).map((x, i) => bounds(x)[axis] - bounds(line[i])[axis] - bounds(line[i])[size]);
      const spread = Math.max(...gaps) - Math.min(...gaps);
      // Nur fast gleiche Abstände sind ein Versehen, große Unterschiede sind Gestaltung.
      if (Math.min(...gaps) >= 0 && spread > 4 && spread <= 32) add('abstand', line.map((x) => x.id), t('The gaps between {length} elements are almost even, but not quite.', { length: line.length }), t('Space evenly'), distribute(line, axis).filter((x, i) => x !== line[i]));
    }
  }
  return out;
}

/** Behebt alles nacheinander: Nach jedem Schritt wird neu geprüft, denn ein Umräumen kann das nächste erledigen oder verschieben. */
export function fixAll(elements, canvas, boxes) {
  const done = new Set(); let list = elements;
  for (let i = 0; i < 60; i++) {
    const next = check(list, canvas, boxes).find((x) => !done.has(`${x.rule} ${x.ids}`));
    if (!next) break;
    done.add(`${next.rule} ${next.ids}`); list = next.fix(list);
  }
  return list;
}
