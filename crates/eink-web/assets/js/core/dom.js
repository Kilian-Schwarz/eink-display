// Elemente bauen. Texte landen immer als Text im Dokument, nie als HTML.
import { ICONS } from './icons.js';

let image = null;
/** direkt.js hinterlegt hier, wie Bilder vom Rahmen kommen, wenn er direkt zu erreichen ist: (img, src, lazy) => übernommen? */
export function onImage(handler) { image = handler; }
/** Setzt die Adresse eines <img>. */
export function setImage(img, src, lazy = false) { if (!image?.(img, src, lazy)) img.src = src; }

/**
 * h('button', { class: 'knopf', on: { click: fn }, aria: { pressed: true } }, 'Text', kindElement)
 * Kinder: Text, Zahl, Element, Liste; null, undefined und false werden übergangen.
 */
export function h(tag, props, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (value === undefined || value === null) continue;
    if (key === 'class') el.className = value;
    else if (key === 'src' && tag === 'img') setImage(el, String(value), props.loading === 'lazy');
    else if (key === 'on') for (const [name, fn] of Object.entries(value)) { if (fn) el.addEventListener(name, fn); }
    else if (key === 'data') Object.assign(el.dataset, value);
    else if (key === 'aria') for (const [name, v] of Object.entries(value)) { if (v !== undefined && v !== null) el.setAttribute(`aria-${name}`, String(v)); }
    else if (key === 'style') for (const [name, v] of Object.entries(value)) el.style.setProperty(name, v);
    else if (key in el && typeof value !== 'string') el[key] = value;
    else if (value === true) el.setAttribute(key, '');
    else if (value !== false) el.setAttribute(key, String(value));
  }
  append(el, children);
  return el;
}

export function append(el, children) {
  for (const child of [children].flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    el.append(child instanceof Node ? child : String(child));
  }
  return el;
}

/** Ersetzt den gesamten Inhalt. */
export function fill(el, ...children) {
  el.replaceChildren();
  return append(el, children);
}

/** Symbol aus icons.js. Ohne label ist es für Vorleseprogramme unsichtbar. */
export function icon(name, { size = 24, label } = {}) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  if (!ICONS[name]) console.error(`Symbol "${name}" fehlt in icons.js`);
  for (const [k, v] of Object.entries({ viewBox: '0 0 24 24', width: size, height: size, class: 'symbol', fill: 'none', stroke: 'currentColor', 'stroke-width': 2, 'stroke-linecap': 'round', 'stroke-linejoin': 'round' })) svg.setAttribute(k, v);
  if (label) { svg.setAttribute('role', 'img'); svg.setAttribute('aria-label', label); } else svg.setAttribute('aria-hidden', 'true');
  // Knoten statt innerHTML: So kommt die Seite ohne Ausnahme für Trusted Types aus.
  for (const [, tag, rest] of (ICONS[name] || '').matchAll(/<(\w+)([^>]*?)\/>/g)) {
    const part = document.createElementNS('http://www.w3.org/2000/svg', tag);
    for (const [, k, v] of rest.matchAll(/([\w-]+)="([^"]*)"/g)) part.setAttribute(k, v);
    svg.append(part);
  }
  return svg;
}

let counter = 0;
export const uid = (prefix = 'e') => `${prefix}-${++counter}`;

/** Zufallskennung. crypto.randomUUID gibt es über http nicht. */
export function randomId() {
  return Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, '0')).join('');
}

const loaded = new Map();
/** Lädt die Stildatei eines Bereichs genau einmal: await loadCss(import.meta.url, './photos.css') */
export function loadCss(base, file) {
  if (document.querySelector('link[href$="/css/alles.css"]')) return Promise.resolve(); // im fertigen Programm schon dabei
  const href = new URL(file, base).href;
  if (!loaded.has(href)) {
    loaded.set(href, new Promise((resolve, reject) => {
      document.head.append(h('link', { rel: 'stylesheet', href, on: { load: resolve, error: () => { loaded.delete(href); reject(new Error(`Stildatei fehlt: ${file}`)); } } }));
    }));
  }
  return loaded.get(href);
}

export const reducedMotion = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

let liveRegion;
/** Sagt einen Text für Vorleseprogramme an. */
export function announce(text) {
  if (!liveRegion) document.body.append(liveRegion = h('div', { class: 'nur-vorlesen', role: 'status' }));
  liveRegion.textContent = '';
  setTimeout(() => { liveRegion.textContent = text; }, 50);
}
