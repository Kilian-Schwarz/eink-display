// Entwicklungsserver ohne Abhängigkeiten: node dev/server.mjs [port]   (Vorgabe 4173)
//   /designer   Oberfläche mit erfundenen Beispieldaten
//   /dev/       Musterseite aller Bausteine, dort auch die Störfälle umschalten
// Vorlage aller Antworten ist fixtures/api/ (index.json). Eigenes Verhalten haben nur Anmeldung, Zustand,
// Plan und "Jetzt anzeigen". Geänderte Dinge (PUT, PATCH) merkt sich der Server bis zum Neustart.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { dirname, extname, join, normalize } from 'node:path';
import { fileURLToPath } from 'node:url';
import { fotos, turned, reset as resetFotos } from './fotos.mjs';
import * as geraet from './geraet.mjs';
import * as rahmen from './frames.mjs';
import { langOf, page, script } from './sprache/seite.mjs';

const DEV = dirname(fileURLToPath(import.meta.url));
const ASSETS = join(DEV, '../assets');
const FIXTURES = join(DEV, '../../../fixtures/api');
const PORT = Number(process.argv[2] || 4173);
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.svg': 'image/svg+xml', '.woff2': 'font/woff2', '.png': 'image/png', '.jpg': 'image/jpeg', '.json': 'application/json', '.txt': 'text/plain; charset=utf-8', '.webmanifest': 'application/manifest+json' };
// So streng soll auch der echte Server sein: nichts von außen, keine Skripte im HTML.
const CSP = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self' blob: data:; connect-src 'self'; manifest-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

export const CASES = ['normal', 'leer', 'langsam', 'fehler', 'aus', 'stumm', 'abgemeldet', 'display', 'uhr'];
let mode = 'normal';
let signedIn = true;
let nachbarn = new URLSearchParams();
let refreshUntil = 0;
let pendingImage = null;
let rev = 1;

// --- Beispielantworten: Vorlage ist immer fixtures/api, Zeiten werden auf jetzt verschoben ---
const read = async (name) => JSON.parse(await readFile(join(FIXTURES, name), 'utf8'));
const index = (await read('index.json')).filter((x) => x.file && x.status < 300)
  .map((x) => ({ ...x, pattern: new RegExp(`^${x.route.replace(/[.]/g, '\\.').replace(/\{[^}]+\}/g, '[^/]+')}$`) }));
const base = new Date((await read('status.json')).clock.time).getTime();
const iso = (h) => new Date(Date.now() + h * 36e5).toISOString();
const STAMP = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z$/;
// Änderungszeiten bleiben je Lauf gleich, sonst hält der Editor jede Seite für woanders geändert.
const START = Date.now();
const shift = (value, now = Date.now()) => (typeof value === 'string' && STAMP.test(value) ? new Date(new Date(value).getTime() + now - base).toISOString()
  : Array.isArray(value) ? value.map((v) => shift(v, now)) : value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).map(([k, v]) => [k, k === 'updated_at' ? shift(v, START) : shift(v)])) : value);
const fixture = async (name) => shift(await read(`${name}.json`));

const saved = new Map(); // was Bereiche geändert haben, bis zum Neustart
let plan = (await read('plan.json')).plan;
const shown = { image: 'panel-seite' };
let override = null;

async function status() {
  const answer = await fixture('status');
  const now = Date.now();
  shown.page ||= answer.shown;
  if (pendingImage && now > refreshUntil) {
    shown.image = pendingImage.image;
    shown.page = { hash: String(now).padStart(32, '0'), page: pendingImage.page, reason: pendingImage.reason, since: new Date().toISOString() };
    pendingImage = null;
  }
  Object.assign(answer, { shown: shown.page, override });
  answer.net.name = 'Wohnzimmer';
  if (pendingImage && now > refreshUntil - 4000) answer.panel.state = 'refreshing';
  if (mode === 'leer') Object.assign(answer, { shown: null, next: null });
  if (mode === 'uhr') answer.clock.synced = false;
  if (mode === 'display') {
    Object.assign(answer.panel, { state: 'error', error: 'busy timeout' });
    Object.assign(answer.sources[0], { failing_since: iso(-7), error: 'offline' });
    answer.storage.free_mb = 90;
  } else for (const s of answer.sources) Object.assign(s, { failing_since: null, error: null });
  return geraet.status(answer);
}
const madePages = []; // neu angelegte Seiten, bis zum Neustart
// Mehr und unbequemere Einträge als in den Vorlagen, gleiche Felder.
async function designs() {
  const answer = await fixture('designs');
  const more = [['d-woche', 'Wochenplan der Familie'], ['d-lang', 'Geburtstage, Jahrestage und alles, was wir sonst nicht vergessen dürfen']];
  answer.designs.push(...more.map(([id, name]) => ({ ...answer.designs[1], id, name })));
  answer.designs.push(...madePages);
  answer.designs = answer.designs.map((d) => ({ ...d, folder: inFolder.get(d.id) || null }));
  return mode === 'leer' ? { designs: [] } : answer;
}
// Ordner für Seiten, mit Gedächtnis bis zum Neustart.
let pageFolders = [{ id: 'f-alt', name: 'Alt' }];
const inFolder = new Map([['d-advent', 'f-alt']]);
const folderCard = async (f) => ({ ...f, count: (await designs()).designs.filter((d) => d.folder === f.id).length });
const putInFolder = (pages, id) => { for (const page of pages || []) if (id) inFolder.set(page, id); else inFolder.delete(page); };
const nameTaken = (name, except) => pageFolders.some((f) => f.id !== except && f.name.toLowerCase() === name.toLowerCase());
const TAKEN = [409, { code: 'name_taken', message: 'Einen Ordner mit diesem Namen gibt es schon.' }];
async function pageFolderRoutes(method, path, b) {
  if (path === '/api/page-folders/move' && method === 'POST') { putInFolder(b.pages, b.folder); return { moved: b.pages, folder: b.folder || null }; }
  const [, id] = /^\/api\/page-folders(?:\/([^/]+))?$/.exec(path) || [];
  if (!path.startsWith('/api/page-folders')) return undefined;
  if (!id && method === 'GET') return mode === 'leer' ? [] : Promise.all(pageFolders.map(folderCard));
  if (!id && method === 'POST') {
    if (nameTaken(b.name)) return TAKEN;
    const folder = { id: `f-${Date.now().toString(36)}`, name: b.name };
    pageFolders.push(folder);
    putInFolder(b.pages, folder.id);
    return folderCard(folder);
  }
  const folder = pageFolders.find((f) => f.id === id);
  if (!folder) return [404, { code: 'not_found', message: 'Diesen Ordner gibt es nicht mehr.' }];
  if (method === 'PATCH') { if (nameTaken(b.name, id)) return TAKEN; folder.name = b.name; return folderCard(folder); }
  pageFolders = pageFolders.filter((f) => f !== folder);
  for (const [page, f] of inFolder) if (f === id) inFolder.delete(page);
  return { message: 'Ordner gelöscht, die Seiten bleiben.' };
}
// Eigene Vorlagen, mit Gedächtnis bis zum Neustart. Felder wie in src/api/templates.rs.
const ownPages = [];
let goneOwn = [];
let ownCount = 0;
const ownCard = (t) => ({ id: t.id, name: t.name, about: t.about, created_at: t.created_at, updated_at: t.updated_at, deleted_at: t.deleted_at || null, element_count: t.elements.length, photo: t.elements.some((e) => e.type === 'image') });
const makeOwn = (b) => { const t = { version: 2, id: `eigene-${(++ownCount).toString(16).padStart(8, '0')}`, name: b.name, about: b.about || '', created_at: iso(0), updated_at: iso(0), deleted_at: null, canvas: b.canvas, elements: b.elements || [] }; ownPages.unshift(t); return t; };
function ownTemplateRoutes(method, path, b) {
  const [, trash, id, what] = /^\/api\/(gone-)?templates(?:\/([^/]+))?(?:\/(duplicate|restore))?$/.exec(path) || [];
  if (!/^\/api\/(gone-)?templates/.test(path)) return undefined;
  const none = [404, { code: 'not_found', message: 'Diese Vorlage gibt es nicht mehr.' }];
  if (!id && method === 'GET') return (trash ? goneOwn : ownPages).map(ownCard);
  if (!id && method === 'POST') return b.name?.trim() ? makeOwn(b) : [400, { code: 'bad_name', message: 'Gib der Vorlage einen Namen mit höchstens 80 Zeichen.' }];
  const from = trash ? goneOwn : ownPages; const t = from.find((x) => x.id === id);
  if (!t) return none;
  if (what === 'duplicate') return makeOwn({ ...structuredClone(t), name: `Kopie von ${t.name}` });
  if (method === 'GET') return t;
  if (method === 'PATCH') return Object.assign(t, b, { updated_at: iso(0) });
  from.splice(from.indexOf(t), 1);
  if (what === 'restore') { t.deleted_at = null; ownPages.unshift(t); return t; }
  if (!trash) goneOwn.unshift(Object.assign(t, { deleted_at: iso(0) }));
  return { message: trash ? 'Endgültig gelöscht.' : 'Die Vorlage liegt im Papierkorb.' };
}
async function photos() {
  const answer = await fixture('photos');
  if (mode === 'leer') return { ...answer, photos: [], total: 0 };
  for (let i = 3; i <= 10; i++) answer.photos.push({ ...answer.photos[0], filename: `beispiel-${i}.jpg`, original_name: i === 4 ? 'Ein Ausflug mit einem wirklich sehr langen Dateinamen aus der Kamera 2026.jpg' : `Ausflug ${i}.jpg`, albums: i % 2 ? ['a-urlaub'] : [], taken_at: iso(-24 * 30 * i) });
  answer.total = answer.photos.length;
  return answer;
}
// Ein gefragter Tag: die Abschnitte der Vorlage, auf 00:00 bis 24:00 dieses Tags gelegt.
async function dayTimeline(day) {
  const { segments } = await read('plan_timeline.json');
  const start = Date.parse(`${day}T00:00:00Z`) - 36e5;
  const hours = [0, 6, 17, 18, 21, 24];
  const order = [3, 0, 1, 2, 3];
  return { segments: order.map((i, n) => ({ ...segments[i], from: new Date(start + hours[n] * 36e5).toISOString(), to: new Date(start + hours[n + 1] * 36e5).toISOString() })) };
}
const png = async (name) => readFile(join(DEV, 'bilder', `${name}.png`));

/** Rückgabe: Objekt (200), [status, Objekt] oder { file } */
const routes = {
  'GET /health': () => ({ status: 'ok', version: '0.1.0-dev' }),
  // GET /dev/nachbarn?n=0|1|3|gleich&suche=1 stellt die anderen Rahmen im Netz ein.
  'GET /api/neighbours': () => ({ searching: nachbarn.get('suche') === '1', frames: ({ 1: ['Flur'], 3: ['Flur', '<b>Gästezimmer</b> im Obergeschoss neben', 'Wohnzimmer'], gleich: ['Paper Pictures', 'Paper Pictures'] }[nachbarn.get('n')] || []).map((name, i) => ({ name, url: `http://192.168.1.${21 + i}${i === 1 ? ':5000' : ''}` })) }),
  'GET /api/auth/status': () => ({ name: 'Küche', password_set: true, authenticated: signedIn, away: geraet.zentrale.away }),
  'POST /api/auth/login': (b) => { if (b.password !== 'rahmen') return [401, { message: 'invalid password' }]; signedIn = true; if (mode === 'abgemeldet') mode = 'normal'; return { ok: true }; },
  'POST /api/auth/logout': () => { signedIn = false; return { ok: true }; },
  'GET /api/status': async () => { const s = { ...await status(), ...rahmen.following() }; return geraet.zentrale.away ? { ...s, net: { ...s.net, ssid: null, ip: null } } : s; },
  'GET /api/shown.png': () => ({ file: join(DEV, 'bilder', `${shown.image}.png`) }),
  'GET /api/designs': designs,
  'POST /api/designs': async (b) => {
    const { folder, ...page } = b;
    const design = { ...await fixture('post_designs'), ...page, id: `d-neu-${madePages.length + 1}`, created_at: iso(0), updated_at: iso(0) };
    madePages.push({ id: design.id, name: design.name, active: false, created_at: design.created_at, updated_at: design.updated_at, element_count: design.elements.length });
    putInFolder([design.id], folder);
    saved.set(`/api/designs/${design.id}`, design);
    return design;
  },
  'GET /api/thumbs': (b, q) => thumbs(b, q),
  'GET /api/plan': () => ({ plan, rev: String(rev), overlaps: [] }),
  'PUT /api/plan': (b) => { if (b.rev !== String(rev)) return [409, { code: 'conflict', message: 'Der Plan wurde inzwischen an einem anderen Gerät geändert.' }]; plan = b.plan; rev++; return { plan, rev: String(rev), overlaps: [] }; },
  'GET /api/photos/beispiel-1.jpg/history': () => [{ timestamp: '2026-12-20T18-20-00', extra: { rotate: 90, focus: { x: 0.2, y: 0.3 }, fit: 'cover', adjust: { auto: true, brightness: 20, contrast: 0, sharpness: 0, lift: 50 }, caption: '' } }],
  'GET /api/plan/history': () => ({ items: [{ timestamp: '2026-12-20T18-20-00', description: `${plan.entries.length} entries`, size: 900 }], next: null, total: 1, damaged: 0 }),
  'GET /api/plan/history/2026-12-20T18-20-00': () => ({ timestamp: '2026-12-20T18-20-00', plan: { ...plan, entries: plan.entries.slice(1) } }),
  'GET /api/gone-designs': () => [],
  'GET /api/plan/timeline': async (_b, q) => (mode === 'leer' ? { segments: [] } : /^\d{4}-\d\d-\d\d$/.test(q.get('from') || '') ? dayTimeline(q.get('from')) : fixture('plan_timeline')),
  'POST /api/show_now': (b) => {
    override = b;
    if (b.show.hold) return { accepted: true, starts_in_s: 0, takes_s: 0 };
    refreshUntil = Date.now() + 9000;
    pendingImage = { page: b.show.type === 'design' ? { design: b.show.id } : { photo: b.show.name || 'beispiel-1.jpg' }, reason: { kind: 'override' }, image: b.show.type === 'design' ? 'panel-seite' : 'panel-foto' };
    return { accepted: true, starts_in_s: 4, takes_s: 5 };
  },
  'DELETE /api/show_now': () => { override = null; refreshUntil = Date.now() + 5000; pendingImage = { page: { design: 'd-kueche' }, reason: { kind: 'default' }, image: 'panel-seite' }; return { accepted: true, starts_in_s: 0, takes_s: 5 }; },
  'POST /api/render': async (b) => {
    const isPage = !!(b.page.design || b.page.inline || b.page === 'plan_at');
    return { hash: 'b'.repeat(32), width: 800, height: 480, mode: b.mode || 'mono', png: (await png(isPage ? 'panel-seite' : b.mode === 'gray4' ? 'panel-foto-grau' : 'panel-foto')).toString('base64'), boxes: isPage ? (await fixture('post_render')).boxes : [], loading: false };
  },
  'GET /api/photos': photos,
  'GET /api/albums': () => (mode === 'leer' ? [] : fixture('albums')),
  'POST /api/dev/speichern': (b) => b, // nur für die Musterseite
};
const picture = (name) => { let n = 0; for (const c of name) n = (n * 31 + c.charCodeAt(0)) >>> 0; return { file: join(DEV, 'bilder', `foto-${(n % 8) + 1}.jpg`) }; };
// Vorschaubilder: alles vorhanden; neu Angelegtes braucht beim ersten Fragen einen Moment.
const drawn = new Map();
const thumbs = async (_b, q) => {
  const pages = ['builtin', ...(await designs()).designs.map((d) => `design:${d.id}`)];
  for (const p of pages) if (!drawn.has(p)) drawn.set(p, 0);
  for (const p of JSON.parse(q.get('want') || '[]')) if (!drawn.has(p)) drawn.set(p, Date.now() + 1500);
  return { items: Object.fromEntries([...drawn].filter(([, at]) => at <= Date.now()).map(([p]) => [p, { v: '0000000000000001-0', fresh: true }])) };
};
const files = [
  [/^GET \/api\/thumbs\/image$/, (_m, q) => ({ file: join(DEV, `bilder/panel-${q.get('page').startsWith('photo:') ? 'foto' : 'seite'}.png`) })],
  [/^GET \/(?:api\/media\/images\/thumb|image)\/([^/]+)$/, (m) => picture(m[1])],
  [/^GET \/api\/photos\/[^/]+\/panel\.png$/, () => ({ file: join(DEV, 'bilder/panel-foto.png') })],
  [/^GET \/preview$/, () => ({ file: join(DEV, 'bilder/panel-seite.png') })],
];

/** Alles ohne eigenes Verhalten: Vorlage aus fixtures/api. PUT und PATCH merken sich die Änderung. */
async function fromFixture(method, path, data) {
  if (method === 'GET' && saved.has(path)) return saved.get(path);
  const hit = index.find((x) => x.method === method && x.path === path) || index.find((x) => x.method === method && x.pattern.test(path));
  if (!hit) return null;
  const answer = shift(await read(hit.file));
  if (!['PUT', 'PATCH'].includes(method) || Array.isArray(answer)) return [hit.status, answer];
  const { base, ...change } = data;
  const now = { ...answer, ...saved.get(path) };
  if (path.startsWith('/api/designs/') && base && base !== now.updated_at) return [409, { code: 'seite_geaendert', message: 'Diese Seite wurde inzwischen an einem anderen Gerät geändert.', updated_at: now.updated_at }];
  const next = { ...now, ...change, ...(path.startsWith('/api/designs/') && { updated_at: new Date().toISOString() }) };
  saved.set(path, next);
  return next;
}
async function body(request) {
  const chunks = [];
  for await (const c of request) chunks.push(c);
  const raw = Buffer.concat(chunks);
  const type = request.headers['content-type'] || '';
  if (type.startsWith('multipart/form-data')) return { multipart: raw, type };
  if (!type.startsWith('application/json')) return {};
  return raw.length ? JSON.parse(raw) : {};
}
const send = (res, code, type, data, more) => { res.writeHead(code, { 'Content-Type': type, 'Content-Security-Policy': CSP, 'Cache-Control': 'no-cache', ...more }); res.end(data); };
const json = (res, code, data) => send(res, code, 'application/json', JSON.stringify(data));
const file = async (res, path) => send(res, 200, TYPES[extname(path)] || 'application/octet-stream', await readFile(path));
const inside = (root, path) => { const full = join(root, normalize(`/${path}`)); return full; };

createServer(async (req, res) => {
  const { pathname, searchParams } = new URL(req.url, 'http://x');
  try {
    if (pathname === '/') { res.writeHead(302, { Location: '/designer' }); return res.end(); }
    if (pathname === '/designer') { if (!signedIn) { res.writeHead(302, { Location: '/login' }); return res.end(); } return send(res, 200, TYPES['.html'], (await page(join(ASSETS, 'index.html'), langOf(req))).replace('data-display="de"', `data-display="${geraet.language()}"`), langOf(req).keep); }
    if (pathname === '/login') return send(res, 200, TYPES['.html'], await page(join(ASSETS, 'login.html'), langOf(req)), langOf(req).keep);
    if (pathname === '/frames') return send(res, 200, TYPES['.html'], await page(join(ASSETS, 'frames.html'), langOf(req)), langOf(req).keep);
    if (pathname === '/static/js/texte-de.js') return send(res, 200, TYPES['.js'], script([join(ASSETS, 'texte/de')], langOf(req).lang));
    if (pathname.startsWith('/static/')) return await file(res, inside(ASSETS, decodeURIComponent(pathname.slice(8))));
    if (await geraet.setup(req, res, new URL(req.url, 'http://x'), body, ASSETS, json)) return undefined;
    if (pathname === '/dev/rahmen') return json(res, 200, rahmen.set(searchParams));
    if (pathname === '/dev/nachbarn') { nachbarn = searchParams; return json(res, 200, { ok: true }); }
    if (pathname === '/dev/fotos') { resetFotos(); return json(res, 200, { ok: true }); }
    if (pathname === '/dev/ordner') { pageFolders = [{ id: 'f-alt', name: 'Alt' }]; inFolder.clear(); inFolder.set('d-advent', 'f-alt'); return json(res, 200, { ok: true }); }
    if (pathname === '/dev/fall') {
      if (!CASES.includes(searchParams.get('name'))) return json(res, 400, { message: CASES.join(', ') });
      mode = searchParams.get('name');
      signedIn = mode !== 'abgemeldet';
      return json(res, 200, { mode });
    }
    if (pathname.startsWith('/dev')) return await file(res, inside(DEV, decodeURIComponent(pathname.slice(4)) === '' || pathname === '/dev/' ? 'muster.html' : decodeURIComponent(pathname.slice(4))));

    const auth = pathname.startsWith('/api/auth/');
    const writing = !['GET', 'HEAD'].includes(req.method);
    const data = await body(req);
    if (mode === 'aus') return req.socket.destroy();
    if (mode === 'stumm') return undefined;
    if (mode === 'langsam') await new Promise((r) => { setTimeout(r, 2500); });
    if (!signedIn && !auth && pathname !== '/api/neighbours') return json(res, 401, { message: 'authentication required' });
    if (mode === 'fehler' && writing && !auth) return json(res, 500, { message: 'internal error' });
    // Herkunftsprüfung wie Vertrag 3.1 Punkt 8
    if (writing && req.headers.origin && req.headers.origin !== `http://${req.headers.host}`) return json(res, 403, { message: 'cross-origin request rejected' });
    const key = `${req.method} ${pathname}`;
    if (geraet.zentrale.refused(req.method, pathname)) return json(res, 403, { code: 'nur_zuhause', message: 'Das geht nur zu Hause, im WLAN des Rahmens.' });
    if (geraet.restarting(pathname)) return req.socket.destroy();
    let result = await fotos(req.method, pathname, searchParams, data, mode, photos);
    const small = /^\/api\/media\/images\/thumb\/([^/]+)$/.exec(pathname);
    const deliver = async (buffer, type) => { const svg = small && turned(decodeURIComponent(small[1]), buffer, type); return send(res, 200, svg ? 'image/svg+xml' : type, svg || buffer); };
    if (result?.buffer) return await deliver(result.buffer, result.type);
    result ??= await geraet.device(req.method, pathname, data, fixture);
    if (result?.buffer) return await deliver(result.buffer, result.type);
    if (pathname.startsWith('/api/frames')) result ??= await rahmen.answer(req.method, pathname, data, searchParams);
    result ??= await pageFolderRoutes(req.method, pathname, data);
    result ??= ownTemplateRoutes(req.method, pathname, data);
    result ??= await routes[key]?.(data, searchParams);
    if (result === undefined) for (const [pattern, fn] of files) { const m = pattern.exec(key); if (m) { result = fn(m, searchParams); break; } }
    if (result === undefined) result = await fromFixture(req.method, decodeURIComponent(pathname), data);
    if (!result) return json(res, 404, { message: `Kein Beispiel für ${key}` });
    if (result.file) return await deliver(await readFile(result.file), TYPES[extname(result.file)]);
    if (Array.isArray(result) && typeof result[0] === 'number') return json(res, result[0], result[1]);
    return json(res, 200, result);
  } catch (error) {
    if (error.code === 'ENOENT' || error.code === 'EISDIR') return send(res, 404, 'text/plain; charset=utf-8', 'Nicht gefunden');
    console.error(error);
    return json(res, 500, { message: String(error) });
  }
}).listen(PORT, '127.0.0.1', () => console.log(`http://127.0.0.1:${PORT}/designer   http://127.0.0.1:${PORT}/dev/   (Passwort: rahmen)`));
