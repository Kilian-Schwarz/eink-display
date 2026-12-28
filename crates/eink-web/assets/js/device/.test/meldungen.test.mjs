import '../../../../dev/sprache/deutsch.mjs';
import test from 'node:test';
import assert from 'node:assert/strict';
globalThis.document ??= { addEventListener() {}, querySelectorAll: () => [] };
const { awayState, reports } = await import('../meldungen.js');

const now = Date.parse('2026-12-27T12:00:00Z');
const z = { an: true, zustand: 'connected', text: '', personen: [{ name: 'Anna' }], link: null };
const u = { enabled: true, current: '2.0.0', available: null, state: 'idle', next_try: null };
const f = { peers: [], lost: [], pairing: null };
const peer = (state, last_ok) => ({ ...f, peers: [{ card: { id: 'p1', name: 'Flur' }, state, last_ok }] });
const ids = (x) => reports({ zentrale: z, update: u, frames: f, ...x }, now).map((r) => r.id);

test('ist alles in Ordnung oder unbekannt, gibt es nichts zu melden', () => {
  assert.deepEqual(ids({}), []);
  assert.deepEqual(ids({ zentrale: null, update: null, frames: null }), []);
  assert.deepEqual(ids({ zentrale: false, update: false, frames: { error: {} } }), []);
});

test('Zustandszeile: aus, getrennt und nie eingerichtet sind verschieden', () => {
  assert.equal(awayState(null), null);
  assert.equal(awayState({ ...z, an: false, personen: [], zustand: 'off' }), 'neu');
  assert.equal(awayState({ ...z, personen: [], zustand: 'vorraum', link: {} }), 'verbindet');
  assert.equal(awayState({ ...z, an: false, zustand: 'off' }), 'aus');
  assert.equal(awayState(z), 'verbunden');
  for (const zustand of ['waiting', 'refused', 'falsch', 'unbekannt']) assert.equal(awayState({ ...z, zustand }), 'getrennt');
});

test('getrennt wird gemeldet, ausgeschaltet nicht', () => {
  assert.deepEqual(ids({ zentrale: { ...z, zustand: 'waiting' } }), ['unterwegs']);
  assert.deepEqual(ids({ zentrale: { ...z, an: false, zustand: 'off' } }), []);
});

test('ein anderer Rahmen zählt erst nach einer Stunde als nicht erreichbar', () => {
  assert.deepEqual(ids({ frames: peer('unreachable', '2026-12-27T11:30:00Z') }), []);
  assert.deepEqual(ids({ frames: peer('unreachable', '2026-12-27T10:30:00Z') }), ['p1']);
  assert.deepEqual(ids({ frames: peer('unreachable', null) }), ['p1']);
  assert.deepEqual(ids({ frames: peer('same', '2026-12-27T10:30:00Z') }), []);
});

test('ein Update ist je Version wegklickbar, ein Fehler nicht', () => {
  const [ready] = reports({ update: { ...u, available: '2.1.0' } }, now);
  assert.equal(ready.once, '2.1.0');
  assert.equal(reports({ update: { ...u, available: '2.1.0', state: 'failed' } }, now)[0].once, undefined);
  assert.deepEqual(ids({ update: { ...u, enabled: false, available: '2.1.0' } }), []);
});

test('jemand Neues wird gemeldet, bis es zu Hause gesehen wurde, und lässt sich nicht nur hier wegklicken', async () => {
  const { summaryOf } = await import('../zentrale.js');
  const hugo = { person: '09', name: 'Hugo', neu: true };
  const s = { ...z, personen: [{ person: '01', name: 'Anna', neu: false }, hugo] };
  const [r] = reports({ zentrale: s }, now);
  assert.ok(r.id === 'neu-09' && r.title.includes('Hugo') && r.href === '#geraet/zentrale' && !r.once);
  assert.equal(summaryOf(s), 'Jemand Neues hat Zugang');
  assert.match(r.text, /Einladung/);
  assert.match(reports({ zentrale: { ...s, personen: [{ ...hugo, per_link: true }] } }, now)[0].text, /Link von diesem Rahmen/);
  assert.deepEqual(ids({ zentrale: { ...s, personen: [{ ...hugo, neu: false }] } }), []);
});
