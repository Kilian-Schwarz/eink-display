import '../../../../dev/sprache/deutsch.mjs';
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MOST, addCalendar, calendarList, calendarProps, hasCalendar, renameCalendar, sameCalendar, suggestMark } from '../kalender.js';
import { calendarsIn } from '../model.js';

test('Ein Kalender bleibt, wie er war', () => {
  assert.deepEqual(calendarProps(calendarList({ icalUrl: 'https://a.example/a.ics' })), { icalUrl: 'https://a.example/a.ics', calendars: undefined });
  assert.deepEqual(calendarList({}), [{ icalUrl: '', name: '', mark: '' }]);
  assert.ok(!hasCalendar({}) && !hasCalendar({ calendars: [{}, { icalUrl: '' }] }) && hasCalendar({ icalUrl: '', calendars: [{}, { icalUrl: 'x' }] }));
});
test('Dazu, umbenennen, entfernen', () => {
  let list = addCalendar(calendarList({ icalUrl: 'https://a.example' }), 'https://b.example');
  assert.deepEqual(list.map((c) => [c.name, c.mark]), [['Kalender 1', 'K1'], ['Kalender 2', 'K2']]);
  assert.deepEqual(calendarProps(list), { icalUrl: 'https://a.example', calendars: [{ name: 'Kalender 1', mark: 'K1' }, { icalUrl: 'https://b.example', name: 'Kalender 2', mark: 'K2' }] });
  assert.deepEqual(calendarList(calendarProps(list)), list);
  for (const part of ['J', 'Ju', 'Judo']) list = renameCalendar(list, 1, part);
  assert.equal(list[1].mark, 'J');
  list[1].mark = 'Xy';
  assert.equal(renameCalendar(list, 1, 'Turnen')[1].mark, 'Xy', 'ein eigenes Kürzel bleibt');
  assert.deepEqual(calendarProps(list.slice(1)), { icalUrl: 'https://b.example', calendars: undefined }, 'der zweite rückt nach');
  // Nach dem Entfernen bekommt kein neuer Kalender einen vergebenen Namen.
  const three = addCalendar(addCalendar(calendarList({ icalUrl: 'a' }), 'b'), 'c');
  assert.deepEqual(addCalendar([three[0], three[2]], 'd').map((c) => c.name), ['Kalender 1', 'Kalender 3', 'Kalender 4']);
  for (let i = 0; i < 9; i += 1) list = addCalendar(list, `https://${i}.example`);
  assert.equal(list.length, MOST);
  assert.equal(new Set(list.map((c) => c.mark)).size, MOST);
});
test('Kürzel aus dem Namen', () => {
  assert.deepEqual(['Klasse 3a', 'judo', '  ', 'Ämter', '🎂 Feste'].map((n) => suggestMark(n)), ['K3', 'J', '', 'Ä', 'F']);
  assert.deepEqual([suggestMark('Kinder', ['K']), suggestMark('Kinder', ['K', 'Ki'])], ['Ki', 'Kin']);
});
test('Adressen aus der Liste sind bekannt und werden wiedererkannt', () => {
  const page = { name: 'A', elements: [{ properties: { icalUrl: 'https://a.example', calendars: [{ name: 'x' }, { icalUrl: 'https://b.example' }, { icalUrl: '' }] } }] };
  assert.deepEqual(calendarsIn([page]).map((c) => c.url), ['https://a.example', 'https://b.example']);
  assert.ok(sameCalendar('webcal://a.example/x', ' https://a.example/x') && !sameCalendar('https://a.example/x', 'https://a.example/y'));
});
