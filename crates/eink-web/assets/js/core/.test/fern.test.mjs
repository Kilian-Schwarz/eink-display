// Dieselben Bausteine, geladen wie unter /r/<Rahmen>/.
import '../../../../dev/sprache/deutsch.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';

const store = new Map();
globalThis.location = { pathname: '/r/abc12345/', hash: '' };
globalThis.sessionStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) };
globalThis.addEventListener ??= () => {};
const { can, far } = await import('../basis.js');
const { check } = await import('../shape.js');
const { createDraft } = await import('../draft.js');
const { api } = await import('../api.js');

test('alter Rahmen: neue Wege fehlen, alte bleiben; Gast sieht nur an', () => {
  Object.assign(far, { role: 'besitzer', wege: 1 });
  assert.ok(can('PUT /api/plan') && !can('PUT /api/designs/{id}') && !can('GET /settings') && !can('POST /api/device/restart'));
  far.wege = 2;
  assert.ok(can('PUT /api/designs/{id}') && can('POST /api/device/restart') && can('GET /api/status') && can('DELETE /api/clock/seconds'));
  assert.ok(!can('GET /api/frames') && !can('POST /api/frames/{id}/mirror'));
  far.wege = 3;
  assert.ok(can('GET /api/frames') && can('POST /api/frames/{id}/mirror') && !can('DELETE /api/frames/{id}') && can('POST /api/device/restart'));
  far.role = 'mitglied'; assert.ok(can('PUT /api/designs/{id}') && !can('POST /api/device/restart'));
  far.role = 'gast'; assert.ok(!can('PUT /api/designs/{id}') && !can('GET /settings') && can('GET /api/designs'));
});
test('eine Seite kommt unverändert durch die Prüfung, eine kaputte gar nicht', () => {
  const page = { id: 'p1', name: 'Küche', version: 2, canvas: { width: 800, height: 480 }, elements: [{ id: 'k', type: 'widget_calendar', x: 1, y: 2, width: 3, height: 4, zIndex: 1, properties: { icalUrl: `eink-marke-${'a'.repeat(72)}`, neu: [1, { x: null }] } }] };
  assert.deepEqual(check('GET', '/api/designs/p1', page), { ...page, nur_zuhause: false });
  assert.throws(() => check('GET', '/api/designs/p1', { ...page, elements: [{ id: '../x', type: 'text' }] }));
  assert.throws(() => check('PUT', '/api/designs/p1', { id: 'p1', name: 'x', canvas: {}, elements: 'nein' }));
});
test('Zustand und Lebensdauer des Displays kommen an, Unbekanntes nicht', () => {
  assert.deepEqual(check('GET', '/api/panel', { state: 'ready', display_type: 'waveshare_7in5_v2', fingerprint: 'abc', version: 1 }), { state: 'ready', display_type: 'waveshare_7in5_v2' });
  assert.deepEqual(check('GET', '/api/panel', { state: 'choose', reason: 'x' }), { state: 'choose' });
  assert.throws(() => check('GET', '/api/panel', { state: 'boese' }));
  // Ohne Koordinaten fehlen sie ganz. Als null hielte der Editor den Ort für bekannt und böte an, ihn überall einzusetzen.
  assert.deepEqual(check('GET', '/api/prefs', { place: { name: 'Musterstadt' } }).place, { name: 'Musterstadt' });
  const z = { voll: 5, grau: 1, schnell: 0, teil: 9 };
  const l = check('GET', '/api/leben', { zaehler: z, frueher: z, summe: z, seit: null, stunden: 3, starts: 1, display: null, prognose: null, sichern: { an: false, gemeldet: 7 } });
  assert.deepEqual([l.summe, l.seit, l.sichern], [z, null, { an: false }]);
});
test('die Frage nach Vorschaubildern bleibt kurz genug für den Server, auch bei vielen Seiten und langen Namen', async () => {
  globalThis.document ??= { addEventListener() {}, hidden: true };
  const { wanted } = await import('../thumbs.js');
  const names = Array.from({ length: 60 }, (_, i) => `photo:Große Überraschung am Müritzsee ${i}.jpg`);
  const query = wanted(names);
  assert.ok(query.length <= 3000 && JSON.parse(decodeURIComponent(query)).length > 15);
  assert.equal(JSON.parse(decodeURIComponent(wanted(names.slice(0, 5)))).length, 5);
  assert.equal(JSON.parse(decodeURIComponent(wanted([`photo:${'ü'.repeat(900)}`]))).length, 1);
});
test('die Ortssuche liefert Koordinaten als Text, sie kommen als Zahl an', () => {
  const [ort, ...rest] = check('GET', '/location_search?q=Kassel', [{ name: 'Kassel', lat: '51.3157833', lon: '9.4978479', label: 'Kassel, Hessen' }, { name: 'x', lat: '91', lon: '1' }, { name: 'y', lat: '1e1', lon: '' }]);
  assert.deepEqual([ort, rest], [{ name: 'Kassel', lat: 51.3157833, lon: 9.4978479, label: 'Kassel, Hessen' }, []]);
});
test('Verbindung weg beim Speichern: Entwurf bleibt, auch nach dem Neuladen, und geht beim zweiten Versuch', async () => {
  let up = false;
  globalThis.fetch = async () => (up ? new Response('{}') : new Response('{"code":"offline"}', { status: 503 }));
  const options = { key: 'seite:p1', value: { name: 'alt' }, save: async (v) => { await api.patch('/api/designs/p1', v); } };
  const draft = createDraft(options);
  draft.set({ name: 'neu' });
  assert.equal(await draft.save(), false);
  assert.match(draft.error.message, /^Nicht gespeichert.*Änderungen bleiben/);
  draft.flush();
  const again = createDraft(options);
  assert.ok(again.restored && again.value.name === 'neu');
  up = true;
  assert.equal(await again.save(), true);
  assert.equal(again.dirty, false);
  draft.dispose(); again.dispose();
});
test('Sekunden: unterwegs nur 10 Minuten und eine Stunde', async () => {
  const { lengths } = await import('../seconds.js');
  assert.deepEqual(lengths(true).map(([k]) => k), ['10m', '1h']);
  assert.deepEqual(lengths(false).map(([k]) => k), ['10m', '1h', 'evening', 'forever']);
});
test('zu volle Seite, Doppeltes und eine Adresse nur für zu Hause: eigener Satz, die Arbeit bleibt', async () => {
  for (const [status, code, wort] of [[413, 'seite_zu_voll', /zu viel für unterwegs.*bleiben hier stehen.*zu Hause/], [422, 'element_doppelt', /doppelt.*bleiben hier stehen/], [422, 'nur_oeffentlich', /Trag sie zu Hause ein/]]) {
    globalThis.fetch = async () => new Response(JSON.stringify({ code: 'rahmen', rahmen: code }), { status });
    const draft = createDraft({ key: `seite:${code}`, value: { name: 'alt' }, save: async (v) => { await api.put('/api/designs/p1', v); } });
    draft.set({ name: 'neu' });
    assert.equal(await draft.save(), false);
    assert.match(draft.error.message, wort);
    assert.ok(draft.dirty && draft.value.name === 'neu');
    assert.doesNotMatch(draft.error.message, /Kennung|Element|IPv6/);
    draft.dispose();
  }
});
test('mitten im Bearbeiten abgemeldet: Die Seite bleibt stehen und sagt es', async () => {
  const { connection, sending } = await import('../api.js');
  const old = globalThis.fetch;
  let left = null; location.assign = (to) => { left = to; };
  globalThis.fetch = async () => { assert.ok(sending()); return new Response('{"code":"anmelden"}', { status: 401 }); };
  try {
    await assert.rejects(api.put('/api/designs/p1', { name: 'x' }), (e) => e.kind === 'session' && e.code === 'anmelden');
    assert.equal(left, null);
    assert.ok(connection.lost && connection.code === 'anmelden' && !sending());
  } finally { globalThis.fetch = old; }
});
