import test from 'node:test';
import assert from 'node:assert/strict';
import { isShowing } from '../status.js';

const at = (page, kind = 'override') => ({ shown: { page, reason: { kind } } });

test('nur was am Display steht, gilt als gezeigt', () => {
  const photo = { show: { type: 'photo', name: 'herz.jpg' } };
  assert.equal(isShowing(at({ photo: 'herz.jpg' }), photo), true);
  assert.equal(isShowing(at({ design: 'standard' }, 'default'), photo), false);
  assert.equal(isShowing(at({ photo: 'anderes.jpg' }), photo), false);
  assert.equal(isShowing({ shown: null }, photo), false);
});

test('Seiten, Alben und zurück zum Plan', () => {
  assert.equal(isShowing(at({ design: 'a' }), { show: { type: 'design', id: 'a' } }), true);
  assert.equal(isShowing(at({ design: 'b' }), { show: { type: 'design', id: 'a' } }), false);
  assert.equal(isShowing(at({ photo: 'x.jpg' }), { show: { type: 'album', id: 'urlaub' } }), true);
  assert.equal(isShowing(at({ design: 'standard' }, 'default'), { show: { type: 'album', id: 'leer' } }), false);
  assert.equal(isShowing(at({ design: 'standard' }, 'default'), null), true);
});
