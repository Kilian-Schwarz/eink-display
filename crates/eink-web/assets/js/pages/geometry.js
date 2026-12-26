// Reine Geometrie, ohne Browser prüfbar. Alle Maße in Panelpunkten.
// Ein Element liegt bei x, y und dreht sich um seine linke obere Ecke (so rechnet auch der Rahmen).

const rad = (deg) => ((deg || 0) * Math.PI) / 180;
const turn = (x, y, deg) => { const a = rad(deg); return { x: x * Math.cos(a) - y * Math.sin(a), y: x * Math.sin(a) + y * Math.cos(a) }; };
const px = (n) => Math.round(n) || 0;
/** Feld so groß, wie der Inhalt es braucht, ohne die Seite zu verlassen. null, wenn es dort nicht hineinpasst oder nichts ändert. */
export function enlarge(el, need, box, canvas) {
  const width = Math.max(el.width, Math.ceil((need[0] * el.width) / box.w));
  const height = Math.max(el.height, Math.ceil((need[1] * el.height) / box.h));
  if (el.rotation || width > canvas.width || height > canvas.height || (width - el.width < 1 && height - el.height < 1)) return null;
  const inside = (at, size, room) => Math.max(0, Math.min(at, room - size));
  return { x: inside(el.x, width, canvas.width), y: inside(el.y, height, canvas.height), width, height };
}
export const normAngle = (deg) => ((Math.round(deg) % 360) + 360) % 360;

export function corners(el) {
  return [[0, 0], [el.width, 0], [el.width, el.height], [0, el.height]].map(([x, y]) => { const p = turn(x, y, el.rotation); return { x: el.x + p.x, y: el.y + p.y }; });
}
export function bounds(el) {
  if (!el.rotation) return { x: el.x, y: el.y, w: el.width, h: el.height };
  const c = corners(el);
  const xs = c.map((p) => p.x); const ys = c.map((p) => p.y);
  const x = Math.min(...xs); const y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}
export function union(list) {
  if (!list.length) return null;
  const x = Math.min(...list.map((b) => b.x)); const y = Math.min(...list.map((b) => b.y));
  return { x, y, w: Math.max(...list.map((b) => b.x + b.w)) - x, h: Math.max(...list.map((b) => b.y + b.h)) - y };
}
export const overlaps = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
export function contains(el, point) {
  const p = turn(point.x - el.x, point.y - el.y, -(el.rotation || 0));
  return p.x >= 0 && p.y >= 0 && p.x <= el.width && p.y <= el.height;
}
/** Wie weit ein Element über die Seite hinausragt; null = es passt. */
export function overhang(el, canvas) {
  const b = bounds(el);
  const out = { left: Math.max(0, -b.x), top: Math.max(0, -b.y), right: Math.max(0, b.x + b.w - canvas.width), bottom: Math.max(0, b.y + b.h - canvas.height) };
  return Math.max(...Object.values(out)) >= 1 ? out : null;
}
/** Holt ein Element vollständig auf die Seite; zu Großes wird verkleinert. */
export function fitInside(el, canvas) {
  const b = bounds(el);
  const k = Math.min(1, canvas.width / b.w, canvas.height / b.h);
  const small = k < 1 ? { ...el, width: Math.max(1, Math.floor(el.width * k)), height: Math.max(1, Math.floor(el.height * k)) } : { ...el };
  const c = bounds(small);
  small.x = px(small.x + Math.max(0, -c.x) - Math.max(0, c.x + c.w - canvas.width));
  small.y = px(small.y + Math.max(0, -c.y) - Math.max(0, c.y + c.h - canvas.height));
  return small;
}

export const move = (el, dx, dy) => ({ ...el, x: px(el.x + dx), y: px(el.y + dy) });

/**
 * Zieht an einem Griff ('n', 'se' …). dx, dy ist der Weg des Zeigers auf der Seite.
 * Die gegenüberliegende Seite bleibt liegen, auch bei gedrehten Elementen. ratio hält das Seitenverhältnis.
 */
export function resize(el, handle, dx, dy, { ratio = false, min = 8 } = {}) {
  const d = turn(dx, dy, -(el.rotation || 0));
  const east = handle.includes('e') ? 1 : handle.includes('w') ? -1 : 0;
  const south = handle.includes('s') ? 1 : handle.includes('n') ? -1 : 0;
  let w = el.width + east * d.x;
  let h = el.height + south * d.y;
  if (ratio && el.width > 0 && el.height > 0) {
    // Die stärkere Bewegung führt.
    const kw = w / el.width; const kh = h / el.height;
    let k = !south ? kw : !east ? kh : Math.abs(kw - 1) > Math.abs(kh - 1) ? kw : kh;
    k = Math.max(k, min / el.width, min / el.height);
    w = el.width * k; h = el.height * k;
  }
  w = px(Math.max(min, w)); h = px(Math.max(min, h));
  if (!ratio) { if (!east) w = el.width; if (!south) h = el.height; }
  const shift = turn(east < 0 ? el.width - w : 0, south < 0 ? el.height - h : 0, el.rotation);
  return { ...el, x: shift.x ? px(el.x + shift.x) : el.x, y: shift.y ? px(el.y + shift.y) : el.y, width: w, height: h };
}
export function center(el) { const p = turn(el.width / 2, el.height / 2, el.rotation); return { x: el.x + p.x, y: el.y + p.y }; }
/** Dreht auf einen Winkel, die Mitte bleibt liegen. */
export function rotateTo(el, angle) {
  const c = center(el);
  const rotation = normAngle(angle);
  const p = turn(el.width / 2, el.height / 2, rotation);
  return { ...el, rotation, x: px(c.x - p.x), y: px(c.y - p.y) };
}
/** Winkel vom Mittelpunkt zum Zeiger, 0 = nach oben; rastet bei 15 Grad ein. */
export function pointerAngle(el, point, { free = false } = {}) {
  const c = center(el);
  const deg = normAngle((Math.atan2(point.y - c.y, point.x - c.x) * 180) / Math.PI + 90);
  const step = Math.round(deg / 15) * 15;
  return free ? deg : normAngle(Math.abs(deg - step) <= 5 ? step : deg);
}

/** Fluchtlinien: Ränder, Mitte und Innenabstand der Seite, Kanten und Mitten der anderen Elemente. */
export function guidesFor(others, canvas, margin = 24) {
  const x = [0, margin, canvas.width / 2, canvas.width - margin, canvas.width];
  const y = [0, margin, canvas.height / 2, canvas.height - margin, canvas.height];
  for (const el of others) { const b = bounds(el); x.push(b.x, b.x + b.w / 2, b.x + b.w); y.push(b.y, b.y + b.h / 2, b.y + b.h); }
  return { x: [...new Set(x)], y: [...new Set(y)] };
}
const nearest = (edges, lines, reach) => {
  let best = null;
  for (const e of edges) for (const line of lines) { const d = line - e; if (Math.abs(d) <= reach && (!best || Math.abs(d) < Math.abs(best.d))) best = { d, line }; }
  return best;
};
/** Rastet einen verschobenen Kasten ein. Liefert { dx, dy, lines: { x, y } }; Fluchtlinien gehen vor Raster. */
export function snapMove(box, guides, { reach = 6, grid = 0 } = {}) {
  const hit = { x: nearest([box.x, box.x + box.w / 2, box.x + box.w], guides.x, reach), y: nearest([box.y, box.y + box.h / 2, box.y + box.h], guides.y, reach) };
  const toGrid = (v) => (grid ? Math.round(v / grid) * grid - v : 0);
  return { dx: hit.x ? hit.x.d : toGrid(box.x), dy: hit.y ? hit.y.d : toGrid(box.y), lines: { x: hit.x?.line ?? null, y: hit.y?.line ?? null } };
}
/** Rastet die gezogene Kante ein (nur ungedrehte Elemente). */
export function snapEdge(box, handle, guides, { reach = 6, grid = 0 } = {}) {
  const out = { dx: 0, dy: 0, lines: { x: null, y: null } };
  for (const [axis, size, low, high, key] of [['x', 'w', 'w', 'e', 'dx'], ['y', 'h', 'n', 's', 'dy']]) {
    if (!handle.includes(low) && !handle.includes(high)) continue;
    const edge = handle.includes(high) ? box[axis] + box[size] : box[axis];
    const hit = nearest([edge], guides[axis], reach);
    if (hit) { out[key] = hit.d; out.lines[axis] = hit.line; } else if (grid) out[key] = Math.round(edge / grid) * grid - edge;
  }
  return out;
}

/** how: left | center | right | top | middle | bottom. Ein Element richtet sich an der Seite aus, mehrere aneinander. */
export function align(list, how, canvas) {
  const area = list.length > 1 ? union(list.map(bounds)) : { x: 0, y: 0, w: canvas.width, h: canvas.height };
  return list.map((el) => {
    const b = bounds(el);
    const dx = { left: area.x - b.x, center: area.x + area.w / 2 - (b.x + b.w / 2), right: area.x + area.w - (b.x + b.w) }[how] || 0;
    const dy = { top: area.y - b.y, middle: area.y + area.h / 2 - (b.y + b.h / 2), bottom: area.y + area.h - (b.y + b.h) }[how] || 0;
    return dx || dy ? move(el, dx, dy) : el;
  });
}
/** Gleiche Abstände zwischen mindestens 3 Elementen; die äußeren bleiben liegen. axis: 'x' | 'y' */
export function distribute(list, axis) {
  if (list.length < 3) return list;
  const size = axis === 'x' ? 'w' : 'h';
  const items = list.map((el) => ({ el, b: bounds(el) })).sort((a, b) => a.b[axis] - b.b[axis] || a.b[size] - b.b[size]);
  const start = items[0].b[axis];
  const end = Math.max(...items.map(({ b }) => b[axis] + b[size]));
  const gap = (end - start - items.reduce((sum, { b }) => sum + b[size], 0)) / (items.length - 1);
  const to = new Map();
  let at = start;
  for (const { el, b } of items) { to.set(el, at - b[axis]); at += b[size] + gap; }
  return list.map((el) => { const d = to.get(el); return Math.abs(d) < 0.5 ? el : axis === 'x' ? move(el, d, 0) : move(el, 0, d); });
}
