import test from 'node:test';
import assert from 'node:assert/strict';

class Node {
  constructor(tag) { Object.assign(this, { tag, children: [], attributes: {}, listeners: {}, classList: { add() {}, remove() {} } }); }
  setAttribute(k, v) { this.attributes[k] = v; }
  getAttribute(k) { return this.attributes[k] ?? null; }
  removeAttribute(k) { delete this.attributes[k]; }
  addEventListener(k, f) { this.listeners[k] = f; }
  append(...x) { this.children.push(...x); }
  remove() { this.gone = true; }
  closest() { return null; }
  after(x) { this.problem = x; }
  get text() { return this.children.map((c) => (typeof c === 'string' ? c : c.text)).join(' '); }
  all(tag) { return this.children.filter((c) => c instanceof Node).flatMap((c) => [...(c.tag === tag ? [c] : []), ...c.all(tag)]); }
}
globalThis.Node ??= Node;
globalThis.document = { documentElement: { lang: 'en', dataset: {} }, addEventListener() {}, querySelectorAll: () => [], createElement: (tag) => new Node(tag), createElementNS: (_, tag) => new Node(tag) };
const { reportsCard, reportsHint, reportsValue } = await import('../meldefrage.js');
const { api } = await import('../api.js');
const { hintOrder } = await import('../start.js');
const { draftValue } = await import('../../device/general.js');

const service = 'updates.example';
const press = async (label, patch) => {
  const card = reportsCard({ service });
  const [old, sent] = [api.patch, []];
  api.patch = async (path, change) => { sent.push([path, change]); return patch?.(); };
  try { await card.all('button').find((b) => b.text === label).listeners.click({ preventDefault() {} }); } finally { api.patch = old; }
  return { card, sent };
};

test('the hint names the recipient; “Got it” is no consent', async () => {
  const seen = await press('Got it');
  assert.ok(seen.card.text.includes(service));
  assert.deepEqual(seen.sent, [['/api/prefs', { usage_notice_seen: true }]]);
  assert.ok(seen.card.gone && seen.card.done);
  assert.deepEqual((await press('Turn off')).sent, [['/api/prefs', { usage_reports: false }]]);
});

test('it stays when saving fails', async () => {
  const { card } = await press('Turn off', () => { throw new Error('offline'); });
  assert.ok(!card.gone && !card.done);
});

test('shown until someone decides or closes it, never without an update service', () => {
  const on = { enabled: true, service };
  assert.ok(reportsHint({}, on));
  for (const prefs of [{ usage_reports: true }, { usage_reports: false }, { usage_notice_seen: true }]) assert.ok(!reportsHint(prefs, on));
  for (const update of [null, false, { enabled: false, service: '' }, { enabled: true, service: '' }]) assert.ok(!reportsHint({}, update));
});

test('it stays below the question about the place', () => {
  const [ask, hint, photos] = [{ first: true }, { stays: true }, { photos: true }];
  assert.deepEqual(hintOrder([ask, hint, photos], null), { above: ask, below: [hint] });
});

test('the switch: nothing decided stays so, only after a saved “off” it is a yes', () => {
  assert.equal(draftValue({ device_name: 'x' }, {}).usage_reports, null);
  assert.deepEqual([null, undefined, true, false].map((saved) => reportsValue(saved, true)), [null, null, true, true]);
  assert.deepEqual([null, true, false].map((saved) => reportsValue(saved, false)), [false, false, false]);
});
