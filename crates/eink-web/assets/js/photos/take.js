// Der Auftrag „Übernehmen“. Er läuft auf dem Rahmen, die Seite fragt nur nach dem Stand.
import { api, errorText, isAborted, url } from '../core/api.js';
import { can, key, remote } from '../core/basis.js';
import { announce, fill, h } from '../core/dom.js';
import { listed } from '../core/format.js';
import { button, buttonRow, notice, progress } from '../core/ui.js';
import { t, tn } from '../core/sprache.js';
import { showControl } from './common.js';
import { codeOf, jobKey, tell } from './shelf-model.js';

export const SHELF = 'GET /api/frames/{id}/shelf/{what}';
const SEEN = key('eink-take');
const LONG = { timeout: 60000 };
const quoted = (name) => (name ? t('“{name}”', { name }) : t('The other frame'));

/** Was einer Seite hier noch fehlt; das kommt nie vom anderen Rahmen mit. */
const GAPS = { calendar: t('calendar'), hass: t('device from Home Assistant'), devices: t('device from Home Assistant'), place: t('place'), feed: t('web address'), url: t('web address'), date: t('date'), wifi: t('Wi-Fi'), photo: t('photo of your own') };
export const gapText = (gaps) => { const all = [...new Set((gaps || []).map((g) => GAPS[g]).filter(Boolean))]; return all.length ? t('Still to add here: {what}.', { what: listed(all) }) : ''; };
const isTemplate = (id) => String(id).startsWith('eigene-');

/** Sätze je Art, der Rest ist für Fotos und Seiten gleich. */
const PAGES = {
  copying: (who) => t('Copying pages from {name}', who), closed: (who) => t('{name} doesn’t show its pages.', who), busy: t('Something is already being copied.'),
  here: (n) => tn(n, 'This page is already here.', 'These pages are already here.'), done: (n) => tn(n, '{n} page copied.', '{n} pages copied.'), lost: t('Copying was interrupted. Please select the pages again.'),
};
const PHOTOS = {
  copying: (who) => t('Copying photos from {name}', who), closed: (who) => t('{name} doesn’t show its photos.', who), busy: t('Photos are already being copied.'),
  here: (n) => tn(n, 'This photo is already here.', 'These photos are already here.'), done: (n) => tn(n, '{n} photo copied.', '{n} photos copied.'), lost: t('Copying was interrupted. Please select the photos again.'),
};
const ALBUMS = {
  ...PHOTOS, copying: (who) => t('Copying album from {name}', who), here: () => t('This album is already here.'), done: () => t('The album is now here.'),
  parts: (n) => tn(n, '{n} photo is missing from it.', '{n} photos are missing from it.'), none: (who) => t('That didn’t work. See what {name} has now.', who), lost: t('Copying was interrupted. Please start it again.'),
};
const PLAN = {
  ...ALBUMS, copying: (who) => t('Copying entry from {name}', who), closed: (who) => t('{name} doesn’t show its schedule.', who), here: () => t('This entry is already in your schedule.'), done: () => t('The entry is now in your schedule.'),
  parts: (n) => tn(n, '{n} part couldn’t come along.', '{n} parts couldn’t come along.'), none: (who) => t('That didn’t work. Your schedule is unchanged. See what {name} has now.', who),
};
const words = (what) => ({ pages: PAGES, albums: ALBUMS, plan: PLAN }[what] || PHOTOS);

/** Fehler mit dem anderen Rahmen, in einem Satz. Bei allem Übrigen gilt der allgemeine Text. */
export function peerText(code, name, what = 'photos') {
  const who = { name: quoted(name) };
  return {
    unreachable: t('{name} can’t be reached right now.', who),
    needs_update: t('{name} needs an update first.', who),
    closed: words(what).closed(who),
    not_trusted: t('{name} is no longer connected.', who),
    not_found: t('{name} is no longer connected.', who),
    no_space: t('There is no more room here.'),
    busy: words(what).busy,
  }[code];
}

const events = new EventTarget();
let job = null;
let seen = '';
try { seen = localStorage.getItem(SEEN) || ''; } catch { /* ohne Speicher gilt es bis zum Neuladen */ }
const remember = () => {
  if (!job || job.state === 'running' || job.state === 'none') return;
  seen = jobKey(job);
  try { localStorage.setItem(SEEN, seen); } catch { /* siehe oben */ }
};
/** Nach einem Neustart weiß der Rahmen nichts mehr davon. */
let lost = false;

function accept(next) {
  const before = job;
  lost = before?.state === 'running' && next.state === 'none' && (before.what || 'photos');
  job = next;
  events.dispatchEvent(new Event('change'));
  if (before?.state === 'running' && next.state !== 'running') events.dispatchEvent(new Event('end'));
}
export const running = () => job?.state === 'running';

/** Startet einen Auftrag. Wirft, wenn der Rahmen ihn nicht annimmt; läuft schon einer, erscheint dieser. */
export async function start(id, ids, what = 'photos') {
  try {
    accept(await api.post(url`/api/frames/${id}/take`, { what, ids, show: false }, LONG));
  } catch (error) {
    if (error.uncertain || codeOf(error) === 'busy') await look().catch(() => {});
    if (!running()) throw error;
  }
}
const look = async (signal) => accept(await api.get('/api/frames/take', { signal }));

/** Stand des Auftrags mit Knöpfen; unsichtbar, solange es nichts zu sagen gibt. onEnd läuft, wenn sich die eigenen Fotos geändert haben. */
export function takePanel({ signal, onEnd, idle }) {
  const el = h('div', { class: 'photos-auftrag', tabindex: '-1', role: 'region', aria: { label: t('Copying') }, hidden: true });
  let drawn = '';
  let bar = null;
  let timer;
  let failed = null;

  const act = (work) => async () => {
    failed = null;
    try { accept(await work()); } catch (error) {
      if (isAborted(error)) return;
      failed = peerText(codeOf(error), job?.name, job?.what) || errorText(error);
      await look(signal).catch(() => {});
      draw();
    }
  };
  const close = () => { remember(); lost = false; failed = null; draw(); };

  function body(said) {
    const name = quoted(job.name);
    const say = words(job.what);
    const paged = job.what === 'pages';
    const whole = job.what === 'albums' || job.what === 'plan';
    if (said.say === 'running') {
      bar = progress({ label: say.copying({ name }) });
      return [bar, h('p', { class: 'feld__hinweis' }, t('This continues even if you leave the page.')),
        buttonRow(button({ label: t('Cancel'), busy: t('One moment'), onClick: act(() => api.delete('/api/frames/take', LONG)) }))];
    }
    const added = job.added.length;
    const text = {
      undone: () => t('Undone.'),
      here: () => say.here(job.total),
      done: () => [say.done(added), (paged || whole) && gapText(job.gaps)].filter(Boolean).join(' '),
      some: () => whole ? [say.done(added), say.parts(job.failed), gapText(job.gaps)].filter(Boolean).join(' ') : `${say.done(added)} ${tn(job.failed, '{n} didn’t work.', '{n} didn’t work.')}`,
      nothing: () => (whole ? say.none({ name }) : t('That didn’t work.')),
      part: () => [whole && job.what === 'plan' && t('Your schedule is unchanged so far.'), job.total > 0 && t('{done} of {total} copied.', { done: job.done, total: job.total }), said.why && (peerText(said.why, job.name, job.what) || t('That was interrupted.'))].filter(Boolean).join(' '),
    }[said.say]();
    announce(text);
    return [notice({ kind: said.kind, text, onClose: close }),
      buttonRow(
        paged && said.show && job.gaps?.length > 0 && button({ label: t('Finish setting up'), kind: 'main', href: isTemplate(said.show) ? `#seiten/neu/${said.show}` : `#seiten/${encodeURIComponent(said.show)}` }),
        whole && job.open && job.added.length > 0 && button({ label: t('Finish setting up'), kind: 'main', href: `#seiten/${encodeURIComponent(job.open)}` }),
        job.what === 'plan' && job.added.length > 0 && button({ label: t('Go to my schedule'), href: '#plan' }),
        job.what === 'albums' && job.added.length > 0 && button({ label: t('Open album'), kind: 'main', href: `#fotos/album/${encodeURIComponent(job.added[0])}` }),
        !whole && said.show && !(paged && isTemplate(said.show)) && can('POST /api/show_now') && showControl({ kind: paged && job.gaps?.length ? '' : 'main', override: () => ({ show: paged ? { type: 'design', id: said.show } : { type: 'photo', name: said.show }, until: null }), signal, label: t('Show here now') }),
        said.resume && button({ label: t('Continue'), kind: 'main', busy: t('One moment'), onClick: act(() => api.post('/api/frames/take/resume', {}, LONG)) }),
        said.undo && button({ label: t('Undo'), icon: 'undo-2', busy: t('One moment'), onClick: async () => { await act(() => api.post('/api/frames/take/undo', {}, LONG))(); if (job.state === 'undone') onEnd?.(); } }))];
  }

  function draw() {
    const said = tell(job, seen);
    const now = JSON.stringify([said, said && jobKey(job), lost, failed]);
    if (now !== drawn) {
      drawn = now; bar = null;
      const held = el.contains(document.activeElement);
      fill(el, failed && notice({ kind: 'error', text: failed }), lost && notice({ kind: 'warning', text: words(lost).lost, onClose: close }), said && body(said));
      el.hidden = !said && !lost && !failed;
      if (held && !el.hidden) el.focus({ preventScroll: true });
      idle?.(!running());
    }
    bar?.set(job.done, job.total);
  }

  function plan() {
    clearTimeout(timer);
    if (signal.aborted || document.hidden || !running()) return;
    timer = setTimeout(() => look(signal).catch(() => {}).finally(plan), remote ? 2000 : 1500);
  }
  const change = () => { draw(); plan(); };
  events.addEventListener('change', change, { signal });
  events.addEventListener('end', () => onEnd?.(), { signal });
  document.addEventListener('visibilitychange', () => { if (!document.hidden && running()) look(signal).catch(plan); }, { signal });
  // Wer das Ergebnis gesehen hat und weitergeht, bekommt es nicht noch einmal. „Weiter“ bleibt, bis man es schließt.
  signal.addEventListener('abort', () => { clearTimeout(timer); if (['done', 'undone'].includes(job?.state) && !el.hidden) remember(); }, { once: true });
  if (job) change();
  look(signal).catch(() => {});
  return el;
}
