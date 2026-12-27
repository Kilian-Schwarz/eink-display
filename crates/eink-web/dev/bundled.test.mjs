// node --test crates/eink-web/dev/bundled.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bundledOffer, offers } from '../assets/js/photos/bundled.js';
import { check } from '../assets/js/core/shape.js';

const base = { albumId: undefined, onlyHidden: false, missing: 16, allowed: true };

test('button only while pictures are missing, in the list of all photos', () => {
  assert.ok(offers(base));
  assert.ok(offers({ ...base, missing: 1 }));
  for (const change of [{ missing: 0 }, { missing: undefined }, { albumId: 'bundled' }, { onlyHidden: true }, { allowed: false }]) {
    assert.equal(offers({ ...base, ...change }), false, JSON.stringify(change));
    assert.equal(bundledOffer({ ...base, ...change, add() {} }), null);
  }
});

test('the answer of the frame keeps the counts', () => {
  const answer = check('GET', '/api/photos', { photos: [], total: 16, page: 1, limit: 60, own: 0, bundled_missing: 3 });
  assert.equal(answer.own, 0);
  assert.equal(answer.bundled_missing, 3);
});
