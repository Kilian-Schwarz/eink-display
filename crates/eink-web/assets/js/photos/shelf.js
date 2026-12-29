// Fotos eines verbundenen Rahmens: #fotos/rahmen/<id>. Ansehen, antippen, übernehmen; drüben ändert sich nichts.
import { api, errorText, isAborted, url } from '../core/api.js';
import { can, mayChange } from '../core/basis.js';
import { announce, fill, h, icon } from '../core/dom.js';
import { date } from '../core/format.js';
import { autoLoad, button, emptyState, load, notice, skeleton } from '../core/ui.js';
import { t, tn } from '../core/sprache.js';
import { codeOf, keepChosen, merge, MOST, nextPack, pickAll, trouble } from './shelf-model.js';
import { gapText, peerText, running, SHELF, start, takePanel } from './take.js';

export const quoted = (name) => t('“{name}”', { name });
/** Fotos und Seiten: gleiche Ansicht, eigene Worte. */
const KINDS = {
  photos: {
    title: (who) => t('Photos from {name}', who), unnamed: t('Photos from another frame'), href: '#fotos', back: t('All photos'), icon: 'image', list: t('Photos'), off: t('Doesn’t show its photos'),
    guest: t('Only members of the household can copy photos.'), hint: t('Tap the photos you want to have here.'), copy: (n) => tn(n, 'Copy {n} photo', 'Copy {n} photos'), empty: (who) => t('No photos on {name} yet', who),
    room: (n) => tn(n, 'There is only room for about {n} more photo here.', 'There is only room for about {n} more photos here.'), label: (p) => p.title || t('Photo from {date}', { date: date(p.added) }),
  },
  pages: {
    title: (who) => t('Pages from {name}', who), unnamed: t('Pages from another frame'), href: '#seiten', back: t('All pages'), icon: 'layout-dashboard', list: t('Pages'), off: t('Doesn’t show its pages'),
    guest: t('Only members of the household can copy pages.'), hint: t('Tap the pages you want to have here.'), copy: (n) => tn(n, 'Copy {n} page', 'Copy {n} pages'), empty: (who) => t('No pages on {name} yet', who),
    room: (n) => tn(n, 'There is only room for about {n} more page here.', 'There is only room for about {n} more pages here.'), label: (p) => p.title || t('Page'),
  },
};
KINDS.plan = { title: (who) => t('Schedule of {name}', who), unnamed: t('Schedule of another frame'), href: '#plan', back: t('My schedule'), icon: 'calendar-days', off: t('Doesn’t show its schedule'), guest: t('Only members of the household can copy entries.') };
const titleFor = (name, kind) => (name ? kind.title({ name: quoted(name) }) : kind.unnamed);
let own = null; // Display dieses Rahmens
let peers = []; // vom letzten Mal, damit die Kacheln beim Zurückkommen nicht nachrutschen
const pictures = new Map(); // Vorschaubilder für den nächsten Besuch
const GONE = ['unreachable', 'needs_update', 'closed', 'not_found', 'not_trusted'];
const canLook = () => can(SHELF);

/** Eine Kachel je verbundenem Rahmen, in der Übersicht aller Fotos. Ohne solchen Rahmen bleibt alles leer. */
export function shelfTiles({ signal, what = 'photos' }) {
  const kind = KINDS[what];
  const el = h('nav', { class: 'photos-fremde', aria: { label: t('Other frames') }, hidden: true });
  const draw = () => {
    el.hidden = !peers.length;
    fill(el, peers.map((p) => {
      const off = p.state === 'unreachable' ? t('Can’t be reached right now') : p.shelf === 'needs_update' ? t('Needs an update') : p.shelf === 'closed' ? kind.off : '';
      return h('a', { class: `photos-fremd${off ? ' photos-fremd--aus' : ''}`, href: `${kind.href}/rahmen/${encodeURIComponent(p.card.id)}` },
        h('span', { class: 'photos-fremd__rahmen' }, icon(kind.icon, { size: 26 })),
        h('span', null, h('strong', null, titleFor(p.card.name, kind)), off && h('small', null, off)), icon('chevron-right', { size: 20 }));
    }));
  };
  if (!canLook()) return el;
  draw();
  api.get('/api/frames', { signal }).then((answer) => {
    own = answer.me?.panel || own;
    // Bei „Alles gleich“ stünde alles doppelt da; getrennte Rahmen zeigen nichts mehr.
    peers = answer.peers.filter((p) => p.state !== 'unknown' && ((p.mode || 'all') !== 'all' || p.apart));
    draw();
  }).catch(() => { /* Die eigenen Fotos gehen vor; die Kacheln kommen beim nächsten Öffnen. */ });
  return el;
}

/** Holt Vorschaubilder in Paketen nacheinander, nur für das, was gerade zu sehen ist. onLost(code): Der andere Rahmen gibt nichts mehr her. */
function pictureLoader(id, what, signal, onLost) {
  const visible = new Set();
  const tries = new Map();
  const cells = new Map();
  let busy = false;
  let halted = false;
  const seen = new IntersectionObserver((entries) => {
    for (const e of entries) { const { id: name } = e.target.dataset; if (e.isIntersecting) visible.add(name); else visible.delete(name); }
    run();
  }, { rootMargin: '300px' });
  const put = (name, src) => { cells.get(name)?.querySelector('.kachel__bild').replaceChildren(h('img', { src, alt: '', decoding: 'async' })); };
  async function run() {
    if (busy || halted) return;
    busy = true;
    for (let names = nextPack(visible, tries); names.length && !signal.aborted; names = nextPack(visible, tries)) {
      // Beim zweiten Mal etwas warten: Vielleicht rechnet der andere Rahmen die Vorschau noch.
      if (names.every((n) => tries.has(n))) await new Promise((r) => { setTimeout(r, 2000); });
      names.forEach((n) => tries.set(n, (tries.get(n) || 0) + 1));
      try {
        const { images } = await api.get(`${url`/api/frames/${id}/shelf/${what}/images`}?ids=${encodeURIComponent(JSON.stringify(names))}`, { signal, timeout: 60000 });
        for (const { id: name, src } of images) {
          put(name, src); visible.delete(name); seen.unobserve(cells.get(name) || document.body);
          pictures.set(`${id}/${name}`, src);
          if (pictures.size > 400) pictures.delete(pictures.keys().next().value);
        }
      } catch (error) {
        if (isAborted(error)) break;
        if (GONE.includes(codeOf(error))) { halted = true; onLost(codeOf(error)); break; }
      }
    }
    busy = false;
  }
  signal.addEventListener('abort', () => seen.disconnect(), { once: true });
  const add = (name, cell) => {
    cells.set(name, cell);
    const src = pictures.get(`${id}/${name}`);
    if (src) put(name, src); else seen.observe(cell);
  };
  return { add, again: () => { halted = false; tries.clear(); run(); } };
}

export async function shelfView(root, ctx, id, what = 'photos') {
  const kind = KINDS[what];
  const { signal } = ctx;
  let name = peers.find((p) => p.card.id === id)?.card.name || '';
  const head = () => ctx.setHeader({ title: titleFor(name, kind), back: { label: kind.back, href: kind.href } });
  head();
  if (!canLook()) {
    fill(root, mayChange() ? emptyState({ icon: kind.icon, title: t('This frame needs an update'), action: button({ label: t('Go to update'), href: '#geraet/update' }) })
      : emptyState({ icon: kind.icon, title: t('You can only look at this frame'), text: kind.guest }));
    return;
  }

  let theirs = null;
  const panels = () => { theirs = peers.find((p) => p.card.id === id)?.card.panel || null; };
  panels();
  let photos = [];
  let chosen = new Set();
  let answer = null; // letzte Seite der Liste: total, pages, room
  let page = 0;
  let hint = '';
  let error = '';
  let albums = [];
  let album = null; // gewähltes Album des anderen
  const cells = new Map();
  const away = h('div'); // Abriss, während die Liste schon da ist
  const picture = pictureLoader(id, what, signal, (code) => {
    const text = peerText(code, name, what);
    fill(away, notice({ kind: 'warning', text, actions: button({ label: t('Try again'), icon: 'refresh-cw', busy: t('One moment'), onClick: async () => { fill(away); await again(); picture.again(); } }) }));
    announce(text);
  });
  const fetchPage = (n, s = signal) => api.get(`${url`/api/frames/${id}/shelf/${what}`}?page=${n}${album ? `&album=${encodeURIComponent(album.id)}` : ''}`, { signal: s, timeout: 60000 });
  /** Farbige Seiten auf einem Schwarz-Weiß-Display. */
  const gray = () => what === 'pages' && own && own.mode !== 'color6' && theirs?.mode === 'color6';
  const complete = () => page + 1 >= answer.pages;

  const list = h('ul', { class: 'kacheln kacheln--quer', aria: { label: kind.list } });
  const lead = h('div', { class: 'photos-fremdkopf' });
  const chips = h('nav', { class: 'photos-alben', aria: { label: t('Albums of {name}', { name: quoted(name) }) }, hidden: true });
  function showAlbums(old) {
    const chip = (a) => {
      const el = button({ label: a ? `${a.title || t('Album')} (${a.count})` : t('All photos'), icon: a && 'folder', small: true, onClick: () => {
        if (album?.id === a?.id) return undefined;
        album = a; loading = null; chosen = new Set(); hint = ''; error = ''; cells.clear(); fill(list); showAlbums(old);
        chips.querySelector('[aria-pressed="true"]')?.focus({ preventScroll: true });
        return fetchAndDraw();
      } });
      el.setAttribute('aria-pressed', String(album?.id === a?.id));
      return el;
    };
    chips.hidden = !albums.length && !old;
    fill(chips, old ? h('p', { class: 'feld__hinweis' }, t('You’ll see its albums once {name} has been updated.', { name: quoted(name) })) : albums.length > 0 && [chip(null), ...albums.map(chip)]);
  }
  async function loadAlbums() {
    try {
      const all = [];
      for (let n = 0; n < 5; n++) { const a = await api.get(`${url`/api/frames/${id}/shelf/albums`}?page=${n}`, { signal, timeout: 60000 }); all.push(...a.list); if (n + 1 >= a.pages) break; }
      albums = all; showAlbums(false);
    } catch (e) { if (!isAborted(e) && ['needs_update', 'invalid'].includes(codeOf(e))) showAlbums(codeOf(e) === 'needs_update'); }
  }
  async function takeAlbum() {
    try { await start(id, [album.id], 'albums'); showBar(); panel.focus({ preventScroll: true }); } catch (e) {
      if (isAborted(e) || signal.aborted) return;
      const text = peerText(codeOf(e), name, 'albums') || errorText(e);
      fill(away, notice({ kind: 'error', text })); announce(text);
    }
  }
  const bar = h('div', { class: 'photos-uebernehmen', role: 'region', aria: { label: t('Selection') }, hidden: true });
  const panel = takePanel({ signal, onEnd: () => { again(); }, idle: () => showBar() });
  const foot = h('div', { class: 'photos-fuss' }, away, panel, bar);

  const HINTS = {
    most: () => t('At most {n} at once.', { n: MOST }),
    room: (n) => (n ? kind.room(n) : peerText('no_space')),
  };

  function cell(p) {
    const label = kind.label(p);
    const more = what === 'pages' && [p.template && t('Template'), p.height > p.width && t('Upright: with free space at the sides here.'), gapText(p.gaps)].filter(Boolean).join(' · ');
    const press = h('button', { class: 'kachel__knopf', type: 'button', on: { click: () => tap(p.id) } },
      h('span', { class: 'kachel__bild' }, h('span', { class: 'kachel__fehlt' }, icon(kind.icon))),
      h('span', { class: p.title ? 'kachel__titel' : 'nur-vorlesen' }, label), more && h('span', { class: 'kachel__zusatz' }, more),
      h('span', { class: 'marke photos-schonhier' }, icon('check', { size: 16 }), t('Already here')),
      h('span', { class: 'photos-haken', aria: { hidden: 'true' } }, icon('check', { size: 20 })));
    return h('li', { class: 'kachel', data: { id: p.id } }, press);
  }
  function mark(p) {
    const li = cells.get(p.id);
    const press = li.firstElementChild;
    li.classList.toggle('photos-hier', p.here);
    li.classList.toggle('kachel--gewaehlt', chosen.has(p.id));
    if (p.here) { press.setAttribute('aria-disabled', 'true'); press.removeAttribute('aria-pressed'); } else { press.removeAttribute('aria-disabled'); press.setAttribute('aria-pressed', String(chosen.has(p.id))); }
  }
  function showList() {
    for (const p of photos) {
      if (!cells.has(p.id)) { const li = cell(p); cells.set(p.id, li); list.append(li); picture.add(p.id, li); }
      mark(p);
    }
    const names = new Set(photos.map((p) => p.id));
    for (const [key, li] of cells) if (!names.has(key)) { li.remove(); cells.delete(key); }
    const open = photos.some((p) => !p.here) || !complete();
    fill(lead, h('p', null, open ? [kind.hint, gray() && t('Colors turn into shades of gray here.')].filter(Boolean).join(' ') : t('All of them are already here.')),
      album && (complete() && photos.reduce((n, p) => n + (p.here ? 0 : p.size), 0) > answer.room ? h('p', { class: 'photos-ganz' }, t('There is not enough room here for the whole album.')) : button({ label: t('Copy album'), icon: 'folder', kind: 'main', busy: t('One moment'), onClick: takeAlbum })),
      !album && open && answer.total > 1 && button({ label: t('Select all'), small: true, busy: t('One moment'), onClick: all }));
    showBar();
  }

  function showBar() {
    const n = chosen.size;
    bar.hidden = !n || running();
    if (bar.hidden) { fill(bar); return; }
    const held = bar.contains(document.activeElement);
    const bad = trouble(photos, chosen, answer.room);
    const say = error ? notice({ kind: 'error', text: error }) : bad ? notice({ kind: 'warning', text: HINTS[bad.why](bad.fits) }) : hint && h('p', { class: 'feld__hinweis' }, hint);
    fill(bar, say,
      button({ label: kind.copy(n), kind: 'main', busy: t('One moment'), onClick: () => take(bad) }),
      button({ label: t('Clear selection'), kind: 'quiet', onClick: () => { chosen.clear(); hint = ''; error = ''; photos.forEach(mark); showBar(); list.querySelector('button')?.focus({ preventScroll: true }); } }));
    if (held) bar.querySelector('button')?.focus({ preventScroll: true });
  }

  function tap(key) {
    const p = photos.find((x) => x.id === key);
    if (!p) return;
    if (p.here) { announce(t('Already here')); return; }
    if (chosen.has(key)) chosen.delete(key); else chosen.add(key);
    hint = ''; error = '';
    mark(p); showBar();
    const bad = trouble(photos, chosen, answer.room);
    announce([t('{n} selected', { n: chosen.size }), bad && HINTS[bad.why](bad.fits)].filter(Boolean).join('. '));
  }

  async function all() {
    // Weiter hinten kann noch Fehlendes liegen: so lange nachladen, bis ein Auftrag voll ist.
    const from = album;
    while (from === album && !complete() && photos.filter((p) => !p.here).length < MOST) await more();
    if (from !== album) return;
    const { ids, why } = pickAll(photos, answer.room, complete());
    chosen = new Set(ids);
    hint = why ? HINTS[why](ids.length) : ''; error = '';
    photos.forEach(mark); showBar();
    announce([t('{n} selected', { n: ids.length }), hint].filter(Boolean).join('. '));
    if (!ids.length && why) fill(lead, notice({ kind: 'warning', text: hint }));
  }

  async function take(bad) {
    if (bad) { announce(HINTS[bad.why](bad.fits)); return; }
    error = '';
    const ids = photos.filter((p) => chosen.has(p.id)).map((p) => p.id);
    try {
      await start(id, ids, what);
      for (const key of ids) chosen.delete(key); // inzwischen Angetipptes bleibt
      hint = '';
      photos.forEach(mark); showBar();
      panel.focus({ preventScroll: true });
    } catch (e) {
      if (isAborted(e) || signal.aborted) return;
      error = peerText(codeOf(e), name, what) || errorText(e);
      showBar(); announce(error);
    }
  }

  let loading = null;
  /** Nächste Seite; gleichzeitig verlangt, lädt sie nur einmal. */
  const more = () => {
    if (loading) return loading;
    const job = loading = next();
    const free = () => { if (loading === job) loading = null; };
    job.then(free, free);
    return job;
  };
  async function next() {
    if (complete()) return false;
    const from = album;
    const got = await fetchPage(page + 1);
    if (from !== album) return false; // inzwischen ein anderes Album gewählt
    answer = got; page = got.page;
    photos = merge(photos, got.list);
    showList();
    return !complete();
  }

  /** Nach dem Übernehmen: Was ist jetzt hier? Scheitert das, bleibt die Liste stehen. */
  async function again() {
    const from = album;
    try {
      let fresh = [];
      let last;
      for (let n = 0; n <= page; n++) { last = await fetchPage(n); fresh = merge(fresh, last.list); if (n + 1 >= last.pages) break; }
      if (signal.aborted || from !== album) return;
      answer = last; page = last.page; photos = fresh;
      chosen = keepChosen(photos, chosen);
      showList();
    } catch { /* gilt weiter wie gezeigt */ }
  }

  const area = h('div');
  const retry = () => fetchAndDraw();
  /** Ein Satz je Zustand, dazu höchstens ein Knopf. */
  function closedState(code) {
    const text = { closed: t('You can allow it there under Settings, More frames.'), needs_update: t('Open it and start the update there.') }[code];
    const action = code === 'unreachable' ? button({ label: t('Try again'), icon: 'refresh-cw', kind: 'main', onClick: retry })
      : ['not_found', 'not_trusted'].includes(code) ? button({ label: t('Go to “More frames”'), href: '#geraet/rahmen' }) : null;
    return emptyState({ icon: code === 'unreachable' ? 'wifi-off' : kind.icon, title: peerText(code, name, what).replace(/\.$/, ''), text, action });
  }
  const fetchAndDraw = () => load(area, async (s) => {
    // Direkt über einen Link hierher: Für den Satz zum Display fehlt noch, was der andere hat.
    if (what === 'pages' && !theirs) await api.get('/api/frames', { signal: s }).then((x) => { peers = peers.length ? peers : x.peers.filter((p) => p.state !== 'unknown'); own = x.me?.panel || own; panels(); }, () => {});
    try { return await fetchPage(0, s); } catch (e) {
      const code = codeOf(e);
      if (!GONE.includes(code)) throw e;
      if (!name) name = await api.get('/api/frames', { signal: s }).then((x) => x.peers.find((p) => p.card.id === id)?.card.name || '', () => '');
      return { code };
    }
  }, {
    signal, placeholder: () => skeleton('kacheln', 8),
    render: (data) => {
      if (data.name) name = data.name;
      head();
      if (data.code) return closedState(data.code);
      answer = data; page = data.page; photos = merge([], data.list);
      if (!data.total) return emptyState({ icon: what === 'pages' ? kind.icon : 'images', title: kind.empty({ name: quoted(name) }) });
      showList();
      if (what === 'photos' && !albums.length && !chips.childNodes.length) loadAlbums();
      return h('div', { class: 'stapel' }, lead, list, !complete() && autoLoad({ signal, more }));
    },
  });

  fill(root, h('div', { class: 'photos-regal' }, chips, area, foot));
  await fetchAndDraw();
}
