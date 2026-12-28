// node --test assets/js/pages/.test/tageszeit.test.mjs
import '../../../../dev/sprache/deutsch.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import * as t from '../tageszeit.js'; import { KINDS } from '../baukasten/inhalte.js'; import { answer, askOf, greet, questions } from '../baukasten/felder.js';
const el = (properties) => ({ id: 'a', type: 'text', x: 0, y: 0, properties });
const start = (p = {}, quiet) => t.fillIn({ ...t.readGreeting(el({ text: 'Hallo', ...p }), { quiet }), mode: 'parts' });

test('Abschnitte schließen lückenlos an und kommen unverändert zurück', () => {
  const g = start(); const e = t.writeGreeting(el({ text: 'Hallo', slot: 'x' }), g); const v = e.properties.variants;
  assert.deepEqual(v.map((x) => x.from), ['05:00', '11:00', '14:00', '18:00', '22:00']); v.forEach((x, i) => assert.equal(x.to, v[(i + 1) % v.length].from));
  assert.equal(e.properties.text, 'Hallo'); assert.equal(e.properties.slot, 'x');
  assert.deepEqual(t.writeGreeting(e, t.readGreeting(e)), e);
});
test('Ein leerer Abschnitt verlängert den davor, einer allein gilt rund um die Uhr', () => {
  const g = start(); g.parts.mittags.texts = ' \n'; const v = t.sections(g); assert.equal(v[0].to, '14:00'); assert.equal(v.length, 4);
  for (const k of ['nachmittags', 'abends', 'nachts']) g.parts[k].texts = ''; const [one, more] = t.sections(g); assert.equal(one.from, one.to); assert.equal(more, undefined);
});
test('Alles geleert oder zurückgeschaltet hinterlässt gewöhnlichen Text', () => {
  const e = t.writeGreeting(el({ text: 'Hallo' }), start()); const back = t.writeGreeting(e, { ...t.readGreeting(e), mode: 'fixed' });
  assert.deepEqual(back.properties, { text: 'Hallo' });
});
test('Fremde Abschnitte bleiben erhalten', () => { const own = { from: '08:00', to: '12:00', days: ['su'], texts: ['Sonntag'] }; const e = t.writeGreeting(el({ text: '' }), { ...start({ variants: [own] }), text: '' }); assert.deepEqual(e.properties.variants.at(-1), own); assert.equal(e.properties.text, 'Guten Morgen'); });
test('Gute Nacht kommt vor der Ruhezeit', () => {
  assert.equal(t.partTimes({ from: '23:00', to: '06:00' }).nachts, '22:00'); assert.equal(t.partTimes({ from: '21:30', to: '06:00' }).nachts, '20:30'); assert.equal(t.partTimes({ from: '18:30', to: '06:00' }).nachts, '19:00');
  assert.equal(t.partTimes({ from: '13:00', to: '15:00' }).nachts, '22:00'); assert.ok(t.asleep('22:00', { from: '21:30', to: '06:00' })); assert.ok(!t.asleep('06:00', { from: '21:30', to: '06:00' }));
});
test('Gleicher Beginn fällt auf', () => { const g = start(); g.parts.mittags.from = '05:00'; assert.deepEqual(t.clash(g), ['morgens', 'mittags']); assert.equal(t.clash(start()), null); });
test('Geburtstag und Festtage', () => { const g = { ...start(), birthday: '05-14', special: false }; const e = t.writeGreeting(el({ text: 'Hallo' }), g); assert.deepEqual(e.properties.occasions.map((o) => o.on), ['05-14']); const r = t.readGreeting(e); assert.equal(r.birthday, '05-14'); assert.equal(r.special, false); });
test('Vorschläge sind kurz und vollständig', () => { for (const key of [...Object.keys(t.PARTS), 'sonntag', 'wochenende']) for (const { value } of t.TONES) { const s = t.sayFor(key)[value]; assert.ok(s.length >= 3); for (const x of s) assert.ok(x.length <= 34, x); } });
test('Fragen: nur gekennzeichnete Texte, Bild einer Tageszeit bekommt wechselnde Sätze', () => {
  assert.equal(askOf(el({ text: 'x', ask: 'Gruß' })), 'text'); const e = { ...el({ text: 'Moin', ask: 'Gruß', askPart: 'morgens' }) }; const [q] = questions([e]); assert.equal(q.kind, 'greeting'); assert.equal(q.value.only, 'morgens');
  const [n] = answer([e], q, t.fillIn({ ...q.value, mode: 'daily' })); assert.equal(n.properties.variants[0].texts[0], 'Moin'); assert.equal(n.properties.variants[0].from, n.properties.variants[0].to); assert.equal(questions([n])[0].value.mode, 'daily');
});
test('Baukasten: neuer Gruß bringt Sätze mit', () => { const [p] = KINDS.greeting.build({ x: 0, y: 0, w: 400, h: 240 }); assert.equal(p.props.variants.length, 5); });
test('Bilder folgen den Zeiten des Grußes', () => { const list = greet([el({ text: 'x', ask: 'Gruß', askDay: 'an' }), { id: 'b', type: 'shape', properties: { shown: { part: 'nachts', from: '22:00', to: '05:00' } } }], { from: '21:30', to: '06:00' }); assert.equal(list[0].properties.variants.length, 5); assert.deepEqual(list[1].properties.shown, { part: 'nachts', from: '20:30', to: '05:00' }); });
test('Vorschau überspringt Festtage', () => { const day = (g) => new Date(t.momentOf('05:00', g, new Date(2026, 11, 24, 12))).getDate(); assert.equal(day({ special: true, birthday: '12-27' }), 28); assert.equal(day({ special: false, birthday: '' }), 24); });
test('Geburtstage aus der Liste: bleibt beim Speichern stehen und lässt sich abschalten', () => { const e = t.writeGreeting(el({ text: 'Hallo' }), { ...start(), useBirthdays: true }); assert.equal(e.properties.useBirthdays, true); const g = t.readGreeting(e); assert.equal(g.useBirthdays, true); assert.equal('useBirthdays' in t.writeGreeting(e, { ...g, useBirthdays: false }).properties, false); assert.equal('listDays' in t.writeGreeting(e, { ...g, listDays: ['05-14'] }).properties, false); assert.ok(t.isFeast({ ...g, special: false, listDays: ['05-14'] }, new Date(2027, 4, 14))); });
