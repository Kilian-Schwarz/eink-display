// The setup page stands alone, without the dictionaries: every sentence in its script is a pair { de, en }.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const html = readFileSync(new URL('../assets/setup/index.html', import.meta.url), 'utf8');
const script = html.split('<script>')[1].split('</script>')[0].replace(/\/\*[\s\S]*?\*\//g, '');
const VALUE = String.raw`'(?:[^'\\]|\\.)*'(?: \+ [\w.]+(?: \+ '(?:[^'\\]|\\.)*')?)*`;
const PAIR = new RegExp(`\\{ de: (${VALUE}), en: (${VALUE}) \\}`, 'g');
const values = (s) => (s.match(/\+ [\w.]+/g) || []).sort();

test('both languages carry the same values', () => {
  const pairs = [...script.matchAll(PAIR)];
  assert.ok(pairs.length > 150, `${pairs.length} pairs`);
  for (const [, de, en] of pairs) {
    assert.ok(en.length > 2, de);
    assert.deepEqual(values(en), values(de), de);
    assert.doesNotMatch(en.replace('WLAN-Schlüssel', ''), /[äöüß„]|WLAN/i, en);
  }
});

test('no sentence stands outside of a pair', () => {
  const rest = script.replace(PAIR, '').replace(/var CITIES = [\s\S]*?var PROBLEMS/, '');
  const known = new Set(['use strict', 'E-Ink Display', 'Deutsch', 'English', 'Content-Type', 'Accept-Language', ', ohne Passwort', ', no password']);
  const found = [...rest.matchAll(/'((?:[^'\\]|\\.)*)'/g)].map((m) => m[1])
    .filter((s) => /[A-Za-zÄÖÜäöüß]{2,}[ .,?!]+[A-Za-zÄÖÜ„]|[a-zäöüß]{3}[.?!]$|^[A-ZÄÖÜ][a-zäöüß]{2,}/.test(s) && !known.has(s));
  assert.deepEqual(found, []);
});

test('nothing the small browsers of the sign-in window lack', () => {
  assert.doesNotMatch(script, /=>|`|\?\.|\?\?|replaceChildren|\basync\b|\bconst\b|\blet\b|\.at\(/);
});

test('no [[ ]], the build would take it for a text mark', () => assert.ok(!html.includes('[[')));
