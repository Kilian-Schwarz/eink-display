// "Neue Seite": zuerst Vorlagen, dann Baukasten, dann leere Seite.
import { thumb } from '../../photos/common.js';
import { can } from '../../core/basis.js';
import { api, query } from '../../core/api.js';
import { announce, fill, h, icon, setImage } from '../../core/dom.js';
import { selectField, textField } from '../../core/fields.js';
import { frame } from '../../core/status.js';
import { templateImage } from '../../core/thumbs.js';
import { autoLoad, button, load, skeleton } from '../../core/ui.js';
import { ownSection } from './eigene.js';
import { LOOKS, PURPOSES, catalog, mixed, nearest, options, preload, search } from './vorlagen.js';
import { t, tn } from '../../core/sprache.js';

const state = { purpose: '', look: '', photo: '', words: '', color: null, seen: '' }; // bleibt beim Zurückkommen stehen
const PAGE = 24;
const PHOTO = { mit: t('With photo'), ohne: t('Without photo') };

/** Bilder erst laden, wenn sie gleich zu sehen sind, und höchstens vier zugleich: Der Rahmen ist ein kleiner Rechner. */
function pictureQueue(signal) {
  const wanted = new Set(); let busy = 0;
  const next = () => {
    for (const img of wanted) {
      if (busy >= 4 || signal.aborted) return;
      wanted.delete(img); if (!img.isConnected) continue;
      busy++; const done = () => { busy--; next(); };
      img.addEventListener('load', done, { once: true }); img.addEventListener('error', done, { once: true });
      setImage(img, img.dataset.bild);
    }
  };
  const near = new IntersectionObserver((entries) => { for (const e of entries) if (e.isIntersecting) { near.unobserve(e.target); wanted.add(e.target); } else wanted.delete(e.target); next(); }, { rootMargin: '300px' });
  signal.addEventListener('abort', () => near.disconnect());
  return { add: (img) => { near.observe(img); return img; }, clear: () => { near.disconnect(); wanted.clear(); } };
}

export async function galleryView(root, ctx) {
  await ctx.loadCss(import.meta.url, './baukasten.css');
  const { ordner, suche } = ctx.route.query; const more = ordner ? [{ ordner }] : [];
  ctx.setHeader({ title: t('New page'), back: ordner ? { label: t('To the folder'), href: ctx.link('seiten', 'ordner', ordner) } : { label: t('All pages'), href: ctx.link('seiten') } });
  if (suche && !ctx.from.startsWith('#seiten/neu/')) Object.assign(state, { words: suche, purpose: '', look: '', photo: '' });
  const own = { photos: [] };
  const way = (id, symbol, title, text) => h('a', { class: 'bk-weg', href: ctx.link('seiten', 'neu', id, ...more) }, icon(symbol), h('span', null, h('strong', null, title), h('small', null, text)));
  const ways = h('div', { class: 'bk-wege' }, h('span', { class: 'bk-weg bk-weg--hier', aria: { current: 'true' } }, icon('images'), h('span', null, h('strong', null, t('Template')), h('small', null, t('Pick one and fill it in')))), way('baukasten', 'layout-dashboard', t('Page builder'), t('Choose spots and fill them')), way('leer', 'square', t('Blank page'), t('Design everything yourself')));
  const area = h('div');
  let focus = ctx.route.query.meine;
  const file = button({ label: t('Import from a file'), icon: 'upload', kind: 'quiet', onClick: async () => { const { readFromFile } = await import('../share.js'); await readFromFile({ signal: ctx.signal, open: (id) => ctx.navigate(ctx.link('seiten', id)) }); } });
  root.append(ways, ...(can('POST /api/page-file/import') ? [h('div', { class: 'bk-datei' }, file)] : []), area);
  // Eigene Fotos in den Vorschauen sind Zugabe. Fehlen sie, bleibt das Beispielfoto.
  const photos = api.get(`/api/photos${query({ limit: 12 })}`, { signal: ctx.signal }).then((a) => { own.photos = (a.photos || []).filter((p) => !p.hidden); }, () => {});
  await load(area, catalog, {
    signal: ctx.signal, placeholder: () => skeleton('kacheln', 8),
    render: (list) => {
      const colorFrame = frame.status?.panel?.mode === 'color6'; state.color ??= colorFrame;
      let shown = PAGE; const all = mixed(list); const queue = pictureQueue(ctx.signal);
      const grid = h('ul', { class: 'kacheln bk-vorlagen', aria: { label: t('Templates') } }); const none = h('div'); const sum = h('p', { class: 'bk-anzahl' });
      const picture = (src) => src.replace(/(-farbe)?\.webp$/, state.color ? '-farbe.webp' : '.webp');
      const tile = (tpl, n) => {
        const img = queue.add(h('img', { alt: '', width: 400, height: 240, decoding: 'async', data: { bild: picture(templateImage(tpl)) } }));
        const mine = own.photos.length ? (tpl.photos || []).map(([x, y, w, k], i) => { const p = own.photos[(n + i) % own.photos.length]; return queue.add(h('img', { class: 'bk-eigenes', alt: '', data: { bild: thumb(p.filename, p.rotate) }, style: { '--x': `${x / 8}%`, '--y': `${y / 4.8}%`, '--w': `${w / 8}%`, '--h': `${k / 4.8}%` } })); }) : [];
        return h('li', { class: 'kachel' }, h('a', { class: 'kachel__knopf', href: ctx.link('seiten', 'neu', tpl.id, ...more), data: { vorlage: tpl.id }, on: { pointerdown: () => preload(tpl.id), click: () => { state.seen = tpl.id; } } }, h('span', { class: 'kachel__bild', data: { farbe: state.color ? 'ja' : 'nein' } }, img, mine), h('span', { class: 'kachel__titel' }, tpl.name), h('span', { class: 'kachel__zusatz' }, tpl.about)));
      };
      const quoted = (name) => t('“{name}”', { name });
      const NAMES = { words: () => quoted(state.words.trim()), purpose: () => quoted(PURPOSES[state.purpose]), look: () => quoted(LOOKS[state.look]), photo: () => quoted(PHOTO[state.photo]) };
      const clear = (keys) => { for (const k of keys) state[k] = ''; if (keys.includes('words')) find.value = ''; again(); };
      let hits = [];
      const rest = autoLoad({ signal: ctx.signal, more: () => {
        const at = shown;
        if (at < hits.length) { shown += PAGE; grid.append(...hits.slice(at, shown).map((tpl, i) => tile(tpl, at + i))); }
        return shown < hits.length;
      } });
      const draw = () => {
        hits = search(all, state); queue.clear();
        fill(grid, hits.slice(0, shown).map(tile)); grid.hidden = !hits.length;
        rest.reset();
        const near = hits.length ? [] : nearest(all, state);
        fill(none, !hits.length && h('div', { class: 'bk-nichts' }, h('p', null, t('No template matches this.'), near.length ? t(' Leave one choice out:') : t(' In the page builder you can put one together yourself.')),
          h('div', { class: 'knopfreihe' }, near.map(({ key, count }) => button({ label: t('Without {name}: {count}', { name: NAMES[key](), count: tn(count, '{n} template', '{n} templates') }), small: true, onClick: () => clear([key]) })), button({ label: t('Show all templates'), small: true, onClick: () => clear(['words', 'purpose', 'look', 'photo']) }))));
        fill(sum, tn(hits.length, '{n} template', '{n} templates'));
        return hits.length;
      };
      /** Nur die Bilder tauschen: Kacheln, Fokus und Rollstand bleiben. */
      const recolor = () => { for (const box of grid.querySelectorAll('.kachel__bild')) { box.dataset.farbe = state.color ? 'ja' : 'nein'; const img = box.querySelector('img:not(.bk-eigenes)'); img.dataset.bild = picture(img.dataset.bild); queue.add(img); } };
      const chips = h('div', { class: 'bk-zwecke', role: 'group', aria: { label: t('Topic') } }); const picks = h('div', { class: 'bk-filter' });
      const pick = (label, key, every, names) => { const wide = options(all, state, key, names); return selectField({ label, value: state[key], options: [{ value: '', label: every }, ...wide.filter((o) => o.count || o.id === state[key]).map((o) => ({ value: o.id, label: `${o.label} (${o.count})` }))], onChange: (v) => { state[key] = v; again(key); } }); };
      const drawFilters = () => {
        const at = chips.scrollLeft;
        fill(chips, [{ id: '', label: t('All topics') }, ...options(all, state, 'purpose', PURPOSES).filter((c) => c.count || c.id === state.purpose)].map((c) => h('button', { class: 'knopf knopf--klein', type: 'button', data: { zweck: c.id }, aria: { pressed: c.id === state.purpose }, on: { click: () => { state.purpose = c.id; again(); chips.querySelector(`[data-zweck="${c.id}"]`)?.focus({ preventScroll: true }); } } }, c.id ? `${c.label} (${c.count})` : c.label)));
        chips.scrollLeft = at;
        fill(picks, pick(t('Style'), 'look', t('All styles'), LOOKS), pick(t('Photos'), 'photo', t('Any|photo filter'), PHOTO));
      };
      const again = (key) => { shown = PAGE; if (mine.words !== state.words) mine.draw({ words: mine.words = state.words }); drawFilters(); if (key) picks.children[key === 'look' ? 0 : 1].querySelector('select').focus({ preventScroll: true }); announce(tn(draw(), '{n} template', '{n} templates')); };
      const find = textField({ label: t('Search templates'), type: 'search', value: state.words, onChange: (v) => { state.words = v; again(); } });
      const look = h('div', { class: 'bk-ansicht', role: 'group', aria: { label: t('Show pictures in') } }, [[false, t('Black and white')], [true, t('Color')]].map(([on, label]) => h('button', { class: 'knopf knopf--klein', type: 'button', aria: { pressed: state.color === on }, on: { click: (e) => { state.color = on; for (const b of e.currentTarget.parentNode.children) b.setAttribute('aria-pressed', String(b === e.currentTarget)); recolor(); mine.draw({ color: on }); } } }, label)));
      const mine = Object.assign(ownSection(ctx, { more, color: state.color, words: state.words, focus }), { words: state.words }); focus = null;
      // Nach einem Blick in eine Vorlage geht es an derselben Stelle weiter.
      const back = state.seen && ctx.from.startsWith(`#seiten/neu/${state.seen}`) ? search(all, state).findIndex((tpl) => tpl.id === state.seen) : -1;
      if (back >= PAGE) shown = Math.ceil((back + 1) / PAGE) * PAGE;
      if (back >= 0) requestAnimationFrame(() => requestAnimationFrame(() => { const a = grid.querySelector(`[data-vorlage="${CSS.escape(state.seen)}"]`); a?.scrollIntoView({ block: 'center' }); a?.focus({ preventScroll: true }); }));
      drawFilters(); draw(); photos.then(() => { if (own.photos.length && !ctx.signal.aborted) draw(); });
      return h('div', { class: 'stapel' }, h('div', { class: 'bk-suche' }, find, picks), mine.el, h('h2', { class: 'bk-alle' }, t('Included templates')), chips, h('div', { class: 'bk-kopfzeile' }, sum, look), grid, rest, none);
    },
  });
}
