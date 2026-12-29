// node --test crates/eink-web/dev/shelf.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { codeOf, fitting, jobKey, keepChosen, merge, MOST, nextPack, pickAll, tell, trouble } from '../assets/js/photos/shelf-model.js';
import { check } from '../assets/js/core/shape.js';

const photo = (n, more) => ({ id: `f${n}`, size: 100, here: false, ...more });
const many = (n) => Array.from({ length: n }, (_, i) => photo(i));
const job = (state, more) => ({ nr: 1, state, id: 'bb', name: 'Flur', total: 3, done: 3, added: ['a', 'b'], here: 0, failed: 0, ...more });

test('a photo that slid onto the next page appears once', () => {
  assert.deepEqual(merge([photo(1), photo(2)], [photo(2, { here: true }), photo(3)]).map((p) => [p.id, p.here]), [['f1', false], ['f2', true], ['f3', false]]);
});

test('select all skips what is here, what does not fit and more than one job takes', () => {
  assert.deepEqual(pickAll([photo(1), photo(2, { here: true }), photo(3)], 1e9), { ids: ['f1', 'f3'], why: null });
  assert.deepEqual(pickAll(many(5), 250), { ids: ['f0', 'f1'], why: 'room' });
  assert.deepEqual([pickAll(many(230), 1e9).ids.length, pickAll(many(230), 1e9).why], [MOST, 'most']);
  assert.equal(pickAll(many(MOST), 1e9, true).why, null);
  assert.equal(pickAll(many(MOST), 1e9, false).why, 'most');
  assert.deepEqual(pickAll(many(3), 0), { ids: [], why: 'room' });
});

test('a selection too big for the card or for one job is named before it starts', () => {
  assert.equal(fitting(many(3), 300), 3);
  assert.equal(trouble(many(3), new Set(['f0', 'f1']), 200), null);
  assert.deepEqual(trouble(many(3), new Set(['f0', 'f2']), 199), { why: 'room', fits: 1 });
  assert.deepEqual(trouble(many(230), new Set(many(201).map((p) => p.id)), 1e9), { why: 'most', fits: MOST });
});

test('after reloading only what is still missing stays selected', () => {
  assert.deepEqual([...keepChosen([photo(1), photo(2, { here: true })], new Set(['f1', 'f2', 'f9']))], ['f1']);
});

test('pictures come in packs of twelve, latest first, each at most twice', () => {
  const pack = nextPack(new Set(many(20).map((p) => p.id)), new Map([['f19', 2], ['f18', 1]]));
  assert.equal(pack.length, 12);
  assert.equal(pack[0], 'f18');
  assert.deepEqual(nextPack(new Set(['x']), new Map([['x', 2]])), []);
});

test('every state of a job says one thing and offers what works', () => {
  assert.equal(tell(null), null);
  assert.equal(tell(job('none')), null);
  assert.deepEqual(tell(job('running')), { say: 'running', cancel: true });
  assert.deepEqual(tell(job('done')), { say: 'done', kind: 'success', undo: true, show: null });
  assert.equal(tell(job('done', { added: ['a'], total: 1 })).show, 'a');
  assert.deepEqual(tell(job('done', { added: [], here: 3 })), { say: 'here', kind: 'info' });
  assert.equal(tell(job('done', { failed: 1 })).say, 'some');
  assert.deepEqual(tell(job('done', { failed: 3, added: [] })), { say: 'nothing', kind: 'warning', undo: false });
  assert.deepEqual(tell(job('stopped')), { say: 'part', kind: 'info', resume: true, undo: true, why: null });
  assert.equal(tell(job('broken', { error: { code: 'unreachable', message: '' } })).why, 'unreachable');
  assert.equal(tell(job('stopped', { added: [] })).undo, false);
  assert.equal(tell(job('undone')).say, 'undone');
});

test('a result already seen stays away, the next one and a running job do not', () => {
  const seen = jobKey(job('done'));
  assert.equal(tell(job('done'), seen), null);
  assert.ok(tell(job('done', { nr: 2 }), seen));
  assert.ok(tell(job('done', { added: ['c', 'd'] }), seen));
  assert.ok(tell(job('running'), jobKey(job('running'))));
});

test('the code of an error is found at home and over the internet', () => {
  assert.equal(codeOf({ code: 'closed' }), 'closed');
  assert.equal(codeOf({ code: 'rahmen', data: { rahmen: 'no_space' } }), 'no_space');
  assert.equal(codeOf(undefined), '');
});

test('the answers of the frame pass the check used over the internet', () => {
  const read = (f) => JSON.parse(readFileSync(new URL(`../../../fixtures/${f}.json`, import.meta.url), 'utf8'));
  for (const [file, method, path] of [['api/frames_shelf_photos', 'GET', '/api/frames/00000000000000bb/shelf/photos'], ['api/post_frames_take', 'POST', '/api/frames/00000000000000bb/take'],
    ['frames/frames_take_done', 'GET', '/api/frames/take'], ['frames/frames_take_broken', 'GET', '/api/frames/take']]) {
    const answer = read(file);
    const passed = check(method, path, answer);
    for (const field of Object.keys(answer)) if (field !== 'list') assert.deepEqual(JSON.parse(JSON.stringify(passed[field])), answer[field], `${file}: ${field}`);
    if (answer.list) assert.deepEqual(passed.list.map((p) => [p.id, p.here, p.size]), answer.list.map((p) => [p.id, p.here, p.size]));
  }
});

const { clashes, needs, partText } = await import('../assets/js/plan/other-model.js');
const entry = (more) => ({ id: 'x', name: 'Morgens', enabled: false, when: { dates: null, weekdays: [], time: { from: '06:00', to: '09:00' } }, order: 'listed', parts: [{ kind: 'page', id: 'd', title: 'Küche', size: 10, gaps: ['calendar'] }], ...more });

test('an album or an entry can be undone before it is complete and says so when it is here', () => {
  assert.equal(tell(job('stopped', { what: 'plan', added: [], fresh: 2 })).undo, true);
  assert.equal(tell(job('broken', { what: 'albums', added: [], fresh: 0 })).undo, false);
  assert.deepEqual(tell(job('done', { what: 'plan', added: [], here: 3, fresh: 0 })), { say: 'here', kind: 'info' });
  assert.equal(tell(job('done', { what: 'plan', added: ['e-1'], failed: 1 })).say, 'some');
});

test('what stays out of an entry is counted before it is copied', () => {
  const e = entry({ parts: [{ kind: 'all', id: '', size: 0 }, { kind: 'photo', id: '', size: 0, lacks: 'hidden' }, { kind: 'album', id: 'a', title: 'Urlaub', size: 5 }] });
  assert.deepEqual(needs(e), { size: 5, lacks: 1, none: false, all: true, gaps: [] });
  assert.equal(needs(entry({ parts: [{ kind: 'photo', id: '', size: 0, lacks: 'gone' }] })).none, true);
  assert.equal(partText({ kind: 'photo', lacks: 'hidden' }), 'Hidden there');
});

test('an overlap with an own entry is told with the winner, others are not', () => {
  const own = (id, from, to, more) => ({ id, name: id, enabled: true, show: { type: 'design', id: 'd' }, when: { dates: null, weekdays: [], time: { from, to } }, ...more });
  const wide = own('Ganz früh', '05:00', '12:00'); const narrow = own('Kurz', '07:00', '07:30');
  const hits = clashes([wide, narrow, own('Abends', '18:00', '20:00'), own('Aus', '06:00', '09:00', { enabled: false })], entry(), '2027-03-01');
  assert.deepEqual(hits.map((c) => [c.winner.name, c.loser.name]), [['Morgens', 'Ganz früh'], ['Morgens', 'Kurz']]);
  assert.equal(clashes([own('Abends', '18:00', '20:00')], entry(), '2027-03-01').length, 0);
  assert.equal(clashes([own('Nacht', '22:00', '06:30')], entry(), '2027-03-01').length, 1);
});

test('a foreign schedule passes the check used over the internet, a crooked one does not', () => {
  const at = '/api/frames/00000000000000bb/shelf/plan';
  const base = { id: 'bb', name: 'Flur', total: 1, page: 0, pages: 1, room: 5, list: [] };
  const good = check('GET', at, { ...base, entries: [entry()] });
  assert.equal(good.entries[0].parts[0].title, 'Küche');
  assert.equal(check('GET', at, { ...base, entries: [entry({ parts: [{ kind: 'script', id: 'x' }] })] }).entries[0].parts.length, 0);
  assert.equal(check('GET', '/api/frames/00000000000000bb/shelf/photos?page=0&album=a-1', base).total, 1);
});
