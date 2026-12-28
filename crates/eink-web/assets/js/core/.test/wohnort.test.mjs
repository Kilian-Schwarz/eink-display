import test from 'node:test';
import assert from 'node:assert/strict';
globalThis.document ??= { documentElement: { lang: 'de', dataset: {} }, addEventListener() {}, createElement: () => ({}) };
const { placePatch } = await import('../wohnort.js');

test('Zeitzone und Bundesland folgen dem Treffer', () => {
  const p = { name: 'x', lat: 1, lon: 2 };
  assert.deepEqual(placePatch(p, { country_code: 'de', state_code: 'DE-NI' }, 'Asia/Tokyo'), { place: p, timezone: 'Europe/Berlin', holiday_state: 'NI' });
  assert.deepEqual(placePatch(p, { country_code: 'at', state_code: 'AT-9' }, 'Europe/Berlin'), { place: p, timezone: 'Europe/Vienna', holiday_state: '' });
  assert.equal(placePatch(p, { country_code: 'us' }, 'America/Denver').timezone, 'America/Denver');
  assert.deepEqual(placePatch(p, {}, 'Europe/Berlin'), { place: p, holiday_state: '' }); // älterer Rahmen nennt kein Land
});
