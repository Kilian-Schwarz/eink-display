// Rundgang durch alle Bereiche am echten Programm. Schlägt fehl bei jeder unerwarteten Antwort ab 400, jedem
// Fehler im Browser, jedem kaputten Bild, jeder leeren Ansicht und jedem seitlichen Scrollen.
//
//   cargo build -p eink-app
//   PLAYWRIGHT=<ordner>/node_modules/playwright node crates/eink-web/dev/rundgang.cjs target/debug/eink [port] [bilderordner]
//
// Der Datenordner ist frisch und wird am Ende gelöscht; das Display ist aus (--panel none).
const { spawn } = require('node:child_process');
const fs = require('node:fs'); const os = require('node:os'); const path = require('node:path');
const { chromium } = require(process.env.PLAYWRIGHT || 'playwright');
const [bin, port = '4203', shots] = process.argv.slice(2);
if (!bin) { console.error('Aufruf: node rundgang.cjs <eink> [port] [bilderordner]'); process.exit(2); }
const BASE = `http://127.0.0.1:${port}`;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const fail = (where, what) => { bad++; console.log('FEHL', where, what); };

const send = async (method, url, body) => {
  const form = body instanceof FormData;
  const r = await fetch(BASE + url, { method, headers: form || !body ? {} : { 'content-type': 'application/json' }, body: form ? body : body && JSON.stringify(body) });
  const text = await r.text();
  if (!r.ok) throw new Error(`${method} ${url}: ${r.status} ${text.slice(0, 200)}`);
  return text ? JSON.parse(text) : null;
};
const box = (id, type, x, y, width, height, properties) => ({ id, type, x, y, width, height, rotation: 0, zIndex: 1, visible: true, properties });

/** Von allem etwas: Fotos, Sammlung, Seiten in Ordnern, Abfolge, Anlass, Schrift, frühere Fassung, Papierkorb. */
async function fillFrame() {
  await send('POST', '/update_settings', { setup_completed: true });
  const names = [];
  for (let i = 1; i <= 8; i++) {
    const f = new FormData();
    f.append('file', new Blob([fs.readFileSync(path.join(__dirname, `bilder/foto-${i}.jpg`))], { type: 'image/jpeg' }), `foto-${i}.jpg`);
    const made = await send('POST', '/api/photos', f);
    names.push(made.name || made.photo?.name || made.photos?.[0]?.name || made.filename);
  }
  if (names.some((n) => !n)) throw new Error('POST /api/photos nennt keinen Namen');
  const album = await send('POST', '/api/albums', { name: 'Urlaub an der See', photos: names.slice(0, 4) });
  await send('POST', '/api/albums', { name: 'Leer', photos: [] });
  const font = new FormData();
  font.append('file', new Blob([fs.readFileSync(path.join(__dirname, '../../eink-render/fonts/EinkSerif-Regular.ttf'))], { type: 'font/ttf' }), 'Hausschrift.ttf');
  await send('POST', '/api/media/fonts/upload', font);
  const canvas = { width: 800, height: 480, background: '#FFFFFF' };
  const page = (name, elements) => send('POST', '/api/designs', { name, canvas, elements });
  const kitchen = await page('Küche', [box('t', 'text', 40, 30, 720, 90, { content: 'Schöne Grüße', fontSize: 56, fontFamily: 'Hausschrift.ttf' }), box('u', 'widget_clock', 40, 150, 340, 200, { layout: 'digital_with_date' }), box('w', 'widget_weather', 420, 150, 340, 120, {}), box('k', 'widget_calendar', 420, 290, 340, 160, {})]);
  const show = await page('Diashow im Flur', [box('f', 'image', 0, 0, 800, 480, { image: names[0], resizeMode: 'cover', source: { kind: 'album', album: album.id, everyMinutes: 1440, order: 'shuffle' } })]);
  const single = await page('Ein sehr langer Name für eine Seite, die niemand so nennen würde', [box('f', 'image', 0, 0, 800, 480, { image: names[1], resizeMode: 'cover' })]);
  await send('PUT', `/api/designs/${kitchen.id}`, { ...(await send('GET', `/api/designs/${kitchen.id}`)), name: 'Küche am Morgen' });
  const folder = await send('POST', '/api/page-folders', { name: 'Zuhause', pages: [kitchen.id, show.id] });
  const { plan, rev } = await send('GET', '/api/plan');
  plan.playlists.push({ id: 'p-abfolge', name: 'Alles im Wechsel', every_minutes: 60, order: 'listed', items: [{ type: 'album', id: album.id }, { type: 'design', id: kitchen.id }] });
  plan.entries.push({ id: 'e-geburtstag', name: 'Geburtstag', enabled: true, show: { type: 'design', id: single.id }, when: { dates: { from: '07-14', to: '07-14', yearly: true }, weekdays: [], time: null } });
  await send('PUT', '/api/plan', { plan, rev });
  await send('POST', '/api/photos/bulk', { names: [names[7]], action: 'trash' });
  return { names, album, folder, kitchen, show, single };
}

/** Beobachtet einen Reiter; `where` nennt die Stelle in jeder Meldung. */
function watch(p, state) {
  p.on('response', (r) => { if (r.status() >= 400 && !state.allowed?.(r)) fail(state.where, `${r.status()} ${r.request().method()} ${r.url().replace(BASE, '')}`); });
  // Langsames nur nennen: ob der Browser wartete (Verbindung) oder der Rahmen (Antwort).
  const slow = (r, end) => { const t = r.timing(); if (!(t.startTime > 0)) return; const all = Date.now() - t.startTime; if (all > 5000) console.log(`langsam ${state.where} ${r.method()} ${r.url().replace(BASE, '')} ${end}: ${Math.round(all)} ms, gesendet nach ${Math.round(t.requestStart)}, Antwort ab ${Math.round(t.responseStart)}`); };
  p.on('requestfinished', (r) => slow(r, 'fertig')); p.on('requestfailed', (r) => slow(r, 'abgebrochen'));
  p.on('requestfailed', (r) => { const why = r.failure()?.errorText; if (why !== 'net::ERR_ABORTED') fail(state.where, `${why} ${r.url().replace(BASE, '')}`); });
  p.on('pageerror', (e) => fail(state.where, `Skriptfehler ${(e.stack || e.message).slice(0, 400)}`));
  // Antworten ab 400 meldet der Browser zusätzlich selbst; die zählt schon `response`.
  p.on('console', (m) => { if (['error', 'warning'].includes(m.type()) && !/Failed to load resource/.test(m.text())) fail(state.where, `Konsole ${m.text().slice(0, 300)}`); });
}

/** Wartet, bis nichts mehr lädt, und prüft das Ergebnis. */
async function look(p, where) {
  const open = () => p.evaluate(() => [...document.querySelectorAll('#inhalt .geruest, #inhalt [aria-busy=true], #inhalt .seitenbild[data-leer=ja]')].filter((e) => e.getClientRects().length).length
    + [...document.images].filter((i) => i.getClientRects().length && i.loading !== 'lazy' && !i.complete).length);
  let left = 1;
  for (let i = 0; i < 100 && left; i++) { await wait(200); left = await open(); }
  if (left) fail(where, `nach 20 s noch ${left} Stellen am Laden`);
  await p.evaluate(async () => { for (let y = 0; y < document.documentElement.scrollHeight; y += innerHeight) { scrollTo(0, y); await new Promise((r) => setTimeout(r, 60)); } scrollTo(0, 0); });
  await wait(300);
  const seen = await p.evaluate(() => ({
    empty: !document.querySelector('#inhalt')?.innerText.trim(),
    broken: [...document.images].filter((i) => i.getClientRects().length && i.complete && i.src && !i.naturalWidth).map((i) => i.src).concat([...document.querySelectorAll('.bild-fehlt')].map((e) => `Platzhalter statt „${e.getAttribute('aria-label')}“`)),
    wide: document.documentElement.scrollWidth - innerWidth,
    alarm: [...document.querySelectorAll('#inhalt [role=alert]')].filter((e) => e.getClientRects().length && e.innerText.trim()).map((e) => e.innerText.slice(0, 160)),
    links: [...document.querySelectorAll('a[href^="#"]')].map((a) => a.getAttribute('href')),
  }));
  if (seen.empty) fail(where, 'Ansicht ist leer');
  seen.broken.forEach((b) => fail(where, `kaputtes Bild ${b}`));
  if (seen.wide > 0) fail(where, `${seen.wide} px seitliches Scrollen`);
  seen.alarm.forEach((a) => fail(where, `Fehlermeldung ${a}`));
  return seen.links;
}

/** Gleiche Art von Ansicht nur so oft, wie sie sich unterscheidet. */
const sort = (hash) => hash.replace(/\?.*/, '').replace(/^#fotos\/bild\/.*/, '#fotos/bild/:').replace(/^#fotos\/album\/.*/, '#fotos/album/:');

async function tour(browser, w, height, made) {
  const context = await browser.newContext({ viewport: { width: w, height }, locale: 'de-DE', timezoneId: 'Europe/Berlin', isMobile: w < 600, hasTouch: w < 600 });
  const p = await context.newPage(); p.setDefaultTimeout(30000);
  // Ohne EINK_MANAGE_DEVICE verwaltet das Programm weder WLAN noch Updates und sagt das mit 409.
  const state = { where: '', allowed: (r) => r.status() === 409 && /\/api\/device\/(wifi|update)$/.test(r.url()) }; watch(p, state);
  const { names, album, folder, kitchen, show, single } = made;
  const wanted = ['#start', '#fotos', `#fotos/album/${album.id}`, `#fotos/bild/${encodeURIComponent(names[0])}`, '#fotos/hinzufuegen', '#fotos/papierkorb', '#seiten', `#seiten/ordner/${folder.id}`, '#seiten/neu', `#seiten/${kitchen.id}`, `#seiten/${kitchen.id}/gestalten`, `#seiten/${show.id}/gestalten`, `#seiten/${single.id}`, '#plan', '#plan/kalender', '#plan/neu', '#plan/abfolge/neu', '#plan/abfolge/p-abfolge', '#plan/e-geburtstag', '#geraet', '#geraet/ruhezeit', '#geraet/schriften'];
  // Dazu jeder Verweis, den die Oberfläche selbst zeigt; von jeder Vorlage und jedem Foto genügt eins.
  const todo = [...wanted]; const done = new Set(); const templates = new Set();
  while (todo.length) {
    const hash = todo.shift(); const key = sort(hash);
    if (done.has(key)) continue;
    if (/^#seiten\/neu\/./.test(hash)) { if (templates.size >= 3) continue; templates.add(hash); }
    done.add(key); state.where = `${w} ${hash}`;
    await p.goto('about:blank'); await p.goto(`${BASE}/designer${hash}`); await p.waitForSelector('#inhalt > *');
    const links = await look(p, state.where); console.log('gesehen', state.where);
    if (shots) await p.screenshot({ path: path.join(shots, `${w}${hash.replace(/[^a-z0-9]+/gi, '-').slice(0, 60)}.png`), fullPage: true });
    todo.push(...links.filter((l) => /^#(start|fotos|seiten|plan|geraet)/.test(l)));
  }
  // Über das Menü ohne Neuladen: Bereiche räumen hinter sich auf.
  for (const name of ['Fotos', 'Seiten', 'Plan', 'Gerät', 'Start', 'Plan']) {
    state.where = `${w} Menü ${name}`;
    await p.locator('.haupt').getByRole('link', { name, exact: true }).first().click(); await look(p, state.where);
  }
  // Der Knopf unter dem Displaybild führt zu dem, was gerade zu sehen ist.
  for (const [what, showing, label, hash] of [['Foto', { type: 'photo', name: names[2] }, 'Dieses Foto bearbeiten', `#fotos/bild/${encodeURIComponent(names[2])}`], ['Seite', { type: 'design', id: kitchen.id }, 'Diese Seite bearbeiten', `#seiten/${kitchen.id}`]]) {
    state.where = `${w} Start zeigt ${what}`;
    await send('POST', '/api/show_now', { show: showing, until: null });
    // Erst wenn das Display wirklich umgestellt hat: Der Knopf richtet sich nach dem Gezeigten, nicht nach dem Gewünschten.
    const wantedPage = JSON.stringify(what === 'Foto' ? { photo: names[2] } : { design: kitchen.id }); let page;
    for (let i = 0; i < 240; i++) { page = JSON.stringify((await send('GET', '/api/status')).shown?.page); if (page === wantedPage) break; await wait(500); }
    if (page !== wantedPage) { fail(state.where, `Display zeigt nach 2 min noch ${page}`); continue; }
    await p.goto('about:blank'); await p.goto(`${BASE}/designer#start`); await look(p, state.where);
    if (shots) await p.screenshot({ path: path.join(shots, `${w}-start-zeigt-${what}.png`), fullPage: true });
    try { await p.getByRole('link', { name: label }).first().click({ timeout: 8000 }); await look(p, state.where); if (!p.url().endsWith(hash)) fail(state.where, `führt zu ${p.url()}`); } catch (e) { fail(state.where, `Knopf „${label}“: ${e.message.split('\n')[0]}`); }
  }
  {
    state.where = `${w} Plan zeigt Seite`; await p.goto('about:blank'); await p.goto(`${BASE}/designer#plan`); await look(p, state.where);
    try { await p.locator('.plan-jetzt').getByRole('link', { name: 'Diese Seite bearbeiten' }).click({ timeout: 8000 }); await look(p, state.where); if (!p.url().endsWith(`#seiten/${kitchen.id}`)) fail(state.where, `führt zu ${p.url()}`); } catch (e) { fail(state.where, e.message.split('\n')[0]); }
  }
  // Zwei Fenster derselben Seite, beide ändern zugleich: Keines darf dem anderen sein Bild wegnehmen.
  {
    state.where = `${w} zwei Fenster`; const q = await context.newPage(); q.setDefaultTimeout(30000); watch(q, state); const pages = [p, q];
    const lost = []; for (const x of pages) x.on('response', (r) => { if (r.url().endsWith('/api/render') && r.status() !== 200) lost.push(r.status()); });
    for (const x of pages) { await x.goto('about:blank'); await x.goto(`${BASE}/designer#seiten/${kitchen.id}/gestalten`); await look(x, state.where); }
    for (let i = 0; i < 6; i++) await Promise.all(pages.map((x, n) => x.getByLabel('Name der Seite').fill(`Fenster ${n} ${i}`).then(() => wait(300))));
    for (const x of pages) await look(x, state.where);
    if (lost.length) fail(state.where, `Bild verloren: ${lost}`);
    await q.close();
  }
  await send('DELETE', '/api/show_now');
  console.log(`${w} px: ${done.size} Ansichten`);
  await context.close();
}

(async () => {
  const data = fs.mkdtempSync(path.join(os.tmpdir(), 'eink-rundgang-'));
  if (shots) fs.mkdirSync(shots, { recursive: true });
  const log = fs.openSync(path.join(data, '..', path.basename(data) + '.log'), 'w');
  const env = { ...process.env, EINK_PANEL: 'none' }; delete env.EINK_ADMIN_PASSWORD;
  const server = spawn(bin, ['serve', '--data', data, '--port', port, '--panel', 'none'], { env, stdio: ['ignore', log, log] });
  let browser;
  try {
    for (let i = 0; ; i++) { if (i > 100 || server.exitCode !== null) throw new Error('eink serve startet nicht'); try { if ((await fetch(`${BASE}/health`)).ok) break; } catch { /* noch nicht da */ } await wait(300); }
    const made = await fillFrame();
    browser = await chromium.launch();
    for (const [w, height] of [[390, 844], [1440, 900]]) await tour(browser, w, height, made);
  } catch (e) { fail('Abbruch', e.stack.slice(0, 600)); }
  await browser?.close();
  server.kill('SIGTERM');
  await new Promise((r) => (server.exitCode !== null ? r() : server.once('exit', r)));
  const lines = fs.readFileSync(path.join(data, '..', path.basename(data) + '.log'), 'utf8').split('\n').filter((l) => /panicked|ERROR/.test(l));
  lines.slice(0, 10).forEach((l) => fail('Protokoll', l.slice(0, 300)));
  fs.rmSync(data, { recursive: true, force: true }); fs.rmSync(`${data}.log`, { force: true });
  console.log(bad ? `${bad} Fehler` : 'Rundgang ohne Fehler');
  process.exit(bad ? 1 : 0);
})();
