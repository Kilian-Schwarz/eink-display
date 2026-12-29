// Fotos des anderen Rahmens: je Fall ein Partner, gleiche Kennungen und gleiches Verhalten wie FakePeers::with_cases() in eink-core.
// GET /dev/rahmen?stand=regal   &darf=ja|nein (Schalter hier; ohne: noch nie gefragt)   &nur=<Name>   &auftrag=langsam (jede Abfrage 1 statt 3 Fotos)
//   &auftrag=teils (zwei scheitern)   &neustart=1 vergisst den Auftrag
import { readFile } from 'node:fs/promises';

const NAMES = { bb: 'Wohnzimmer', d0: 'Leer', d1: 'Offline', d2: 'Ältere Fassung', d3: 'Schalter aus', d4: 'Kein Platz', d5: 'Abriss' };
const COUNT = { Wohnzimmer: 230, Leer: 0, Abriss: 30, 'Kein Platz': 30 };
const FAIL = { unreachable: [502, 'Der andere Rahmen ist gerade nicht erreichbar.'], needs_update: [409, 'Der andere Rahmen braucht erst ein Update.'], closed: [403, 'Der andere Rahmen zeigt seine Fotos nicht.'],
  no_space: [507, 'Hier ist kein Platz mehr für weitere Fotos.'], not_found: [404, 'Nicht gefunden.'], busy: [409, 'Es läuft schon ein Auftrag.'] };
const fail = (code) => [FAIL[code][0], { code, message: FAIL[code][1] }];
const SHUT = { Offline: 'unreachable', 'Ältere Fassung': 'needs_update', 'Schalter aus': 'closed' };
const idOf = (tail) => tail.padStart(16, '0');
const NONE = { nr: 0, state: 'none', id: '', name: '', total: 0, done: 0, added: [], here: 0, failed: 0, shown: false };
let here; let job; let ids; let how; let snapped;

export let look = null;
export function set(q) {
  look = { ja: true, nein: false }[q.get('darf')] ?? null;
  here = new Set(); job = { ...NONE }; ids = []; how = q.get('auftrag'); snapped = false;
}
set(new URLSearchParams());
export const forget = () => { job = { ...NONE }; };

export const peers = (card, peer, only) => Object.entries(NAMES).filter(([, name]) => !only || name === only).map(([tail, name]) => peer(card(idOf(tail), name, true, '192.168.1.21:80'), name === 'Offline' ? 'unreachable' : 'same',
  { mode: 'lead', apart: true, way: 'wifi', shelf: { Offline: undefined, 'Ältere Fassung': 'needs_update', 'Schalter aus': 'closed' }[name] ?? (name === 'Offline' ? undefined : 'open') }));

const photo = (i) => ({ id: `foto-${String(i + 1).padStart(8, '0')}.jpg`, title: { 0: 'Am See', 4: 'Der alte Leuchtturm hinter den Dünen, kurz vor dem Regen' }[i] || '', width: 1600, height: 1200, size: 400000 + (i + 1) * 1000, added: new Date(Date.now() - i * 216e5).toISOString() });
const PAGE_NAMES = ['Familienkalender', 'Guten Morgen', 'Hochkant am Kühlschrank', 'Wetter und WLAN für Gäste', 'Einkaufsliste'];
const page = (i) => ({ id: i === 4 ? 'eigene-00000e' : `design_${String(i + 1).padStart(8, '0')}`, title: PAGE_NAMES[i], width: i === 2 ? 480 : 800, height: i === 2 ? 800 : 480, size: 400000, added: new Date(Date.now() - i * 216e5).toISOString(), here: i === 1 || here.has(i === 4 ? 'eigene-00000e' : `design_${String(i + 1).padStart(8, '0')}`), ...(i === 4 ? { template: true } : {}), ...({ 0: { gaps: ['calendar'] }, 3: { gaps: ['wifi', 'place'] } }[i] || {}) });
const known = (p, i) => i % 9 === 1 || here.has(p.id);

let whole;
const entries = () => [
  { id: '00000000000000e1', name: 'Frühstück', enabled: true, order: 'listed', when: { dates: null, weekdays: ['mo', 'tu', 'we', 'th', 'fr'], time: { from: '06:30', to: '09:00' } }, parts: [{ kind: 'page', id: 'design_00000001', title: 'Familienkalender', size: 4e5, gaps: ['calendar'] }] },
  { id: '00000000000000e2', name: 'Abends', enabled: true, every_minutes: 60, order: 'shuffle', when: { dates: null, weekdays: [], time: { from: '18:00', to: '22:00' } }, parts: [{ kind: 'album', id: 'a-1', title: 'Urlaub', count: 34, size: 14e6 }, { kind: 'page', id: 'design_00000002', title: 'Guten Morgen', size: 4e5 }, { kind: 'photo', id: '', lacks: 'hidden', size: 0 }] },
  { id: '00000000000000e3', name: 'Omas Geburtstag', enabled: false, order: 'listed', when: { dates: { from: '05-12', to: '05-12', yearly: true }, weekdays: [], time: null }, parts: [{ kind: 'photo', id: '', lacks: 'hidden', size: 0 }] },
  { id: '00000000000000e4', name: 'Advent', enabled: true, order: 'listed', when: { dates: { from: '12-01', to: '12-24', yearly: true }, weekdays: [], time: null }, parts: [{ kind: 'all', id: '', size: 0 }] },
  { id: '', name: '', enabled: true, order: 'listed', when: { dates: null, weekdays: [], time: null }, parts: [{ kind: 'all', id: '', size: 0 }] },
];
function step() {
  if (job.state !== 'running') return;
  for (let k = 0; k < (how === 'langsam' ? 1 : 3) && job.done < job.total; k++) {
    if (job.name === 'Abriss' && job.done >= (job.what === 'photos' ? 12 : 2) && !snapped) { snapped = true; job.state = 'broken'; job.error = { code: 'unreachable', message: FAIL.unreachable[1] }; return; }
    const id = ids[job.done++]; if (!id) continue;
    if (how === 'teils' && job.done <= 2) job.failed++; else if (here.has(id)) job.here++; else { here.add(id); if ('fresh' in job) job.fresh++; else job.added.push(id); }
  }
  if (job.done >= job.total) { job.state = 'done'; if ('fresh' in job) job.added = [job.what === 'plan' ? 'e-neu' : 'a-neu']; }
}

export async function answer(key, path, data, q) {
  if (key === 'PATCH /api/frames/shared') { look = data.on; return { may_look: look }; }
  if (key === 'GET /api/frames/take') { step(); return job; }
  if (key === 'DELETE /api/frames/take') { if (job.state === 'running') job.state = 'stopped'; return job; }
  if (key === 'POST /api/frames/take/resume') { if (!['stopped', 'broken'].includes(job.state)) return fail('not_found'); job.nr++; job.state = 'running'; delete job.error; return [202, job]; }
  if (key === 'POST /api/frames/take/undo') { job.added.forEach((id) => here.delete(id)); job = { ...job, state: 'undone', added: [] }; return job; }
  const m = /^\/api\/frames\/([0-9a-f]+)\/(take|shelf\/(?:photos|pages|albums|plan)(?:\/images)?)$/.exec(path);
  if (!m) return undefined;
  const name = Object.entries(NAMES).find(([tail]) => idOf(tail) === m[1])?.[1];
  if (!name) return fail('not_found');
  if (SHUT[name]) return fail(SHUT[name]);
  if (m[2] === 'take') {
    if (job.state === 'running') return fail('busy');
    if (name === 'Kein Platz' && data.ids.length > 1) return fail('no_space');
    if (['albums', 'plan'].includes(data.what)) {
      whole = data.ids[0]; const e = entries().find((x) => x.id === whole);
      ids = [6, 7, 8, 9, 10, 11].map((i) => photo(i).id); const failed = e ? e.parts.filter((p) => p.lacks).length : 0;
      job = { ...NONE, what: data.what, gaps: e ? e.parts.flatMap((p) => p.gaps || []) : [], open: e?.parts.some((p) => p.gaps) ? 'design_kueche' : '', fresh: 0, nr: job.nr + 1, state: 'running', id: m[1], name, total: ids.length + failed, done: 0, failed, added: [] };
      return [202, job];
    }
    ids = data.ids; job = { ...NONE, what: data.what, gaps: data.what === 'pages' ? [...new Set([0, 3].map(page).filter((p) => ids.includes(p.id)).flatMap((p) => p.gaps))] : [], nr: job.nr + 1, state: 'running', id: m[1], name, total: ids.length, added: [] };
    return [202, job];
  }
  if (m[2] === 'shelf/plan') return { id: m[1], name, total: name === 'Leer' ? 0 : 5, page: 0, pages: 1, room: name === 'Kein Platz' ? 1000 : 9e9, list: [], ...(name === 'Leer' ? {} : { entries: entries() }) };
  if (m[2] === 'shelf/albums') {
    if (name === 'Abriss') return fail('needs_update');
    const list = name === 'Leer' ? [] : [['a-1', 'Urlaub', 34], ['a-2', 'Enkel und Garten', 210], ['a-3', 'Weihnachten', 3]].map(([id, title, count]) => ({ id, title, count, width: 0, height: 0, size: count * 4e5, added: new Date().toISOString(), here: false }));
    return { id: m[1], name, total: list.length, page: 0, pages: list.length ? 1 : 0, room: 9e9, list };
  }
  if (m[2] === 'shelf/pages') {
    const list = name === 'Leer' ? [] : [0, 1, 2, 3, 4].map(page);
    return { id: m[1], name, total: list.length, page: 0, pages: list.length ? 1 : 0, room: 9e9, list };
  }
  if (m[2] === 'shelf/photos') {
    const page = Number(q.get('page') || 0); const total = { 'a-1': 34, 'a-2': 210, 'a-3': 3 }[q.get('album')] ?? COUNT[name];
    const list = Array.from({ length: total }, (_, i) => photo(i)).map((p, i) => ({ ...p, here: known(p, i) }));
    return { id: m[1], name, total, page, pages: Math.max(1, Math.ceil(total / 200)), room: name === 'Kein Platz' ? 1700000 : 9e9, list: list.slice(page * 200, page * 200 + 200) };
  }
  // Jedes 13. Vorschaubild fehlt, wie bei einem Foto, das drüben noch nicht gerechnet ist.
  const images = [];
  for (const id of JSON.parse(q.get('ids'))) {
    const n = Number(/\d+/.exec(id)[0]);
    if (n % 13 && id !== 'design_00000004') images.push({ id, src: `data:image/jpeg;base64,${(await readFile(new URL(`./bilder/foto-${(n % 8) + 1}.jpg`, import.meta.url))).toString('base64')}` });
  }
  return { images };
}
