import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { alwaysAsked, asTemplate, parts } from '../vorlage.js';
import { questions } from '../baukasten/felder.js';
import { insert } from '../ablage.js';

const el = (id, type, properties, y = 0) => ({ id, type, x: 0, y, width: 200, height: 40, properties });
const page = [el('a', 'text', { text: 'Hallo Welt' }), el('b', 'text', { text: '★' }, 50), el('c', 'image', { image: 'x.jpg' }, 100), el('d', 'widget_calendar', { icalUrl: 'https://beispiel.invalid/k' }, 200)];
test('Vorschlag: Texte und Fotos an, Schmuck aus; nur Gewähltes wird gefragt', () => {
  const list = parts(page);
  assert.deepEqual(list.map((p) => [p.ids[0], p.on]), [['a', true], ['b', false], ['c', true]]);
  assert.equal(list[0].ask, 'Was soll statt „Hallo Welt“ stehen?');
  assert.deepEqual(alwaysAsked(page), ['Kalender']);
  assert.deepEqual(questions(asTemplate(page, list)).map((q) => q.kind), ['text', 'photo', 'calendar']);
  list[2].on = false; const made = asTemplate(page, list);
  assert.deepEqual(questions(made).map((q) => q.kind), ['text', 'calendar']);
  assert.equal(parts(made).find((p) => p.kind === 'photo').on, false);
});
test('Was die Ursprungsvorlage nicht fragte, bleibt aus', () => {
  const list = parts([el('a', 'text', { text: 'Name', ask: 'Wer?', slot: 's' }), el('b', 'text', { text: 'Fester Satz' }, 60)]);
  assert.deepEqual(list.map((p) => [p.on, p.ask]), [[true, 'Wer?'], [false, 'Was soll statt „Fester Satz“ stehen?']]);
});
test('Einfügen: andere Seite an gleicher Stelle ohne doppelte Felder, gleiche Seite versetzt', () => {
  let n = 0; const id = () => `n${n++}`; const base = [el('a', 'text', { text: '1', slot: 's' })]; const copy = [el('a', 'text', { text: '2', slot: 's' })];
  const other = insert(base, copy, id, { otherPage: true }); const made = other.elements.find((x) => x.id === other.ids[0]);
  assert.equal(other.elements.length, 2); assert.equal(made.x, 0); assert.equal(made.properties.slot, undefined);
  const same = insert(base, copy, id); assert.equal(same.elements[1].x, 20); assert.equal(same.elements[1].properties.slot, 's');
});
