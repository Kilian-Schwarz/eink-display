// Bedienelemente, die es nur im Editor gibt: Farbwahl und Verschieben per Knopf.
import { fill, h, icon, uid } from '../core/dom.js';
import { COLORS } from './catalog.js';
import { t } from '../core/sprache.js';

const norm = (c) => { const v = String(c || '').trim().toUpperCase(); return /^#[0-9A-F]{3}$/.test(v) ? `#${[...v.slice(1)].map((x) => x + x).join('')}` : { BLACK: '#000000', WHITE: '#FFFFFF' }[v] || v; };
/** none: true bietet zusätzlich "Keine" (durchsichtig). Eine unbekannte alte Farbe bleibt als eigene Wahl stehen. */
export function colorField({ label, value, none = false, onChange }) {
  const name = uid('farbe');
  const now = value === 'transparent' ? 'transparent' : norm(value);
  const list = [...(none ? [{ value: 'transparent', label: t('None') }] : []), ...COLORS];
  if (now && !list.some((c) => c.value === now)) list.push({ value, label: t('Current color'), old: true });
  return h('fieldset', { class: 'feld' }, h('legend', { class: 'feld__name' }, label),
    h('div', { class: 'pages-farben' }, list.map((c) => h('label', { class: 'pages-farbe', title: c.label },
      h('input', { type: 'radio', name, value: c.value, checked: (c.value === value ? value : c.value) === (c.old ? value : now), aria: { label: c.label }, on: { change: () => onChange(c.value) } }),
      h('span', { class: c.value === 'transparent' ? 'pages-farbe__probe pages-farbe__probe--keine' : 'pages-farbe__probe', style: c.value === 'transparent' ? undefined : { '--probe': c.value } })))),
    h('p', { class: 'feld__hinweis' }, t('Only a color display shows colors. In black and white they turn gray.')));
}

/* Skizzen 48 x 32: k = Kreis (x, y, r), sonst Balken (x, y, Breite, Höhe). Feste Zahlen, keine Eingaben. */
const lines = (x, w, ys, t = 3) => ys.map((y) => [x, y, w, t]);
const SKETCH = {
  auto: [...lines(6, 14, [8], 7), ...lines(24, 18, [10]), ...lines(6, 36, [20, 25])],
  stacked: [[13, 6, 22, 10], [9, 21, 30, 4]], row: [[4, 11, 17, 10], [25, 16, 19, 5]], beside: [[4, 11, 19, 10], ...lines(27, 17, [10, 18], 4)], narrow: [[14, 4, 20, 9], ...lines(14, 20, [17, 24], 4)],
  line: [[4, 14, 40, 4]], two_lines: lines(10, 28, [9, 18], 5), above: [[14, 6, 20, 3], [8, 14, 32, 10]],
  one: lines(5, 38, [5, 12, 19, 26]), two: [...lines(4, 18, [6, 14, 22]), ...lines(26, 18, [6, 14, 22])], three: [4, 18, 32].flatMap((x) => lines(x, 12, [6, 14, 22])),
  dense: lines(5, 38, [4, 9, 14, 19, 24, 29], 2), two_dense: [4, 26].flatMap((x) => lines(x, 18, [5, 10, 15, 20, 25], 2)), short: lines(5, 22, [5, 12, 19, 26]),
  cards: [8, 24, 40].flatMap((x) => [[x, 11, 5, 'k'], [x - 5, 21, 10, 4]]), cards_text: [8, 24, 40].flatMap((x) => [[x, 9, 5, 'k'], [x - 5, 17, 10, 4], [x - 6, 25, 12, 2]]),
  weather_line: [[9, 16, 5, 'k'], [17, 13, 11, 6], [31, 15, 14, 3]], weather_beside: [[13, 16, 9, 'k'], [26, 9, 16, 8], [26, 21, 18, 3]], weather_stacked: [[24, 8, 6, 'k'], [17, 17, 14, 6], [13, 26, 22, 3]], weather_bare: [[14, 16, 7, 'k'], [25, 12, 16, 8]], weather_wide: [[8, 16, 6, 'k'], [17, 10, 10, 6], [17, 19, 10, 3], ...lines(32, 13, [9, 15, 21])],
  bar: [[4, 12, 28, 8], [35, 13, 10, 6]], bar_above: [[17, 6, 14, 8], [6, 19, 36, 7]],
};
const sketch = (name) => {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  for (const [k, v] of Object.entries({ viewBox: '0 0 48 32', width: 60, height: 40, 'aria-hidden': 'true', fill: 'currentColor' })) svg.setAttribute(k, v);
  for (const [a, b, c, d] of SKETCH[name] || SKETCH.line) {
    const round = d === 'k';
    const part = document.createElementNS(svg.namespaceURI, round ? 'circle' : 'rect');
    for (const [k, v] of Object.entries(round ? { cx: a, cy: b, r: c } : { x: a, y: b, width: c, height: d, rx: 1 })) part.setAttribute(k, v);
    svg.append(part);
  }
  return svg;
};
/** Auswahl der Anordnung als Bilder. update() nach jedem neuen Vorschaubild, names: { Name: [Text, Skizze] } */
export function arrangeField({ names, onChange }) {
  const name = uid('anordnung');
  const list = h('div', { class: 'pages-anordnungen' });
  const note = h('p', { class: 'feld__hinweis' });
  const el = h('fieldset', { class: 'feld', hidden: true }, h('legend', { class: 'feld__name' }, t('Layout|look')), list, note);
  const label = (id) => names[id]?.[0] || id;
  let drawn = '';
  el.update = (fitted, wanted) => {
    const known = (fitted?.options || []).filter((id) => names[id]);
    el.hidden = known.length < 2 && wanted === 'auto';
    if (el.hidden) return;
    const options = ['auto', ...known];
    if (drawn !== options.join()) {
      drawn = options.join();
      fill(list, options.map((id) => h('label', { class: 'pages-anordnung' },
        h('input', { type: 'radio', name, value: id, on: { change: () => onChange(id) } }),
        h('span', null, sketch(id === 'auto' ? 'auto' : names[id][1] || id), h('small', null, id === 'auto' ? t('Automatic') : label(id))))));
    }
    for (const input of list.querySelectorAll('input')) input.checked = input.value === wanted;
    note.textContent = wanted === 'auto' ? t('The frame picks what fits, right now: {label}.', { label: label(fitted?.arrange) }) : known.includes(wanted) ? '' : t('“{wanted}” does not fit right now. Until it does, the frame picks for you.', { wanted: label(wanted) });
    note.hidden = !note.textContent;
  };
  return el;
}

/** Verschieben ohne Ziehen: Pfeile mit wählbarer Schrittweite. onMove(dx, dy) */
export function movePad({ onMove }) {
  const step = h('button', { class: 'knopf knopf--klein', type: 'button', aria: { pressed: false }, on: { click: () => { const big = step.getAttribute('aria-pressed') !== 'true'; step.setAttribute('aria-pressed', String(big)); } } }, t('Big steps'));
  const arrow = (symbol, label, x, y) => h('button', { class: `knopf knopf--symbol pages-kreuz__${symbol.slice(6)}`, type: 'button', aria: { label }, on: { click: () => { const n = step.getAttribute('aria-pressed') === 'true' ? 10 : 1; onMove(x * n, y * n); } } }, icon(symbol, { size: 20 }));
  return h('div', { class: 'pages-schieben' }, h('div', { class: 'pages-kreuz', role: 'group', aria: { label: t('Move') } }, arrow('arrow-left', t('Move left'), -1, 0), arrow('arrow-up', t('Move up'), 0, -1), arrow('arrow-down', t('Move down'), 0, 1), arrow('arrow-right', t('Move right'), 1, 0)), step);
}
