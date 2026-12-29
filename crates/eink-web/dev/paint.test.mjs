// Live malen: Bündeln, Nummern, Abriss, Rückgängig. node --test dev/paint.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { extend, full, line, sheet, UNDO } from '../assets/js/photos/paint-model.js';

const op = (id = 1) => ({ id, color: 0, size: 10, points: [], way: 0 });
const tick = () => new Promise((r) => { setTimeout(r, 0); });
const err = (code, status = 0) => Object.assign(new Error(code), { code, status });

test('points while a message is on its way go out together', async () => {
  const sent = [];
  let free;
  const l = line({ every: 0, send: (m) => { sent.push(JSON.parse(JSON.stringify(m))); return new Promise((r) => { free = r; }); } });
  const o = op();
  l.points(o, [1, 1], { first: true });
  for (let i = 2; i < 50; i += 1) l.points(o, [i * 3, 5]);
  l.points(o, [], { end: true });
  assert.equal(sent.length, 1);
  free({}); await tick(); await tick();
  assert.equal(sent.length, 2);
  assert.deepEqual(sent.map((m) => m.nr), [1, 2]);
  assert.equal(sent[1].schritte.length, 1);
  assert.deepEqual([sent[1].schritte[0].neu, sent[1].schritte[0].e, sent[1].schritte[0].p.length], [false, true, 96]);
  assert.ok(JSON.stringify(sent[1]).length < 600);
});

test('a lost answer sends the same number again', async () => {
  const sent = []; const states = [];
  const l = line({ every: 0, wait: tick, onState: (s, lost) => states.push(lost), send: async (m) => { sent.push(m.nr); if (sent.length < 3) throw err('offline'); return {}; } });
  l.step('l');
  await l.empty();
  assert.deepEqual(sent, [1, 1, 1]);
  assert.deepEqual(states, [true, true, false]);
});

test('a gap reloads everything and goes on with the number of the frame', async () => {
  const sent = [];
  const l = line({ every: 0, wait: tick, onGap: async () => l.restart(7), send: async (m) => { sent.push(m.nr); if (sent.length === 1) throw err('malen_luecke', 409); return {}; } });
  l.step('l'); await l.empty();
  l.step('z'); await l.empty();
  assert.deepEqual(sent, [1, 8]);
});

test('the end stops everything', async () => {
  let ends = 0;
  const l = line({ every: 0, wait: tick, onEnd: () => { ends += 1; }, send: async () => { throw err('malen_vorbei', 409); } });
  l.step('l'); await l.empty(); l.step('l'); await tick();
  assert.equal(ends, 1);
});

test('after a long break the backlog stays within the limits of the frame', async () => {
  const sent = [];
  const l = line({ every: 0, wait: tick, send: async (m) => { sent.push(m); return {}; } });
  const o = op();
  const p = Array.from({ length: 9000 }, (_, i) => (i % 2 ? 100 : (i % 4 ? 700 : 20)));
  l.points(o, p, { first: true, end: true });
  for (let i = 0; i < 200; i += 1) l.step('z');
  await l.empty();
  const way = (q) => q.reduce((sum, v, i) => (i > 1 ? sum + Math.abs(v - q[i - 2]) : 0), 0);
  for (const m of sent) assert.ok(m.schritte.length <= 64 && m.schritte.reduce((n, s) => n + way(s.p || []), 0) <= 60000 && m.schritte.every((s) => (s.p || []).length <= 2000));
  const strokes = sent.flatMap((m) => m.schritte).filter((s) => s.t === 's');
  assert.deepEqual(strokes.flatMap((s) => s.p), p);
  assert.deepEqual([strokes.filter((s) => s.neu).length, strokes.filter((s) => s.e).length, strokes.at(-1).e], [1, 1, true]);
});

test('undo keeps as many steps as the frame', () => {
  const baked = [];
  const s = sheet({ bake: (o) => baked.push(o) });
  for (let i = 0; i < UNDO + 3; i += 1) s.begin(0, 4);
  assert.equal(baked.length, 3);
  s.clear();
  assert.ok(s.undo().clear);
  const o = s.begin(0, 4);
  assert.ok(extend(o, 1, 1) && !extend(o, 2, 2) && extend(o, 9999, -9999));
  assert.deepEqual(o.points, [1, 1, 840, -40]);
  for (let i = 0; !full(o); i += 1) extend(o, i % 2 ? 0 : 800, 0);
  assert.ok(o.way < 40000);
});
