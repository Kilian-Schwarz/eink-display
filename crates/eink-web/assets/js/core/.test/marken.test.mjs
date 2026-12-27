import test from 'node:test';
import assert from 'node:assert/strict';
import { hasMark, isMark, renewMarks, withoutMarks } from '../marken.js';

const m = (n) => `eink-marke-${String(n).repeat(72)}`;
const calendar = (id, link) => ({ id, type: 'widget_calendar', properties: { icalUrl: link, layout: 'agenda', calendars: [{ name: m(3) }, { icalUrl: m(4), name: 'Arbeit', mark: 'A' }] } });

test('erkennt nur vollständige Marken', () => {
  assert.ok(isMark(m('a')) && hasMark({ a: [{ b: m(1) }] }));
  for (const v of ['eink-marke-', `${m(1)}0`, 'https://x', null, 5]) assert.ok(!isMark(v));
});
test('Kopie enthält keine Marke, der Rest bleibt', () => {
  const place = { id: 'w', type: 'widget_weather', properties: { latitude: m(1), longitude: m(2), locationName: 'Hannover', usePlace: true, layout: 'x' } };
  const plain = { id: 't', type: 'text', properties: { text: 'Hallo' } };
  const { elements, emptied } = withoutMarks([calendar('k', m(5)), place, plain]);
  assert.equal(emptied, 2);
  assert.ok(!hasMark(elements));
  assert.deepEqual(elements[0].properties, { icalUrl: '', layout: 'agenda', calendars: [{ name: '' }, { icalUrl: '', name: 'Arbeit', mark: 'A' }] });
  assert.deepEqual(elements[1].properties, { layout: 'x' });
  assert.equal(elements[2], plain);
});
test('nach fremder Änderung gelten die neuen Marken, eigene Änderungen bleiben', () => {
  const mine = [{ ...calendar('k', m(5)), x: 77 }, calendar('weg', m(6))];
  const { elements, lost } = renewMarks(mine, [calendar('k', m(9))]);
  assert.equal(elements[0].properties.icalUrl, m(9));
  assert.equal(elements[0].x, 77);
  assert.equal(elements[1].properties.icalUrl, '');
  assert.equal(lost, 3);
});
