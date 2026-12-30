// node --test assets/js/plan/.test/bald.test.mjs
import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { comingUp, filled, givenName, wordsFor } from '../bald.js';

const T = ['advent', 'weihnachten', 'silvester', 'halloween', 'ostern', 'geburtstag'].map((plan) => ({ id: plan, plan }));
const data = (entries = [], people = [], designs = []) => ({ plan: { entries }, catalog: { designs }, people });
const entry = (name, from, to, yearly = true) => ({ id: name, name, enabled: true, show: { type: 'design', id: 'x' }, when: { dates: { from, to, yearly }, weekdays: [], time: null } });
const keys = (d, today) => comingUp(d, today, T).map((x) => [x.kind, x.days]);

test('Silvester steht am Tag davor da, Weihnachten nicht mehr', () => {
  assert.deepEqual(keys(data(), '2026-12-30'), [['silvester', 1]]);
  assert.deepEqual(keys(data(), '2027-01-01'), [['silvester', 0]]);
  assert.deepEqual(keys(data(), '2027-01-02'), []);
});
test('Das Nächste zuerst; was im Plan steht oder zu weit weg ist, fehlt', () => {
  assert.deepEqual(keys(data(), '2026-11-20'), [['advent', 11], ['weihnachten', 34], ['silvester', 41]]);
  assert.deepEqual(keys(data([entry('Christmas', '12-24', '12-26'), entry('Kerze', '12-01', '12-24')]), '2026-11-20'), [['silvester', 41]]);
  assert.deepEqual(keys(data([entry('Ostern', '2026-04-03', '2026-04-06', false)]), '2027-03-20'), [['ostern', 6]]);
});
test('Geburtstag mit Namen, Jahrestag ohne erfundene Seite', () => {
  const people = [{ name: 'Oma Geburtstag', day: '01-05', kind: 'birthday' }, { name: 'Jahrestag', day: '01-09', kind: 'anniversary' }];
  const [, birthday, anniversary] = comingUp(data([], people), '2026-12-31', T);
  assert.deepEqual([birthday.days, birthday.template.id, wordsFor(birthday).name], [5, 'geburtstag', 'Oma!']);
  assert.deepEqual([anniversary.name, anniversary.template, anniversary.when.dates.from], ['Jahrestag', undefined, '01-09']);
  assert.equal(givenName('Tante Ida Geburtstag'), 'Tante Ida'); assert.equal(givenName('Geburtstag'), 'Geburtstag');
});
test('Eine eigene Seite geht vor', () => assert.equal(comingUp(data([], [], [{ id: 'd', name: 'Unser Silvester' }]), '2026-12-30', T)[0].design.id, 'd'));
test('Fremde Beispielsätze verschwinden, der Gruß bleibt', () => {
  const text = (slot, words) => ({ id: slot, type: 'text', properties: { slot, ask: '?', text: words } });
  assert.deepEqual(filled([text('gruss', 'Hallo'), text('satz', 'Balkon')], { satz: '' }).map((x) => x.properties.text), ['Hallo', '']);
});
