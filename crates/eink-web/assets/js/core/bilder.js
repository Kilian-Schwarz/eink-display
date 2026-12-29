// Bilder vom Rahmen, wenn die Seite vom Server kommt. Ein gewöhnliches <img> stellt alle Anfragen auf einmal und nach einem Fehler
// nie wieder eine. Darum läuft hier alles durch eine Reihe: was zu sehen ist zuerst, wenige zugleich, und was scheitert, kommt wieder dran.
// Welcher Weg der schnellere ist, entscheidet direkt.js. Zu Hause bleibt alles beim Browser.
import { connection } from './api.js';
import { far, key, remote } from './basis.js';
import { direct } from './direkt.js';
import { onImage } from './dom.js';

const SERVER = 4; // Der Server reicht je Person zwei zugleich durch; zwei stehen bereit, damit der Weg dorthin keine Pause macht.
const NEAR = 5; // Drei laufen zugleich, zwei stehen bereit.
const PATIENCE = 45000;
const PROBE = 3000; // So lange wartet die Reihe nach einem Fehler auf den einen, der vorfragt, dann geht ein zweiter dazu.
const LONGEST = 10000; // Pause zwischen zwei Versuchen, solange ein Bild zu sehen ist
const NEVER = [400, 404, 410, 413, 415, 422];
const KEPT = 300;
const WEIGHT = 32 << 20;
const STORED = 800;

const current = new WeakMap(); // <img> → gewünschte Adresse
const loading = new WeakMap(); // <img> → Ende des Ladens seiner Blob-Adresse
const mends = new WeakMap(); // <img> → so oft war der Blob unbrauchbar
const attached = new WeakSet();
const jobs = new Map(); // Adresse → { src, imgs, busy, tries, due }
const kept = new Map(); // Adresse → { url, size, open, gone }
let weight = 0;
let busy = 0;
let fails = 0;
let rest = 0;
let probed = 0;
let strict = false; // Die Pause hat der Server verlangt.
let timer = 0;

// --- Auf diesem Gerät gemerkt, gleich auf welchem Weg geholt: nur Adressen, die sich mit dem Inhalt ändern. haushalt.js räumt beim Abmelden auf. ---
// Fotonamen enden auf die Prüfsumme des Inhalts (store/photos.rs), r nennt die Drehung.
const lasting = (src) => /[?&]v=|\/thumb\/[^/?]*-[0-9a-f]{8}(-\d+)?\.\w+\?r=/.test(src);
let box = null;
let puts = 0;
async function trim(b) { const all = await b.keys(); for (const old of all.slice(0, Math.max(0, all.length - STORED))) await b.delete(old); }
function store() {
  box ||= globalThis.caches ? caches.open(key('bilder')).then((b) => { setTimeout(() => trim(b).catch(() => {}), 10000); return b; }).catch(() => null) : Promise.resolve(null);
  return box;
}
async function remembered(src) {
  const late = new Promise((go) => { setTimeout(go, 1000, null); });
  try { return await Promise.race([store().then((b) => b?.match(src)).then((r) => r?.blob()), late]); } catch { return null; }
}
const remember = (src, blob) => store().then((b) => b?.put(src, new Response(blob)).then(() => { if (++puts % 200 === 0) return trim(b); })).catch(() => { /* voll oder gesperrt */ });
const forget = (src) => store().then((b) => b?.delete(src)).catch(() => {});

// --- Blob-Adressen: frei erst, wenn kein <img> mehr daran lädt. ---
const free = (x) => { if (x.gone && !x.open) URL.revokeObjectURL(x.url); };
function drop(src) {
  const x = kept.get(src);
  if (!x) return;
  kept.delete(src);
  weight -= x.size;
  x.gone = true;
  free(x);
}
function keep(src, blob) {
  const x = { url: URL.createObjectURL(blob), size: blob.size, open: 0, gone: false };
  if (!/[?&][vr]=/.test(src)) { x.gone = true; return x; }
  drop(src);
  kept.set(src, x);
  weight += x.size;
  for (const old of kept.keys()) { if (old === src || (kept.size <= KEPT && weight <= WEIGHT)) break; drop(old); }
  return x;
}

function show(img, x) {
  const src = current.get(img);
  x.open++;
  const done = (bad) => {
    if (loading.get(img) !== done) return;
    loading.delete(img);
    x.open--;
    free(x);
    if (!bad || current.get(img) !== src) return;
    const often = (mends.get(img) || 0) + 1;
    mends.set(img, often);
    if (kept.get(src) === x) drop(src);
    forget(src);
    if (often > 2) giveUp(img); else want(img, src);
  };
  loading.get(img)?.(false);
  loading.set(img, done);
  img.addEventListener('load', () => done(false), { once: true });
  img.addEventListener('error', () => done(true), { once: true });
  delete img.dataset.laedt;
  img.src = x.url;
}
/** Das Bild gibt es nicht. Ab hier wie bei jedem <img>, das nicht lädt, siehe guardImages. */
function giveUp(img) {
  current.delete(img);
  delete img.dataset.laedt;
  img.dataset.nochmal = 'ja';
  img.dispatchEvent(new Event('error'));
}
/** Ein Blob ließ sich nicht zeigen: true, wenn er hier neu geholt wird. */
export function mended(img) {
  const done = loading.get(img);
  if (!done || !current.has(img)) return false;
  done(true);
  return current.has(img);
}

// --- Die Reihe ---
function distance(img) {
  if (!img.isConnected) return 0; // ausdrücklich verlangt, etwa zum Vorladen
  const r = img.getBoundingClientRect();
  return Math.max(0, r.top - innerHeight, -r.bottom) + Math.max(0, r.left - innerWidth, -r.right);
}
function next() {
  const now = Date.now();
  let best = null;
  let least = Infinity;
  for (const job of jobs.values()) {
    if (job.busy) continue;
    if (job.due > now) continue;
    const away = Math.min(...[...job.imgs].map(distance));
    if (away < least) { best = job; least = away; }
  }
  return best;
}
/** Was aus der Seite genommen wurde, braucht sein Bild nicht mehr. */
function tidy() {
  for (const job of jobs.values()) {
    for (const img of job.imgs) if (img.isConnected) attached.add(img); else if (attached.has(img)) job.imgs.delete(img);
    if (!job.imgs.size && !job.busy) jobs.delete(job.src);
  }
}
function wait(ms) { clearTimeout(timer); timer = setTimeout(pump, ms); }
function pump() {
  if (globalThis.document?.hidden) return;
  tidy();
  const now = Date.now();
  if (rest > now) { wait(rest - now); return; }
  // Nach einem Fehler fragt erst eines vor. Bleibt es hängen, etwa weil Server oder Rahmen mittendrin neu starteten, hält es die anderen nicht auf.
  const most = direct.near ? NEAR : SERVER;
  while (busy < (fails && now - probed < PROBE ? 1 : most)) { const job = next(); if (!job) break; probed = Date.now(); run(job); if (fails && busy > 1) break; }
  if (fails && busy && busy < most && jobs.size > busy) { wait(PROBE); return; }
  const due = Math.min(...[...jobs.values()].filter((x) => !x.busy && x.due > now).map((x) => x.due));
  if (due < Infinity) wait(Math.max(50, due - now));
}
const pause = (n) => Math.min(LONGEST, 1000 * 2 ** (n - 1)) * (0.8 + Math.random() * 0.4);

async function run(job) {
  job.busy = true;
  busy++;
  const control = new AbortController();
  const late = setTimeout(() => control.abort(), PATIENCE);
  let said = {};
  const before = fails;
  try { said = await direct.picture(job.src.slice(far.base.length), { signal: control.signal }); } catch { /* Netz weg oder zu langsam */ }
  clearTimeout(late);
  busy--;
  job.busy = false;
  const { status = control.signal.aborted ? 504 : 0, blob, code, after } = said;
  if (blob) {
    fails = 0;
    finish(job, blob);
    if (lasting(job.src)) remember(job.src, blob);
  } else if (NEVER.includes(status) || (code === 'falsche_antwort' && job.tries >= 2)) {
    jobs.delete(job.src);
    job.imgs.forEach(giveUp);
  } else {
    job.tries++;
    if (status === 504 || code === 'falsche_antwort') job.due = Date.now() + pause(job.tries + 1); // liegt an diesem Bild, die anderen gehen weiter
    else {
      strict = status === 429;
      if (fails === before) fails++; // Was zugleich scheitert, zählt einmal.
      rest = Date.now() + Math.max(pause(fails), strict ? (after || 5) * 1000 : 0);
    }
  }
  pump();
}
function finish(job, blob) {
  jobs.delete(job.src);
  const x = keep(job.src, blob);
  for (const img of job.imgs) if (current.get(img) === job.src) show(img, x);
  free(x);
}
function want(img, src) {
  const x = kept.get(src);
  if (x) { show(img, x); return; }
  let job = jobs.get(src);
  if (!job) {
    job = { src, imgs: new Set(), busy: false, tries: 0, due: 0 };
    jobs.set(src, job);
    if (lasting(src)) {
      job.busy = true; // Nachsehen kostet keinen Platz in der Reihe.
      remembered(src).then((blob) => { job.busy = false; if (blob?.size) finish(job, blob); else pump(); });
    }
  }
  job.imgs.add(img);
  if (!job.busy) queueMicrotask(pump);
}
/** Es geht wieder: nicht erst das Ende der Pause abwarten, außer der Server hat sie verlangt. */
function again() {
  if (!strict) { rest = 0; fails = 0; for (const job of jobs.values()) job.due = 0; }
  pump();
}

let watcher = null;
function near(img) {
  watcher ||= new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      const src = current.get(target);
      if (!src) { watcher.unobserve(target); continue; }
      if (isIntersecting) { if (target.dataset.laedt) want(target, src); else watcher.unobserve(target); continue; }
      // Wieder hinausgerollt: Was noch wartet, macht Platz. Kommt es zurück, meldet sich der Beobachter wieder.
      jobs.get(src)?.imgs.delete(target);
    }
  }, { rootMargin: '400px' });
  watcher.observe(img);
}

if (remote) {
  onImage((img, src, lazy) => {
    if (!src.startsWith(`${far.base}/`)) { current.delete(img); return false; }
    jobs.get(current.get(img))?.imgs.delete(img);
    current.set(img, src);
    if (!kept.has(src)) img.dataset.laedt = 'ja';
    if (lazy && !kept.has(src) && globalThis.IntersectionObserver) near(img); else want(img, src);
    return true;
  });
  document.addEventListener('visibilitychange', pump);
  addEventListener('online', again);
  direct.addEventListener('change', again);
  connection.addEventListener('change', () => { if (!connection.lost) again(); });
}
