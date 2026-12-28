import '../../../../dev/sprache/deutsch.mjs';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { andList, byDay, endText, hasPickups, lastDay, pickupProps, quietText, shortDay } from '../../core/pickups.js';
import { answer, askOf, questions, withSamples } from '../baukasten/felder.js';
import { calendarsIn } from '../model.js';

const file = { pickups: [{ day: '2027-01-05', title: 'Bio' }, { day: '2027-01-04', title: 'Papier' }, { day: '2027-01-04', title: 'Restmüll' }] };
const link = { icalUrl: 'https://entsorger.example/a.ics' };

test('Datei oder Adresse, nie beides', () => {
  assert.deepEqual(pickupProps(file), { pickups: file.pickups, icalUrl: '' });
  assert.deepEqual(pickupProps(link), { pickups: undefined, icalUrl: link.icalUrl });
  assert.ok(hasPickups(file) && hasPickups(link) && !hasPickups({}) && !hasPickups({ pickups: [], icalUrl: '' }) && !hasPickups(undefined));
});
test('Termine je Tag', () => {
  assert.deepEqual(byDay(file.pickups, '2027-01-04'), [{ day: '2027-01-04', titles: ['Papier', 'Restmüll'] }, { day: '2027-01-05', titles: ['Bio'] }]);
  assert.deepEqual(byDay(file.pickups, '2027-01-06'), []);
  assert.equal(shortDay('2027-01-04'), 'Mo, 04.01.');
  assert.deepEqual([[], ['A'], ['A', 'B'], ['A', 'B', 'C']].map(andList), ['', 'A', 'A und B', 'A, B und C']);
});
test('Vier Wochen vor dem Ende fehlt der neue Kalender', () => {
  assert.equal(lastDay(file), '2027-01-05');
  assert.equal(endText(file, null, '2026-12-07'), null); // 29 Tage
  assert.match(endText(file, null, '2026-12-08'), /geht nur bis 05\.01\.2027\. Der neue fehlt noch\. Lade ihn/);
  assert.match(endText(file, null, '2027-01-05'), /geht nur bis/);
  assert.match(endText(file, null, '2027-01-06'), /ging nur bis 05\.01\.2027/);
  // Eine Adresse: Das Ende meldet der Rahmen.
  assert.match(endText(link, { state: 'ok', ends: '2026-12-31' }, '2026-12-08'), /neue Adresse/);
  assert.equal(endText(link, { state: 'hidden', ends: '2027-12-31' }, '2026-12-08'), null);
  assert.match(endText(link, { state: 'hidden' }, '2026-12-08'), /kein Termin mehr/);
  for (const state of ['loading', 'failed', undefined]) assert.equal(endText(link, { state }, '2026-12-08'), null);
  assert.equal(endText(link, undefined, '2026-12-08'), null);
  assert.equal(endText({}, { state: 'hidden' }, '2026-12-08'), null);
});
test('Sagt, warum nichts zu sehen ist', () => {
  assert.match(quietText({}, {}, '2027-01-01'), /fehlt noch der Kalender/);
  assert.match(quietText({ ...file, fromHour: 17 }, {}, '2027-01-01'), /ab 17 Uhr.*Papier und Restmüll am Mo, 04\.01\./);
  assert.match(quietText({ ...link, layout: 'list' }, {}, '2027-01-01'), /kein Termin/);
});
test('Vorlage: eine Frage für alle Felder, Beispiel ohne Kalender', () => {
  const el = (id, properties) => ({ id, type: 'widget_pickups', x: 0, y: 0, width: 9, height: 9, properties: { slot: 'muell', ...properties } });
  const page = [el('a', { layout: 'notice' }), el('b', { layout: 'list' })];
  assert.equal(askOf(page[0]), 'pickups');
  const [q, ...rest] = questions(page); assert.equal(rest.length, 0);
  assert.ok(answer(page, q, file).every((e) => e.properties.pickups.length === 3));
  assert.deepEqual(withSamples(page).map((e) => e.properties.emptyText.split('\n').length), [1, 3]);
  assert.equal(withSamples(answer(page, q, link))[0].properties.emptyText, undefined);
});
test('Der Müllkalender wird nicht als eigener Kalender vorgeschlagen', () => {
  assert.deepEqual(calendarsIn([{ name: 'A', elements: [{ type: 'widget_pickups', properties: link }] }]), []);
});
