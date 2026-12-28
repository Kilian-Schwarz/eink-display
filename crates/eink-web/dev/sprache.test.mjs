// German and English are complete: node --test dev/sprache.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

test('every sentence exists in both languages', () => {
  const tool = fileURLToPath(new URL('./sprache/wandeln.mjs', import.meta.url));
  const r = spawnSync(process.execPath, ['--expose-internals', tool, 'pruefen'], { encoding: 'utf8' });
  assert.equal(r.status, 0, r.stdout + r.stderr);
});

const run = (lang, code) => {
  const start = `${lang === 'de' ? `import ${JSON.stringify(new URL('./sprache/deutsch.mjs', import.meta.url).href)};` : ''}
    globalThis.document = { documentElement: { lang: ${JSON.stringify(lang)}, dataset: { display: 'de' } } };
    const s = await import(${JSON.stringify(new URL('../assets/js/core/sprache.js', import.meta.url).href)});
    const f = await import(${JSON.stringify(new URL('../assets/js/core/format.js', import.meta.url).href)});
    f.setTimezone('Europe/Berlin'); const now = new Date('2026-12-25T10:00:00Z');
    console.log(JSON.stringify(${code}));`;
  const r = spawnSync(process.execPath, ['--input-type=module', '-e', start], { encoding: 'utf8' });
  assert.equal(r.status, 0, r.stderr);
  return JSON.parse(r.stdout);
};
const FORMS = `[f.day(now, now), f.day('2026-12-28T10:00:00Z', now), f.dayTime('2027-01-02T13:05:00Z', now), f.date(now), f.clock(now), f.number(1234.5, 1),
  f.minutes(1440), f.minutes(180), f.weekdays(['mo', 'tu', 'we']), f.listed(['a', 'b', 'c']), s.t('Save'), s.t('Settings'), s.t('no such {x}', { x: 1 }), s.t('{keep} {x}', { x: 1 }),
  s.tx('Photo “{shorten}”', { shorten: 7 }), s.tDisplay('Save'), s.t('{n} selected', { n: 1440 }), s.tn(1, 'Too many attempts. Please wait {n} second.', 'Too many attempts. Please wait {n} seconds.')]`;
test('dates, numbers and sentences in German', () => assert.deepEqual(run('de', FORMS), ['heute', 'Mo., 28.12.', 'Sa., 02.01.2027 um 14:05 Uhr', '25.12.2026', '11:00 Uhr', '1.234,5',
  '1 Tag', '3 Stunden', 'Mo bis Mi', 'a, b und c', 'Speichern', 'Gerät', 'no such 1', '{keep} 1', ['Foto „', 7, '“'], 'Speichern', '1.440 ausgewählt', 'Das waren zu viele Versuche. Bitte warte 1 Sekunde.']));
test('dates, numbers and sentences in English', () => assert.deepEqual(run('en', FORMS), ['today', 'Mon 28 Dec', 'Sat 2 Jan 2027 at 14:05', '25 Dec 2026', '11:00', '1,234.5',
  '1 day', '3 hours', 'Mon to Wed', 'a, b and c', 'Save', 'Settings', 'no such 1', '{keep} 1', ['Photo “', 7, '”'], 'Save', '1,440 selected', 'Too many attempts. Please wait 1 second.']));
