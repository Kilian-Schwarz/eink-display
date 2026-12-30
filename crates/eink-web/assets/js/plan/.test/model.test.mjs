// node --test assets/js/plan/.test/model.test.mjs   (Ordner mit Punkt: build.rs packt ihn nicht ein)
import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as m from '../model.js';
import { wallNow } from '../../core/format.js';

const e = (id, when, more) => ({ id, name: id, enabled: true, show: { type: 'design', id: 'x' }, when: { dates: null, weekdays: [], time: null, ...when }, ...more });
const yearly = (from, to) => ({ dates: { from, to, yearly: true } });
const time = (from, to) => ({ time: { from, to } });

test('Zeiträume: Silvester, 29.02., Grenzen', () => {
  assert.ok(m.inDates(yearly('12-20', '01-06').dates, '2027-01-03'));
  assert.ok(m.inDates(yearly('12-20', '01-06').dates, '2026-12-20'));
  assert.ok(!m.inDates(yearly('12-20', '01-06').dates, '2027-01-07'));
  assert.ok(m.inDates(yearly('02-29', '02-29').dates, '2027-02-28'));
  assert.ok(!m.inDates(yearly('02-29', '02-29').dates, '2028-02-28'));
});

test('Nachtfenster zählt zum Starttag', () => {
  const x = e('n', { weekdays: ['mo'], ...time('21:00', '06:00') });
  assert.ok(m.activeAt(x, '2026-12-28', 22 * 60)); // Montag
  assert.ok(m.activeAt(x, '2026-12-29', 5 * 60)); // Dienstag früh
  assert.ok(!m.activeAt(x, '2026-12-28', 5 * 60));
});

test('Überschneidung: Advent und Weihnachten treffen sich am 24.12.', () => {
  const list = [e('Weihnachten', yearly('12-24', '12-26')), e('Advent', yearly('12-01', '12-24'))];
  const [c] = m.conflicts(list, '2026-12-01');
  assert.equal(c.date, '2026-12-24');
  assert.equal(c.winner.id, 'Weihnachten');
  assert.equal(m.conflictText(c, '2026-12-01'), 'Am Do., 24.12. gewinnt „Weihnachten“. „Advent“ kommt dann nicht dran.');
  assert.equal(m.conflicts(list, '2026-12-27')[0].date, '2027-12-24');
});

test('Keine Überschneidung: andere Gruppe, ausgeschaltet, vergangen, Zeiten berühren sich', () => {
  assert.equal(m.conflicts([e('a', yearly('12-01', '12-24')), e('b', {})], '2026-12-01').length, 0);
  assert.equal(m.conflicts([e('a', {}), e('b', {}, { enabled: false })], '2026-12-01').length, 0);
  assert.equal(m.conflicts([e('a', { dates: { from: '2026-01-01', to: '2026-01-02', yearly: false } }), e('b', yearly('01-01', '01-05'))], '2026-03-01').length, 0);
  assert.equal(m.conflicts([e('a', time('06:00', '09:00')), e('b', time('09:00', '12:00'))], '2026-12-01').length, 0);
});

test('Überschneidung über Mitternacht und Teilzeit', () => {
  const [c] = m.conflicts([e('a', { weekdays: ['mo', 'tu'], ...time('18:00', '22:00') }), e('b', time('21:00', '06:00'))], '2026-12-25');
  assert.equal(c.from, '21:00');
  assert.equal(c.to, '22:00');
  assert.match(m.conflictText(c, '2026-12-25'), /^Mo, Di von 21:00 bis 22:00 Uhr gewinnt/);
  const [d] = m.conflicts([e('nacht', { weekdays: ['mo'], ...time('22:00', '06:00') }), e('frueh', { weekdays: ['tu'], ...time('05:00', '07:00') })], '2026-12-25');
  assert.deepEqual([d.date, d.from, d.to], ['2026-12-29', '05:00', '06:00']);
});

test('Sätze', () => {
  assert.equal(m.whenText({ ...yearly('12-01', '12-24') }), 'Jedes Jahr vom 1. bis 24. Dezember');
  assert.equal(m.whenText(yearly('05-03', '05-03')), 'Jedes Jahr am 3. Mai');
  assert.equal(m.whenText({ dates: { from: '2027-06-28', to: '2027-07-09', yearly: false } }), 'Vom 28. Juni bis 9. Juli 2027');
  assert.equal(m.whenText({ dates: null, weekdays: ['mo', 'tu', 'we', 'th', 'fr'], ...time('18:00', '22:00') }), 'Mo bis Fr, 18:00 bis 22:00 Uhr');
  assert.equal(m.whenText({ dates: null, weekdays: [], time: null }), 'Jeden Tag, den ganzen Tag');
});

test('Engerer Eintrag landet vor dem weiteren', () => {
  const list = [e('Advent', yearly('12-01', '12-24'))];
  assert.deepEqual(m.insertEntry(list, e('W', yearly('12-24', '12-26')), '2026-12-01').map((x) => x.id), ['W', 'Advent']);
  assert.deepEqual(m.insertEntry(list, e('Sommer', yearly('06-01', '08-31')), '2026-12-01').map((x) => x.id), ['Advent', 'Sommer']);
});

test('Verschieben nur innerhalb der Gruppe', () => {
  const list = [e('a', {}), e('x', yearly('01-01', '01-01')), e('b', {})];
  assert.deepEqual(m.move(list, 'b', -1).map((x) => x.id), ['b', 'x', 'a']);
  assert.equal(m.move(list, 'a', -1), list);
  assert.deepEqual(m.moveBefore(list, 'b', 'a').map((x) => x.id), ['b', 'a', 'x']);
});

test('Zeitpunkte in der Zeitzone des Rahmens, auch bei Umstellung', () => {
  assert.equal(m.instant('2026-12-25', '18:00', 'Europe/Berlin'), '2026-12-25T17:00:00.000Z');
  assert.equal(m.instant('2027-07-01', '18:00', 'Europe/Berlin'), '2027-07-01T16:00:00.000Z');
  assert.equal(m.instant('2027-03-29', '00:00', 'Europe/Berlin'), '2027-03-28T22:00:00.000Z');
  assert.deepEqual(wallNow('Europe/Berlin', new Date('2026-12-31T23:30:00Z')), { date: '2027-01-01', time: '00:30' });
});

test('Übersprungenes und Klartext', () => {
  const catalog = { designs: [{ id: 'd', name: 'Küche' }], albums: [{ id: 'a', name: 'Urlaub', photos: ['1.jpg'] }], photos: [{ filename: '1.jpg', original_name: 'See.jpg', hidden: true }] };
  assert.equal(m.skipReason({ type: 'album', id: 'a' }, catalog), 'Darin ist kein sichtbares Foto.');
  assert.equal(m.showText({ type: 'design', id: 'd' }, catalog), 'Seite „Küche“');
  assert.equal(m.showText({ type: 'playlist', id: 'p' }, catalog, [{ id: 'p', every_minutes: 60, items: [{ type: 'album', id: 'a' }] }]), 'Album „Urlaub“, jede Stunde');
});

test('Grund nennt, wer zurücksteht', () => {
  const list = [e('Advent', yearly('12-01', '12-24')), e('Abends', time('18:00', '22:00'))];
  assert.equal(m.why({ kind: 'occasion', entry: 'Advent' }, list, '2026-12-05', 19 * 60), 'Weil „Advent“ ein besonderer Tag ist. „Advent“ geht vor „Abends“.');
});

test('Jahrestag und eigener Tag stehen zur Wahl', () => {
  const j = m.suggestion('jahrestag', '2026-12-30');
  assert.deepEqual([j.when.dates, m.SUGGESTIONS.includes('jahrestag'), m.SUGGESTIONS.includes('tage')], [{ from: '12-30', to: '12-30', yearly: true }, true, true]);
  assert.equal(m.suggestion('tage', '2026-12-30').when.dates.yearly, false);
});

test('Aus der Liste fehlt nur, wer an seinem Tag noch nichts im Plan hat', () => {
  const people = [{ name: 'Oma', day: '09-16', kind: 'birthday' }, { name: 'Jahrestag', day: '04-21', kind: 'anniversary' }];
  const names = (entries) => m.unplanned(people, entries).map((p) => p.name);
  assert.deepEqual(names([]), ['Oma', 'Jahrestag']);
  assert.deepEqual(names([e('a', yearly('09-16', '09-16'))]), ['Jahrestag']);
  assert.deepEqual(names([e('a', yearly('09-01', '09-30')), e('b', { dates: { from: '2026-04-21', to: '2026-04-21', yearly: false } })]), ['Oma', 'Jahrestag']);
  assert.deepEqual(m.unplanned(null, []), []);
});
