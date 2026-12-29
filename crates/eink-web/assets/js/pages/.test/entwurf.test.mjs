// node --test assets/js/pages/.test/entwurf.test.mjs
import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { alike, settle } from '../entwurf.js';

const mark = (n) => `eink-marke-${String(n).padStart(72, '0')}`;
const page = (text, more = {}) => ({ name: 'Postkarte', canvas: { width: 800, height: 480 }, elements: [{ id: 't', type: 'text', x: 1, y: 2, width: 3, height: 4, properties: { text } }, { id: 'f', type: 'image', x: 0, y: 0, width: 9, height: 9, properties: { image: 'a.jpg' } }], ...more });
const withCalendar = (text, link, more) => { const p = page(text, more); p.elements.push({ id: 'k', type: 'widget_calendar', x: 0, y: 0, width: 5, height: 5, properties: { icalUrl: link } }); return p; };

test('Gleicher Inhalt, auch sortiert und mit verborgenen Werten; ein ersetzter Kalender ist eine Änderung', () => {
  const sorted = page('a'); sorted.elements[0] = Object.fromEntries(Object.entries(sorted.elements[0]).reverse());
  assert.ok(alike(page('a'), sorted)); assert.ok(!alike(page('a'), page('b')));
  assert.ok(alike(withCalendar('a', mark(1)), withCalendar('a', mark(2))));
  assert.ok(!alike(withCalendar('a', 'https://x.example/a.ics'), withCalendar('a', mark(1)))); assert.ok(alike(withCalendar('a', 'https://x.example/a.ics'), withCalendar('a', mark(1)), { hidden: true }));
});
test('Während des Speicherns getippt: Es wird noch einmal gespeichert, bevor es weitergeht', async () => {
  let now = 'eins'; let saved = ''; const sent = [];
  const draft = { error: null, saving: false, get dirty() { return saved !== now; }, async save() { const x = now; sent.push(x); if (sent.length === 1) now = 'eins zwei'; saved = x; return true; } };
  assert.equal(await settle(draft), true); assert.deepEqual(sent, ['eins', 'eins zwei']);
  now = 'drei'; await assert.rejects(settle({ get dirty() { return true; }, error: new Error('weg'), save: async () => false }), /weg/); assert.equal(await settle({ dirty: true, error: null, save: async () => false }), false);
});
