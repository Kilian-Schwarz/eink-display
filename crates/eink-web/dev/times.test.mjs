// node --test crates/eink-web/dev/times.test.mjs
import './sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { describeCron, fromCron, inQuiet, toCron } from '../assets/js/device/times.js';

test('hin und zurück', () => {
  for (const [times, days, spec] of [
    [['00:01'], [], '1 0 * * *'],
    [['07:00', '18:00'], [], '0 7,18 * * *'],
    [['06:30', '12:00', '18:30'], ['mo', 'tu', 'we', 'th', 'fr'], '30 6,18 * * 1,2,3,4,5;0 12 * * 1,2,3,4,5'],
    [['23:59'], ['sa', 'su'], '59 23 * * 6,0'],
  ]) {
    assert.equal(toCron(times, days), spec);
    assert.deepEqual(fromCron(spec), { times: [...times].sort(), days });
  }
});

test('gleichbedeutende Schreibweisen', () => {
  assert.deepEqual(fromCron(' 1  0 * * * '), { times: ['00:01'], days: [] });
  assert.deepEqual(fromCron('0 9 * * 1-5'), { times: ['09:00'], days: ['mo', 'tu', 'we', 'th', 'fr'] });
  assert.deepEqual(fromCron('0 9 * * 7'), { times: ['09:00'], days: ['su'] });
  assert.deepEqual(fromCron('0 9 * * 0-6'), { times: ['09:00'], days: [] });
  assert.deepEqual(fromCron('0,30 7 * * *').times, ['07:00', '07:30']);
});

test('doppelte und leere Zeiten', () => {
  assert.equal(toCron(['07:00', '', '07:00'], []), '0 7 * * *');
  assert.equal(toCron([], []), '');
});

test('nicht Abbildbares bleibt fremd', () => {
  for (const spec of ['*/15 * * * *', '0 */6 * * *', '0 9-17 * * *', '0 0 1 * *', '0 0 * 1 *', '* * * * *', '0 7 * * 1;0 8 * * 2', '0,10,20 1,2,3 * * *', '60 1 * * *', '', 'Unsinn']) assert.equal(fromCron(spec), null, spec);
});

test('in Worten', () => {
  assert.equal(describeCron('1 0 * * *'), 'jeden Tag um 00:01 Uhr');
  assert.equal(describeCron('*/15 * * * *'), 'alle 15 Minuten');
  assert.equal(describeCron('0 */6 * * *'), 'alle 6 Stunden');
  assert.equal(describeCron('0 9-17 * * 1-5'), 'stündlich von 9 bis 17 Uhr, Montag bis Freitag');
  assert.equal(describeCron('0 0 1 * *'), 'zu besonderen Zeiten');
});

test('Nachtruhe über Mitternacht', () => {
  const night = { from: '23:00', to: '06:00' };
  assert.equal(inQuiet('00:01', night), true);
  assert.equal(inQuiet('06:00', night), false);
  assert.equal(inQuiet('12:00', night), false);
  assert.equal(inQuiet('00:01', null), false);
});
