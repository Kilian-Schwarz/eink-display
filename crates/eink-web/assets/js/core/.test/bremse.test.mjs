import test from 'node:test';
import assert from 'node:assert/strict';
import { createGate } from '../bremse.js';

const wait = (ms) => new Promise((r) => { setTimeout(r, ms); });
test('nie zwei zugleich, dazwischen Pause', async () => {
  const run = createGate({ pause: 60 }); let now = 0; let most = 0; const at = [];
  await Promise.all([1, 2, 3].map(async () => run(async () => { at.push(Date.now()); most = Math.max(most, ++now); await wait(90); now -= 1; })));
  assert.equal(most, 1); assert.ok(at[1] - at[0] >= 55 && at[2] - at[1] >= 55);
});
test('beim Tippen geht nur der letzte Stand hinaus', async () => {
  const run = createGate({ pause: 80 }); const sent = []; let old;
  await run(async () => sent.push('erst'));
  const all = [];
  for (const letter of 'abcd') { old?.abort(); old = new AbortController(); all.push(run(async () => sent.push(letter), old.signal).catch((e) => assert.equal(e.kind, 'aborted'))); await wait(20); }
  await Promise.all(all);
  assert.deepEqual(sent, ['erst', 'd']);
});
test('zu schnell wird still wiederholt, anderes nicht', async () => {
  const run = createGate({ pause: 0, again: [5, 5] }); let n = 0;
  assert.equal(await run(async () => { if (++n < 3) throw Object.assign(new Error(), { status: 429 }); return 'gut'; }), 'gut');
  let m = 0; await assert.rejects(run(async () => { m += 1; throw Object.assign(new Error(), { status: 500 }); })); assert.equal(m, 1);
  await assert.rejects(run(async () => { throw Object.assign(new Error(), { status: 429 }); }));
  assert.equal(await run(async () => 'weiter'), 'weiter');
});
