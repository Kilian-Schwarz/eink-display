// Kleine Vorschaubilder der Seiten. Der Rahmen zeichnet sie im Voraus; hier wird nur gezeigt, was es schon gibt,
// auch wenn es veraltet ist, und still ersetzt, sobald das neue da ist.
import { api } from './api.js';
import { at, key } from './basis.js';
import { mended } from './bilder.js';
import { h, icon, setImage } from './dom.js';
import { frame } from './status.js';
import { t } from './sprache.js';

const known = new Map(); // Seite -> { v, fresh }
const open = new Set(); // Bilder, die gerade zu sehen sind
const STORE = key('vorschaubilder');
try { for (const [page, v] of Object.entries(JSON.parse(localStorage.getItem(STORE) || '{}'))) known.set(page, { v, fresh: false }); } catch { /* dann eben leer */ }

/** Name einer Seite: { design } | { photo } | { version: [id, zeit] } | 'builtin' */
export const thumbName = (page) => (page.design ? `design:${page.design}` : page.photo ? `photo:${page.photo.name || page.photo}` : page.version ? `version:${page.version.join('/')}` : 'builtin');
const address = (name, v) => at(`/api/thumbs/image?page=${encodeURIComponent(name)}&v=${encodeURIComponent(v)}`);

let timer = null;
let asking = null;
let misses = 0;
let pause = 0;
/** So viele Namen, wie in eine Adresse passen: Zu lange weist der Server unterwegs ab. Der Rest kommt beim nächsten Mal. */
export function wanted(names) {
  const some = names.slice(0, 40);
  while (some.length > 1 && encodeURIComponent(JSON.stringify(some)).length > 3000) some.pop();
  return encodeURIComponent(JSON.stringify(some));
}
/** Fragt nach dem Stand. want: Seiten, die der Rahmen vorziehen soll. */
function ask(want) {
  asking ||= api.get(`/api/thumbs?want=${wanted(want)}`).then(({ items }) => {
    known.clear();
    for (const [name, item] of Object.entries(items)) known.set(name, item);
    try { localStorage.setItem(STORE, JSON.stringify(Object.fromEntries([...known].map(([k, x]) => [k, x.v])))); } catch { /* voll oder gesperrt */ }
    misses = 0;
  }, () => { misses++; }).finally(() => { asking = null; });
  return asking;
}
const waiting = () => [...open].filter((x) => !known.get(x.name)?.fresh || x.shown !== known.get(x.name).v);
function later(ms) {
  clearTimeout(timer);
  timer = setTimeout(async () => {
    for (const x of open) if (x.gone()) open.delete(x);
    if (!open.size) return;
    if (!document.hidden) {
      await ask([...new Set(waiting().map((x) => x.name))]);
      for (const x of open) x.paint();
    }
    if (!waiting().length) return;
    pause = Math.min(5000, (pause || 500) * 1.4);
    later(pause);
  }, ms);
}
const refresh = () => { pause = 0; later(0); };
document.addEventListener('visibilitychange', () => { if (!document.hidden && open.size) refresh(); });

const picture = (src) => new Promise((resolve, reject) => { const img = new Image(); img.onload = () => resolve(img); img.onerror = reject; setImage(img, src); });

/**
 * Vorschaubild einer Seite als Element im Format 5:3. Nie leer: bis zum ersten Bild steht ein Gerüst,
 * danach immer das letzte. page wie bei thumbName.
 */
export function pageImage(page, { alt = '', signal } = {}) {
  const name = thumbName(page);
  const el = h('span', { class: 'seitenbild', data: { leer: 'ja' }, role: 'img', aria: { label: alt || undefined, hidden: alt ? undefined : true } });
  const born = Date.now();
  let seen = false;
  const entry = {
    name, shown: null, loading: null,
    // Neue Elemente hängen anfangs noch nicht im Dokument.
    gone: () => { seen ||= el.isConnected; return signal?.aborted || (!el.isConnected && (seen || Date.now() - born > 10000)); },
    async paint() {
      const item = known.get(name);
      if (!item) { if (misses > 1 && !entry.shown) el.dataset.leer = 'fehlt'; return; }
      if (item.v === entry.shown || item.v === entry.loading) return;
      entry.loading = item.v;
      try {
        const img = await picture(address(name, item.v));
        if (entry.loading !== item.v) return;
        img.alt = '';
        el.replaceChildren(img);
        entry.shown = item.v;
        el.dataset.leer = 'nein';
      } catch { if (known.get(name) === item) known.delete(name); } finally { if (entry.loading === item.v) entry.loading = null; }
    },
  };
  open.add(entry);
  // Bekanntes ohne Umweg: Aus dem Zwischenspeicher steht es im selben Augenblick da.
  const item = known.get(name);
  if (item) {
    const img = h('img', { src: address(name, item.v), alt: '', decoding: 'sync', on: { error: () => { if (entry.shown !== item.v) return; entry.shown = null; el.replaceChildren(); el.dataset.leer = 'ja'; known.delete(name); refresh(); } } });
    el.append(img);
    entry.shown = item.v;
    el.dataset.leer = 'nein';
  }
  refresh();
  return el;
}

const TEMPLATES = new URL('../../templates/', import.meta.url).pathname;
/** Fertiges Beispielbild einer Vorlage; tpl ist ihr Eintrag aus dem Verzeichnis und nennt seine Sprache, wenn es nicht Deutsch ist. */
export const templateImage = (tpl) => `${TEMPLATES}${tpl.dir ? `${tpl.dir}/` : ''}${tpl.id}${tpl.lang ? `.${tpl.lang}` : ''}${frame.status?.panel.mode === 'color6' ? '-farbe' : ''}.webp`;

/**
 * Nirgends ein kaputtes Bild: Jedes <img> der Oberfläche, das nicht lädt, wird nach einer Sekunde noch einmal versucht
 * und weicht dann einem gestalteten Platzhalter. Einmal beim Start aufrufen.
 */
export function guardImages() {
  addEventListener('error', (event) => {
    const img = event.target;
    if (!(img instanceof HTMLImageElement) || img.closest('.seitenbild')) return; // die kümmern sich selbst
    event.stopImmediatePropagation();
    if (mended(img)) return; // unterwegs holt bilder.js es neu
    if (!img.dataset.nochmal) {
      img.dataset.nochmal = 'ja';
      const { src } = img;
      setTimeout(() => { if (img.isConnected && img.src === src) { img.removeAttribute('src'); img.src = src; } }, 1000);
      return;
    }
    img.replaceWith(h('span', { class: `${img.className} bild-fehlt`.trim(), role: 'img', aria: { label: img.alt || t('Picture cannot be loaded') } }, icon('image')));
  }, true);
  addEventListener('load', (event) => { if (event.target.dataset?.nochmal) event.target.dataset.nochmal = 'da'; }, true);
}

/** Zeigt in einem großen panelView sofort das Vorschaubild, bis das echte da ist. */
export async function hint(view, page, { signal } = {}) {
  const name = thumbName(page);
  try {
    if (!known.has(name)) await ask([name]);
    const item = known.get(name);
    if (!item || signal?.aborted) return;
    view.hint(await picture(address(name, item.v)));
  } catch { /* das echte Bild kommt ohnehin */ }
}
