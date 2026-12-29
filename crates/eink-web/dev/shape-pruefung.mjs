// Prüft core/shape.js gegen echte Antworten: erst node server.mjs 4252, dann node shape-pruefung.mjs [http://127.0.0.1:4252]
// Ehrliche Antworten müssen unverändert durchkommen. Was wegfällt, wird genannt und muss in OHNE stehen.
import './sprache/deutsch.mjs';
import { readFileSync, readdirSync } from 'node:fs';
import { check, checkError, clean } from '../assets/js/core/shape.js';

const base = process.argv[2] || 'http://127.0.0.1:4252';
// Liest die Oberfläche unterwegs nicht.
const OHNE = /^(\[\]\.uses: 0 statt undefined|clock\.extra_wh_day|panel\.error|wear\.forecast|sources\[\]\.error|net\.(mode|ssid|ip|signal)|uptime_s|rss_kb|meta|extra|overlaps|storage\..*|clock\.(kind|page|partials)|warning|clock\.why: |failed\[\]\.message: )/;
let bad = 0;
const say = (ok, text) => { if (!ok) bad++; console.log(ok ? 'gut  ' : 'FEHLT', text); };
const diff = (a, b, path = '') => {
  if (Array.isArray(a)) return a.length !== b?.length ? [`${path}: ${a.length} statt ${b?.length}`] : a.flatMap((x, i) => diff(x, b[i], `${path}[]`));
  if (a && typeof a === 'object') return !b ? [`${path} fehlt`] : Object.keys(a).flatMap((k) => (k in b ? diff(a[k], b[k], path ? `${path}.${k}` : k) : [`${path ? `${path}.` : ''}${k}`]));
  return Object.is(a, b) ? [] : [`${path}: ${JSON.stringify(a)} wird ${JSON.stringify(b)}`];
};
const honest = (name, method, path, data) => { let out; try { out = check(method, path, data); } catch { say(false, `${name}: ganz abgelehnt`); return; } if (!out) { say(false, `${name}: keine Form`); return; } const lost = [...new Set(diff(data, out))].filter((x) => !OHNE.test(x)); say(!lost.length, `${name} ${lost.slice(0, 6).join(' | ')}`); };

const cookie = (await fetch(`${base}/api/auth/login`, { method: 'POST', headers: { 'content-type': 'application/json', origin: base }, body: '{"password":"rahmen"}' })).headers.getSetCookie().map((c) => c.split(';')[0]).join('; ');
for (const path of ['/api/status', '/api/photos?limit=500', '/api/albums', '/api/trash', '/api/designs', '/api/page-folders', '/api/plan', `/api/plan/timeline?from=${new Date().toISOString()}&days=7`, '/api/thumbs?want=%5B%5D']) honest(`Server ${path}`, 'GET', path, await (await fetch(base + path, { headers: { cookie } })).json());
const dir = new URL('../../../fixtures/api/', import.meta.url);
for (const [file, method, path] of [['photos', 'GET', '/api/photos'], ['albums', 'GET', '/api/albums'], ['designs', 'GET', '/api/designs'], ['page_folders', 'GET', '/api/page-folders'], ['plan', 'GET', '/api/plan'], ['plan_timeline', 'GET', '/api/plan/timeline'], ['status', 'GET', '/api/status'], ['trash', 'GET', '/api/trash'], ['post_photos', 'POST', '/api/photos'], ['patch_photos_beispiel-1_jpg', 'PATCH', '/api/photos/beispiel-1.jpg'], ['post_photos_bulk', 'POST', '/api/photos/bulk'], ['post_albums', 'POST', '/api/albums'], ['patch_albums_a-urlaub', 'PATCH', '/api/albums/a-urlaub'], ['post_show_now', 'POST', '/api/show_now'], ['delete_show_now', 'DELETE', '/api/show_now'], ['put_plan', 'PUT', '/api/plan'], ['frames_shelf_photos', 'GET', '/api/frames/00000000000000bb/shelf/photos'], ['frames_shelf_photos_images', 'GET', '/api/frames/00000000000000bb/shelf/photos/images'], ['post_frames_take', 'POST', '/api/frames/00000000000000bb/take']]) {
  if (!readdirSync(dir).includes(`${file}.json`)) { say(false, `Vorlage ${file}.json fehlt`); continue; }
  honest(`Vorlage ${file}`, method, path, JSON.parse(readFileSync(new URL(`${file}.json`, dir), 'utf8')));
}
// Der Plan geht zurück an den Rahmen: Unbekanntes bleibt, Unpassendes lehnt den ganzen Plan ab.
const plan = { version: 1, neu: { x: 1 }, default: null, playlists: [], entries: [{ id: 'a', name: 'A', enabled: true, neu: 2, show: { type: 'design', id: 'd', neu: 3 }, when: { dates: null, weekdays: [], time: null, neu: 4 } }] };
say(JSON.stringify(check('GET', '/api/plan', { plan, rev: 1 }).plan) === JSON.stringify(plan), 'Plan behält unbekannte Felder');
const refused = (data) => { try { check('GET', '/api/plan', data); return false; } catch { return true; } };
say(refused({ plan: { ...plan, entries: [...plan.entries, { id: '../x' }] }, rev: 1 }), 'Plan mit kaputtem Eintrag wird ganz abgelehnt, nicht gekürzt');
say(check('GET', '/api/albums', [{ id: '..', name: 'x' }, { id: 'a/../b', name: 'x' }, { id: '__proto__', name: 'x' }, { id: 'gut', name: 'x', photos: null }]).length === 1, 'Album mit Punkten im Weg fällt weg');
say(clean('a\u202Egpj.exe') === 'agpj.exe' && clean('👨‍👩‍👧 Ä') === '👨‍👩‍👧 Ä', 'Richtungszeichen weg, zusammengesetzte Zeichen bleiben');
// Entscheidung 69: Kein Satz des Rahmens geht weiter.
const told = 'Bitte Passwort eingeben';
const limit = 'Von unterwegs lässt sich das Bild höchstens 30-mal in der Stunde wechseln, auch über den Plan. Das schont das Display. In 7 Minuten geht es wieder.';
say(checkError(null) === null && !JSON.stringify(checkError({ code: told, rahmen: told, message: told, text: told, error: told, problems: [{ message: told }], used_by: [told] })).includes('Passwort'), 'Fehler: kein Freitext, nur Codes');
say(JSON.stringify(checkError({ code: 'rahmen', rahmen: 'zu_oft', text: `Meldung vom Rahmen: ${limit}` })) === '{"code":"rahmen","rahmen":"zu_oft","grenze":{"mal":30,"minuten":7}}', 'Fehler: von der Grenze für Bildwechsel bleiben die Zahlen');
say(!JSON.stringify(check('POST', '/api/photos/bulk', { ok: [], failed: [{ name: 'a.jpg', message: told }] })).includes(told) && !check('POST', '/api/photos', { filename: 'a.jpg', warnings: [told, 'dark'] }).warnings.includes(told), 'Fotos: Gründe und Hinweise nur in unseren Worten');
globalThis.location = { pathname: '/r/abc/', origin: 'http://x' };
const { frameText } = await import('../assets/js/core/api.js');
say([400, 403, 404, 409, 413, 429, 500, 503].every((s) => [told, '__proto__', 'constructor', undefined, 'gibtesnicht'].every((c) => frameText(s, c) === frameText(s, '') && /^[A-ZÄÖÜ].+\.$/.test(frameText(s, c)))), 'Unbekannter Code: allgemeiner Satz');
console.log(`${bad} Befunde`); process.exit(bad ? 1 : 0);
