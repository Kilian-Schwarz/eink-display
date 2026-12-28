// Panelbild im Rahmen. Zeigt 800 x 480 so, dass ein Bildpunkt des Panels genau k x k Bildpunkte
// des Bildschirms belegt (k ganz). Den übrigen Platz füllt das Passepartout, nicht das Bild.
// Ist der Bildschirm zu klein für k = 1, wird im linearen Licht gemittelt: Das entspricht dem Blick
// aus der Entfernung. "Größer ansehen" zeigt dann das unverkleinerte Bild.
import { createGate } from './bremse.js';
import { remote } from './basis.js';
import { h } from './dom.js';
import { api } from './api.js';
import { openDialog, button } from './ui.js';
import { t } from './sprache.js';

const LINEAR = Float32Array.from({ length: 256 }, (_, i) => { const v = i / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
const toSrgb = (v) => Math.round(255 * (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055));

function enlarge(ctx, bitmap, k) {
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(bitmap, 0, 0, bitmap.width * k, bitmap.height * k);
}
/** Flächenmittel im linearen Licht; ein Raster aus 50 % Schwarz wird mittelgrau statt fleckig. */
function shrink(ctx, bitmap, width, height) {
  const source = Object.assign(document.createElement('canvas'), { width: bitmap.width, height: bitmap.height }).getContext('2d', { willReadFrequently: true });
  source.drawImage(bitmap, 0, 0);
  const from = source.getImageData(0, 0, bitmap.width, bitmap.height).data;
  const target = ctx.createImageData(width, height);
  const spans = (size, full) => Array.from({ length: size }, (_, i) => { const a = (i * full) / size; const b = ((i + 1) * full) / size; const list = []; for (let p = Math.floor(a); p < Math.min(full, Math.ceil(b)); p++) list.push([p, Math.min(p + 1, b) - Math.max(p, a)]); return list; });
  const xs = spans(width, bitmap.width);
  const ys = spans(height, bitmap.height);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      let r = 0; let g = 0; let b = 0; let sum = 0;
      for (const [sy, wy] of ys[y]) for (const [sx, wx] of xs[x]) { const i = (sy * bitmap.width + sx) * 4; const w = wy * wx; r += LINEAR[from[i]] * w; g += LINEAR[from[i + 1]] * w; b += LINEAR[from[i + 2]] * w; sum += w; }
      const o = (y * width + x) * 4;
      target.data[o] = toSrgb(r / sum); target.data[o + 1] = toSrgb(g / sum); target.data[o + 2] = toSrgb(b / sum); target.data[o + 3] = 255;
    }
  }
  ctx.putImageData(target, 0, 0);
}

async function toBitmap(source, signal) {
  if (source instanceof ImageBitmap) return source;
  let blob = source;
  if (source?.png) blob = new Blob([Uint8Array.from(atob(source.png), (c) => c.charCodeAt(0))], { type: 'image/png' });
  else if (typeof source === 'string') blob = await api.blob(source, { signal });
  return createImageBitmap(blob, { colorSpaceConversion: 'none' });
}

/**
 * const p = panelView({ alt: 'Seite „Küche“', mode: 'gross' | 'thumb' | 'bare', zoom: true });
 * await p.show('/api/shown.png' | antwortVonApiRender | Blob);   // wirft ApiError; das alte Bild bleibt stehen
 *   mode 'gross': mit Rahmen, höchstens 800 px breit; 'thumb': kleine Vorschau; 'bare': ohne Rahmen (Editor)
 * Für den Editor:
 *   p.overlay                      liegt deckungsgleich über dem Bild, hier Griffe einhängen
 *   p.toPanel(clientX, clientY)    -> { x, y } in Panelpunkten
 *   p.scale                        Bildschirm-px je Panelpunkt; Ereignis 'panelsize' bei Änderung
 *   p.setZoom(k)                   feste Vergrößerung in Gerätepunkten, null = einpassen
 */
export function panelView({ alt = '', mode = 'gross', zoom = mode === 'gross', width = 800, height = 480 } = {}) {
  const canvas = h('canvas', { role: 'img', aria: { label: alt } });
  const overlay = h('div', { class: 'panel__lage' });
  const glass = h('div', { class: 'panel__glas' }, canvas, overlay);
  const moulding = h('div', { class: 'panel__rahmen' }, h('div', { class: 'panel__passepartout' }, glass));
  const lens = zoom && button({ label: t('View larger'), icon: 'zoom-in', kind: 'quiet', small: true, onClick: () => { magnify(); } });
  const el = h('div', { class: `panel panel--${mode}`, data: { leer: 'ja' } }, moulding, lens);
  let bitmap = null;
  let fixed = null;
  let latest = 0;
  let size = '';
  el.overlay = overlay;
  el.canvas = canvas;
  el.scale = 1;

  const layout = (force) => {
    const available = el.clientWidth;
    if (!available) return;
    const dpr = devicePixelRatio || 1;
    const framed = mode === 'gross';
    const room = available - (framed ? 2 * (available < 500 ? 18 : 40) : 0);
    // Höchstens 800 CSS-px, damit der Rahmen auf großen Bildschirmen nicht alles verdrängt.
    const k = fixed || Math.floor((Math.min(room, framed ? width : Infinity) * dpr + 0.01) / width);
    const w = k >= 1 ? width * k : Math.floor(Math.min(room, width) * dpr);
    const hgt = k >= 1 ? height * k : Math.round((w * height) / width);
    const key = `${w}x${hgt}@${dpr}`;
    if (key === size && !force) return;
    size = key;
    canvas.width = w;
    canvas.height = hgt;
    el.scale = w / dpr / width;
    glass.style.setProperty('width', `${w / dpr}px`);
    glass.style.setProperty('height', `${hgt / dpr}px`);
    if (framed) moulding.style.setProperty('--passepartout', `${Math.max(available < 500 ? 10 : 28, Math.min(44, Math.floor((available - w / dpr) / 2 - parseFloat(getComputedStyle(moulding).paddingLeft))))}px`);
    el.dataset.genau = k >= 1 ? 'ja' : 'nein';
    if (lens) lens.hidden = k >= 1 && el.scale >= 0.6;
    if (bitmap) { const ctx = canvas.getContext('2d'); if (bitmap.width !== width) ctx.drawImage(bitmap, 0, 0, w, hgt); else if (k >= 1) enlarge(ctx, bitmap, k); else shrink(ctx, bitmap, w, hgt); }
    el.dispatchEvent(new CustomEvent('panelsize'));
  };

  el.show = async (source, { signal, alt: text } = {}) => {
    const mine = ++latest;
    const next = await toBitmap(source, signal);
    if (mine !== latest) return; // ältere Antwort kam später an
    bitmap = next;
    if (text !== undefined) canvas.setAttribute('aria-label', text);
    el.dataset.leer = 'nein';
    layout(true);
  };
  /** Kleines Vorschaubild als Platzhalter, solange noch kein echtes da ist. */
  el.hint = (image) => { if (el.dataset.leer !== 'ja') return; bitmap = image; el.dataset.leer = 'vorab'; layout(true); };
  el.toPanel = (clientX, clientY) => { const r = canvas.getBoundingClientRect(); return { x: ((clientX - r.left) / r.width) * width, y: ((clientY - r.top) / r.height) * height }; };
  el.setZoom = (k) => { fixed = k; layout(true); };

  const magnify = () => {
    if (!bitmap) return;
    const view = panelView({ alt: canvas.getAttribute('aria-label'), mode: 'bare' });
    openDialog({ title: t('This is how it looks on the display'), wide: true, body: h('div', { class: 'lupe', tabindex: '0', role: 'region', aria: { label: t('Picture in full size, move with the arrow keys') } }, view) });
    view.setZoom(Math.max(1, Math.round(devicePixelRatio)));
    view.show(bitmap);
  };
  // Nur die Breite zählt; die Höhe ändert layout() selbst.
  let seen = 0;
  new ResizeObserver(([entry]) => {
    if (Math.abs(entry.contentRect.width - seen) < 0.5) return;
    seen = entry.contentRect.width;
    requestAnimationFrame(() => layout());
  }).observe(el);
  layout();
  return el;
}

/** Je Fenster eigen: Sonst verdrängen sich zwei offene Fenster derselben Seite, und eines wartet für immer auf sein Bild. */
const WINDOW = Math.random().toString(36).slice(2, 8);

/** Fragt das exakte Panelbild einer Seite ab. page: PageRef, siehe Vertrag 2.6. */
export const renderPage = (page, { at, mode, clientId = 'vorschau', waitSources = false, signal } = {}) => {
  const ask = () => api.post('/api/render', { page, at, mode, client_id: `${clientId}-${WINDOW}`, wait_sources: waitSources }, { signal, timeout: 40000, reads: true });
  return remote ? gate(ask, signal) : ask();
};
const gate = createGate();
