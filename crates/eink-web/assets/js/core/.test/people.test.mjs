// node --test eink-web/assets/js/core/.test/people.test.mjs
import '../../../../dev/sprache/deutsch.mjs';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { aboutText, byDate, nextDate, personOf, same, swap, wrong } from '../people.js';

const erna = { name: 'Oma Erna', day: '05-03', year: 1947, kind: 'birthday' };
const emil = { name: 'Emil', day: '02-29', kind: 'birthday' };
const input = (more) => ({ name: 'Emil', day: '29', month: '2', year: '', kind: 'birthday', ...more });

test('nächster Tag: heute zählt mit, der 29. Februar ist sonst der 28.', () => {
  assert.equal(nextDate(erna, '2027-05-03'), '2027-05-03'); assert.equal(nextDate(erna, '2027-05-04'), '2028-05-03');
  assert.equal(nextDate(emil, '2027-01-01'), '2027-02-28'); assert.equal(nextDate(emil, '2028-01-01'), '2028-02-29'); assert.equal(nextDate(emil, '2027-03-01'), '2028-02-29');
  assert.deepEqual(byDate([erna, emil], '2027-04-01').map((p) => p.name), ['Oma Erna', 'Emil']);
  assert.equal(aboutText(erna), 'Geburtstag am 3. Mai 1947'); assert.equal(aboutText({ ...emil, kind: 'anniversary' }), 'Jahrestag am 29. Februar');
});
test('Angaben prüfen wie der Rahmen', () => {
  assert.equal(wrong(input()), null); assert.equal(wrong(input({ year: ' 2000 ' })), null);
  for (const [more, field] of [[{ name: ' ' }, 'name'], [{ day: '' }, 'day'], [{ month: '' }, 'month'], [{ day: '30' }, 'month'], [{ year: '1999' }, 'year'], [{ year: '1900' }, 'year'], [{ year: '47' }, 'year'], [{ year: '1799' }, 'year']]) assert.equal(wrong(input(more)).field, field);
  assert.deepEqual(personOf(input({ name: ' Emil ' })), emil); assert.equal(personOf(input({ year: '2000' })).year, 2000);
});
test('hinzufügen, ändern, entfernen und zurück', () => {
  const all = [erna, emil]; const late = { ...erna, day: '05-04' };
  for (const [a, b] of [[null, late], [erna, late], [erna, null]]) { const next = swap(all, a, b); const back = swap(next, b, a); assert.equal(back.length, 2); assert.ok(all.every((p) => back.some((x) => same(x, p)))); }
  assert.deepEqual(all, [erna, emil]); assert.throws(() => swap(all, late, null), /geändert/); assert.throws(() => swap(all, null, { ...erna }), /schon in der Liste/);
});
