// Die Reihe der Bilder, mit nachgebautem <img>, Beobachter, Speicher und Weg.
import '../../../../dev/sprache/deutsch.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';

globalThis.location = { pathname: '/r/abc12345/', hash: '' };
globalThis.innerHeight = 1000;
globalThis.innerWidth = 1000;
const windowed = new EventTarget();
globalThis.addEventListener = windowed.addEventListener.bind(windowed);
const wait = (ms = 5) => new Promise((r) => setTimeout(r, ms));
const until = async (f) => { for (let i = 0; i < 1500 && !f(); i++) await wait(10); }; // der Rechner kann beschäftigt sein
class Img extends EventTarget {
  dataset = {};
  isConnected = true;
  top = 0;
  sources = [];
  getBoundingClientRect() { return { top: this.top, bottom: this.top + 100, left: 0, right: 100 }; }
  set src(v) { this.sources.push(v); if (Img.loads) queueMicrotask(() => this.dispatchEvent(new Event(Img.bad?.(this) ? 'error' : 'load'))); }
  get src() { return this.sources.at(-1); }
}
Img.loads = true;
globalThis.document = Object.assign(new EventTarget(), { hidden: false, createElement: () => new Img() });
let eye;
globalThis.IntersectionObserver = class { constructor(f) { eye = this; this.f = f; this.all = new Set(); } observe(x) { this.all.add(x); } unobserve(x) { this.all.delete(x); } see(x, isIntersecting = true) { if (this.all.has(x)) this.f([{ target: x, isIntersecting }]); } };
const disk = new Map();
globalThis.caches = { open: async () => ({ match: async (k) => disk.has(k) ? new Response(disk.get(k)) : undefined, put: async (k, r) => { disk.set(k, await r.blob()); }, delete: async (k) => disk.delete(k), keys: async () => [...disk.keys()] }) };
const revoked = [];
URL.revokeObjectURL = (u) => revoked.push(u);

const { direct } = await import('../direkt.js');
const { setImage } = await import('../dom.js');
const { mended } = await import('../bilder.js');
let asked = [];
let at = 0;
let most = 0;
let answer;
const good = () => ({ blob: new Blob(['x'], { type: 'image/png' }) });
direct.picture = async (path) => { asked.push(path); most = Math.max(most, ++at); try { return await answer(path); } finally { at--; } };
const reset = (f = good) => { asked = []; most = 0; answer = f; };
const P = '/r/abc12345/api/media/images/thumb/';
const img = (name, lazy = false, top = 0) => { const x = new Img(); x.top = top; setImage(x, P + name, lazy); return x; };
const shown = (x) => /^blob:/.test(x.src || '') && !x.dataset.laedt;

test('höchstens vier zugleich, Sichtbares zuerst, jede Adresse einmal', async () => {
  reset(() => wait(10).then(good));
  const all = Array.from({ length: 12 }, (_, i) => img(`a${i}?r=0`, false, i < 8 ? 3000 + i : 0));
  const twin = img('a0?r=0', false, 3000);
  await until(() => all.every(shown));
  assert.ok(all.every(shown) && shown(twin) && twin.src === all[0].src);
  assert.deepEqual([asked.length, most], [12, 4]);
  assert.deepEqual(asked.slice(0, 4).map((x) => x.match(/a\d+/)[0]), ['a8', 'a9', 'a10', 'a11']);
});
test('429, 503 und Netzfehler: Pause für alle, dann kommt jedes Bild; der Server wird nicht bestürmt', async () => {
  let n = 0;
  reset(() => { n++; if (n === 1) return { status: 503, code: 'offline', after: 5 }; if (n === 2) throw new TypeError('x'); return good(); });
  const all = Array.from({ length: 6 }, (_, i) => img(`b${i}?r=0`));
  await wait(400);
  assert.ok(n <= 4, `vier waren unterwegs, danach Ruhe: ${n}`);
  await until(() => all.every(shown));
  assert.ok(all.every(shown));
  assert.ok(asked.length <= 8, String(asked.length));
  assert.ok(all.every((x) => !x.dataset.nochmal), 'nie ein kaputtes Bild dazwischen');
});
test('Hängt der, der vorfragt, warten die anderen nicht auf ihn', async () => {
  let n = 0;
  let hang;
  reset(() => { n++; if (n <= 4) return { status: 503, code: 'offline' }; return n === 5 ? new Promise((r) => { hang = () => r(good()); }) : good(); });
  const all = Array.from({ length: 7 }, (_, i) => img(`v${i}?r=0`));
  await until(() => all.filter(shown).length === 6);
  assert.equal(all.filter(shown).length, 6);
  hang();
  await wait(80);
});
test('429 hält sich an die verlangte Pause, auch wenn der direkte Weg wechselt', async () => {
  let n = 0;
  reset(() => (n++ ? good() : { status: 429, code: 'zu_oft', after: 2 }));
  const x = img('c?r=0');
  await wait(50);
  direct.dispatchEvent(new Event('change'));
  await wait(1000);
  assert.equal(n, 1);
  await wait(1300);
  assert.ok(shown(x));
});
test('kommt der direkte Weg, geht es ohne Rest der Pause weiter', async () => {
  let n = 0;
  reset(() => (n++ ? good() : { status: 503, code: 'offline' }));
  const x = img('d?r=0');
  await wait(80);
  direct.dispatchEvent(new Event('change'));
  await wait(80);
  assert.ok(shown(x));
});
test('Gibt es nicht: ein Fehler, keine Wiederholung', async () => {
  reset(() => ({ status: 404 }));
  const x = new Img();
  let errors = 0;
  x.addEventListener('error', () => { errors++; });
  setImage(x, `${P}e?r=0`);
  await wait(80);
  assert.deepEqual([errors, asked.length, x.dataset.nochmal, x.dataset.laedt], [1, 1, 'ja', undefined]);
});
test('Faules lädt erst im Bild; wieder hinausgerollt macht es Platz und kommt später dran', async () => {
  reset();
  const [a, b] = [img('f1?r=0', true), img('f2?r=0', true)];
  await wait();
  assert.equal(asked.length, 0);
  eye.see(a); eye.see(b); eye.see(b, false);
  await wait(80);
  assert.ok(shown(a) && !shown(b) && asked.length === 1);
  eye.see(b);
  await wait(80);
  assert.ok(shown(b));
});
test('Ausgetauschte Elemente belegen keinen Platz, das neue bekommt das Bild', async () => {
  const goes = [];
  reset(() => new Promise((r) => { goes.push(() => r(good())); }));
  for (let i = 0; i < 4; i++) img(`g${i}?r=0`);
  await wait();
  const old = img('g9?r=0');
  await wait();
  document.dispatchEvent(new Event('visibilitychange'));
  old.isConnected = false;
  const fresh = img('g9?r=0');
  answer = good;
  goes.forEach((go) => go());
  await wait(80);
  assert.ok(shown(fresh) && !old.src);
  assert.equal(asked.filter((x) => /g9/.test(x)).length, 1);
});
test('Neue Adresse am selben Element: Die alte Antwort überschreibt sie nicht', async () => {
  const goes = {};
  reset((path) => new Promise((r) => { goes[path.match(/h\d/)[0]] = () => r(good()); }));
  const x = img('h1?r=0');
  await wait();
  setImage(x, `${P}h2?r=0`);
  await wait();
  goes.h2(); await wait();
  goes.h1(); await wait();
  assert.equal(x.sources.length, 1);
});
test('Blob: frei erst nach dem Laden; ein unbrauchbarer wird neu geholt, ein dritter nicht', async () => {
  reset();
  Img.loads = false;
  revoked.length = 0;
  const x = img('i.jpg');
  await wait(80);
  assert.equal(revoked.length, 0, 'noch nicht geladen');
  x.dispatchEvent(new Event('load'));
  assert.deepEqual(revoked, [x.src]);
  const y = img('j?r=0');
  await wait(80);
  assert.ok(mended(y));
  await wait(80);
  assert.ok(shown(y) && y.sources.length === 2 && asked.length === 3);
  y.dispatchEvent(new Event('load'));
  assert.ok(!revoked.includes(y.src), 'gemerkt bleibt gemerkt');
  assert.ok(!mended(new Img()));
  Img.loads = true;
});
test('Mit Prüfzeichen: beim nächsten Öffnen ohne Anfrage; ohne Prüfzeichen nie auf der Platte', async () => {
  reset();
  img('k?r=0&v=1'); img('k?r=0'); img('see-5064b8eb.jpg?r=90'); img('see-5064b8eb.jpg'); img('see-20241231x.jpg?r=0');
  await wait(80);
  assert.deepEqual([...disk.keys()], [`${P}k?r=0&v=1`, `${P}see-5064b8eb.jpg?r=90`]);
  disk.set(`${P}l?r=0&v=1`, new Blob(['y'], { type: 'image/png' }));
  asked = [];
  const x = img('l?r=0&v=1');
  await wait(80);
  assert.ok(shown(x) && !asked.length);
});
test('Verborgen ruht die Reihe; anderes als Bilder des Rahmens bleibt beim Browser', async () => {
  reset();
  document.hidden = true;
  const x = img('m?r=0');
  await wait(80);
  assert.equal(asked.length, 0);
  document.hidden = false;
  document.dispatchEvent(new Event('visibilitychange'));
  await wait(80);
  assert.ok(shown(x));
  const y = new Img();
  setImage(y, '/static/x.webp');
  assert.equal(y.src, '/static/x.webp');
});
