// Warteschlange zum Hochladen: ein Bild nach dem anderen. Sie lebt weiter, auch wenn man den Bereich wechselt.
import { api, errorText, isAborted, url, reach } from '../core/api.js';
import { can } from '../core/basis.js';
import { h, fill, icon, announce } from '../core/dom.js';
import { shorten } from '../core/format.js';
import { button, buttonRow, disclosure, notice, progress } from '../core/ui.js';
import { thumb } from './common.js';
import { prepare } from './prepare.js';
import { t, tn } from '../core/sprache.js';

const items = [];
const events = new EventTarget();
let running = false;
let paused = null;
let current = null;
let control = null;
let misses = 0;
/** Offene Anzeigen, die oberste zuletzt. Eine erledigte Liste gehört nur dem Fenster, in dem sie gestartet wurde oder fertig wurde. */
const panels = [];
const belongs = (x, panel) => x.state !== 'fertig' || x.from === panel || x.till === panel;
/** Hinweise wie „sehr dunkel“ zählen erst als gelesen, wenn sie kurz zu sehen waren; sonst zeigt sie das nächste Fenster. */
const LOOK = 2000;
const unread = (x) => x.state === 'fertig' && x.warnings.length > 0 && !x.since;
function inherit() {
  const top = panels.at(-1);
  if (top) for (const x of items) if (unread(x) && !belongs(x, top)) Object.assign(x, { till: top, late: true });
}
/** Nimmt weg, was keine offene Anzeige mehr zeigt. */
function tidy(drop = () => false) {
  for (let i = items.length - 1; i >= 0; i--) if (items[i].state === 'fertig' && !unread(items[i]) && (drop(items[i]) || !panels.some((p) => belongs(items[i], p)))) items.splice(i, 1);
}

const emit = (name = 'change') => events.dispatchEvent(new Event(name));
const open = (x) => x.state === 'wartet' || x.state === 'aktiv';
export const uploading = () => items.some(open);

/** stored(dateiname) läuft je Foto, sobald es auf dem Rahmen liegt. */
export function add(files, album, stored) {
  const from = panels.at(-1);
  if (!items.some(open) && !items.some((x) => x.state === 'fehler')) tidy((x) => belongs(x, from));
  for (const file of files) items.push({ file, album, onDone: stored, from, state: 'wartet', part: 0, warnings: [], name: file.name });
  announce(tn(files.length, '{n} photo selected', '{n} photos selected'));
  emit();
  run();
}

function retry(list) {
  for (const x of list) Object.assign(x, { state: 'wartet', error: null, part: 0 });
  paused = null;
  misses = 0;
  emit();
  run();
}

async function send(item) {
  item.state = 'aktiv';
  item.step = t('Shrinking');
  emit();
  const { blob, name, takenAt } = await prepare(item.file);
  const form = new FormData();
  form.append('file', blob, name);
  // Während des Verkleinerns abgebrochen: nichts mehr senden.
  if (item.cancelled) return null;
  if (takenAt) form.append('taken_at', takenAt);
  if (item.album) form.append('album', item.album);
  item.step = t('Transferring');
  emit();
  control = new AbortController();
  return api.upload('/api/photos', form, { signal: control.signal, onProgress: (p) => { item.part = p; emit('part'); } });
}

async function run() {
  if (running) return;
  running = true;
  addEventListener('beforeunload', warn);
  for (;;) {
    current = !paused && items.find((x) => x.state === 'wartet');
    if (!current) break;
    const item = current;
    try {
      const answer = await send(item);
      if (!answer) continue;
      Object.assign(item, { state: 'fertig', stored: answer.filename, warnings: answer.warnings || [], file: null, till: panels.at(-1) });
      misses = 0;
      item.onDone?.(answer.filename);
      emit('stored');
    } catch (error) {
      if (isAborted(error) || item.cancelled) continue;
      item.state = 'fehler';
      // prepare() wirft fertige Sätze, der Rahmen ApiError.
      item.error = error.kind ? errorText(error) : error.message;
      if (error.kind === 'session') paused = t('You’re not signed in.');
      misses = error.kind === 'offline' || error.kind === 'timeout' ? misses + 1 : 0;
      if (misses >= 3) paused = reach.away ? t('The frame isn’t responding. Check your internet connection. If that doesn’t help, reload the page and select the photos again.') : t('The frame isn’t responding. Check its power and Wi-Fi.');
    }
    emit();
  }
  running = false;
  current = null;
  removeEventListener('beforeunload', warn);
  emit();
  emit('stored');
  if (!paused) {
    const failed = items.filter((x) => x.state === 'fehler').length;
    announce(failed ? tn(failed, 'Upload finished, {n} photo didn’t make it', 'Upload finished, {n} photos didn’t make it') : t('All photos are on the frame'));
  }
}
function warn(event) { event.preventDefault(); event.returnValue = ''; }

function cancel() {
  for (let i = items.length - 1; i >= 0; i--) {
    if (!open(items[i])) continue;
    items[i].cancelled = true;
    items.splice(i, 1);
  }
  paused = null;
  control?.abort();
  emit();
}

const HINTS = { dark: t('Very dark. You can brighten it when editing.'), small: t('Very small, it may look blurry.'), duplicate: t('This photo was already on the frame.') };

function itemRow(item, bars) {
  let text = { wartet: t('Waiting'), fertig: t('Saved on the frame'), fehler: item.error }[item.state];
  let bar = null;
  if (item.state === 'aktiv') {
    text = item.step;
    bar = h('progress', { max: 1, value: item.part, aria: { label: t('Transferring {name}', { name: item.name }) } });
    bars.push(bar);
  }
  const symbol = item.state === 'fehler' ? 'circle-alert' : item.state === 'fertig' ? 'circle-check' : 'image';
  return h('li', { class: `photos-zeile photos-zeile--${item.state}` },
    item.stored ? h('img', { class: 'photos-zeile__bild', src: thumb(item.stored), alt: '' }) : h('span', { class: 'photos-zeile__bild' }, icon(symbol)),
    h('div', { class: 'photos-zeile__text' },
      h('strong', null, shorten(item.name, 36)),
      h('span', null, text),
      item.warnings.map((w) => h('span', { class: 'photos-zeile__hinweis' }, icon('triangle-alert', { size: 16 }), HINTS[w] || w)),
      bar),
    item.state === 'fehler' && button({ label: t('Again'), small: true, icon: 'refresh-cw', onClick: () => retry([item]) }),
    item.state === 'fertig' && item.warnings.includes('duplicate') && can('DELETE /api/media/images/{f}') && button({
      label: t('Remove copy'), small: true, busy: t('Removing'),
      onClick: async () => {
        await api.delete(url`/api/media/images/${item.stored}`);
        items.splice(items.indexOf(item), 1);
        emit();
        emit('stored');
      },
    }));
}

/** Anzeige der Warteschlange. onStored läuft, wenn neue Fotos auf dem Rahmen sind (gebündelt). */
export function uploadPanel({ signal, onStored }) {
  const el = h('div', { class: 'photos-warteschlange', hidden: true });
  const total = progress({ label: t('Uploading photos') });
  const head = h('div', { class: 'stapel' });
  const notable = h('ul', { class: 'photos-liste', aria: { label: t('Current and flagged') } });
  const allList = h('ul', { class: 'photos-liste', aria: { label: t('All pictures from this batch') } });
  const all = disclosure({ title: t('View each picture'), children: allList });
  el.append(total, head, notable, all);
  let bars = []; let count = () => {};
  const update = () => {
    const mine = items.filter((x) => belongs(x, el));
    el.hidden = !mine.length;
    if (!mine.length) return;
    for (const x of mine) if (x.state === 'fertig') x.since ||= Date.now();
    const done = mine.filter((x) => x.state === 'fertig').length;
    const failed = mine.filter((x) => x.state === 'fehler');
    const busy = mine.some(open);
    const late = mine.every((x) => x.late);
    total.hidden = !busy && !failed.length; // fertig sagt schon der Satz darunter
    all.hidden = mine.length < 2;
    count = () => total.set(done, mine.length, busy && !paused ? t('Keep this page open and the screen on until all photos are up.') : '', (mine.includes(current) && current.part) || 0);
    count();
    fill(head,
      paused && notice({ kind: 'warning', title: t('Upload paused'), text: paused, actions: button({ label: t('Continue uploading'), icon: 'play', onClick: () => retry(items.filter((x) => x.state === 'fehler')) }) }),
      late && h('h3', null, t('About your last upload')),
      !late && !busy && !failed.length && notice({ kind: 'success', text: done === 1 ? t('The photo is saved on the frame.') : t('All {done} photos are saved on the frame.', { done }) }),
      !busy && failed.length > 0 && notice({ kind: 'error', text: `${tn(failed.length, '{n} photo didn’t work.', '{n} photos didn’t work.')} ${done ? tn(done, '{n} photo is saved.', '{n} photos are saved.') : ''}` }),
      buttonRow(
        !paused && failed.length > 1 && button({ label: t('Retry {length} photos', { length: failed.length }), icon: 'refresh-cw', onClick: () => retry(failed) }),
        busy && button({ label: t('Cancel the rest'), kind: 'quiet', onClick: cancel }),
        !busy && button({ label: t('Close list'), kind: 'quiet', onClick: () => { for (const x of mine) items.splice(items.indexOf(x), 1); emit(); } })));
    bars = [];
    fill(notable, mine.filter((x) => x.state === 'aktiv' || x.state === 'fehler' || x.warnings.length).map((x) => itemRow(x, bars)));
    fill(allList, all.open ? mine.map((x) => itemRow(x, bars)) : null);
  };
  all.addEventListener('toggle', update);
  let timer = null;
  const stored = () => { timer ||= setTimeout(() => { timer = null; onStored(); }, items.some(open) ? 2500 : 100); };
  const part = () => { for (const bar of bars) bar.value = current?.part || 0; count(); };
  events.addEventListener('change', update, { signal });
  events.addEventListener('part', part, { signal });
  events.addEventListener('stored', stored, { signal });
  signal.addEventListener('abort', () => {
    clearTimeout(timer);
    panels.splice(panels.indexOf(el), 1);
    for (const x of items) if (x.state === 'fertig' && belongs(x, el) && x.since > Date.now() - LOOK) x.since = 0;
    inherit();
    tidy();
    emit();
  }, { once: true });
  panels.push(el);
  inherit();
  update();
  return el;
}
