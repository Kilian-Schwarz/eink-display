// "Was soll zu sehen sein?": Vorschläge, Seiten, Fotosammlungen, Abfolgen und Fotos als Kacheln mit Bild.
import { isAborted } from '../core/api.js';
import { can } from '../core/basis.js';
import { h, fill, icon, loadCss } from '../core/dom.js';
import { textField } from '../core/fields.js';
import { folderOf, pickGroups } from '../core/folders.js';
import { wallNow } from '../core/format.js';
import { link, navigate } from '../core/router.js';
import { frame } from '../core/status.js';
import { pageImage, templateImage } from '../core/thumbs.js';
import { tileGrid } from '../core/tiles.js';
import { autoLoad, button, buttonRow, emptyState, openDialog } from '../core/ui.js';
import * as way from '../core/way.js';
import { slideshowDialog, styles } from '../diashow/dialog.js';
import { memoriesOf } from '../diashow/erinnerungen.js';
import { mosaic } from '../diashow/mosaic.js';
import { DEFAULTS } from '../diashow/rotation.js';
import { thumb } from '../photos/common.js';
import { catalog } from '../pages/baukasten/vorlagen.js';
import { ideas } from './ideas.js';
import { ALL_PHOTOS, albumPhotos, lower, periodText, photoTitle } from './model.js';
import { albumShow } from './store.js';
import { t, tn } from '../core/sprache.js';

const FIRST_PHOTOS = 24;
const SEARCH_FROM = 12;
const loadTemplates = () => catalog().catch(() => []);

/**
 * contentPicker(data, { current, ask, now, playlists, back, onPick(show, playlist) })
 *   ask: bei Fotosammlungen nach dem Wechsel fragen;  now: es geht um "jetzt zeigen";  playlists: Abfolgen anbieten
 *   back: { slot, label, park } – "Neue Seite" führt weg und danach mit { show } für way.take(slot) hierher zurück
 */
export function contentPicker(data, { current, ask = true, now = false, playlists = true, back: wish, onPick }) {
  const back = can('POST /api/designs') ? wish : undefined; // sonst keine neuen Seiten, auch keine aus Vorlagen
  const root = h('div', { class: 'plan-wahl' });
  const results = h('div', { class: 'plan-wahl' });
  const { catalog, plan } = data;
  const shownId = frame.status?.shown?.page?.design;
  const same = (show) => !!current && JSON.stringify(current) === JSON.stringify(show);
  const photos = catalog.photos.filter((p) => !p.hidden);
  const currentList = current?.type === 'playlist' && plan.playlists.find((p) => p.id === current.id);
  const slides = currentList && currentList.items.length === 1 && currentList.items[0].type === 'album' ? { album: currentList.items[0].id, every: currentList.every_minutes, order: currentList.order === 'listed' ? 'name' : currentList.order } : current?.type === 'album' ? { album: current.id, every: 180, order: 'name' } : null;

  const askSlides = async (value, title) => {
    const made = await slideshowDialog({ title, submit: t('Use this'), value, timing: ask });
    if (!made) return;
    // Unterwegs hochgeladene Fotos und neue Alben gehören ab jetzt zum Bestand.
    Object.assign(catalog, { albums: made.albums, photos: made.photos });
    if (!ask) { onPick({ type: 'album', id: made.album }); return; }
    const { show, playlist } = albumShow(data, made);
    onPick(show, playlist);
  };
  const newPage = (template) => {
    back.park?.();
    way.begin({ slot: back.slot, label: back.label, known: catalog.designs.map((d) => d.id) });
    navigate(link('seiten', 'neu', ...(template ? [template] : [])));
  };
  const pageTile = (d) => ({
    id: d.id, title: d.name, node: pageImage({ design: d.id }),
    badges: [same({ type: 'design', id: d.id }) && { label: t('Selected'), icon: 'check' }, d.id === shownId && { label: t('On the frame now|plan') }, d.active && { label: t('Default page') }].filter(Boolean),
  });
  const grid = (label, items, tile, onOpen) => { const g = tileGrid({ label, tile, onOpen }); g.update(items); return g; };
  /** Lange Listen wachsen beim Herunterscrollen. */
  const gradually = (label, items, tile, onOpen) => { const g = tileGrid({ label, tile, onOpen }); let n = FIRST_PHOTOS; g.update(items.slice(0, n)); return [g, items.length > n && autoLoad({ more: () => { n += FIRST_PHOTOS; g.extend(items.slice(0, n)); return n < items.length; } })]; };
  const pages = (label, list) => grid(label, list, pageTile, (d) => onPick({ type: 'design', id: d.id }));
  const group = (title, ...children) => h('section', { class: 'plan-gruppe' }, h('h3', null, title), children);

  const ideaTile = (x) => ({
    id: x.key, title: x.title, meta: x.why,
    node: x.slides ? mosaic(photos) : x.show ? pageImage({ design: x.show.id }) : h('img', { src: templateImage(x.template), alt: '' }),
  });
  const takeIdea = (x) => {
    if (x.template) return newPage(x.template.id);
    if (!x.slides) return onPick(x.show);
    if (!ask) return onPick({ type: 'album', id: ALL_PHOTOS });
    const { show, playlist } = albumShow(data, { ...DEFAULTS, name: t('All photos') });
    return onPick(show, playlist);
  };
  const ideaBox = h('div');
  const drawIdeas = (list) => {
    const found = ideas(data, { today: wallNow(data.zone).date, shownId, current, now, templates: back ? list : [] });
    fill(ideaBox, found.length > 0 && group(t('Suggestions'), grid(t('Suggestions'), found, ideaTile, takeIdea)));
  };

  const albumList = [{ id: ALL_PHOTOS, name: t('All photos') }, { id: 'erinnerungen', name: t('Memories'), text: t('From the same day in earlier years') }, ...catalog.albums].map((a) => ({ ...a, list: albumPhotos(catalog, a.id) }));
  const lists = playlists ? plan.playlists.filter((p) => !(p.items.length === 1 && p.items[0].type === 'album')) : [];
  const listImage = (p) => { const [one] = p.items; return !one ? icon('repeat') : one.type === 'design' ? pageImage({ design: one.id }) : one.type === 'album' ? mosaic(albumPhotos(catalog, one.id)) : h('img', { src: thumb(one.name), alt: '' }); };

  const chosen = (a) => !!slides && (slides.album === a.id || (a.id === 'erinnerungen' && !!memoriesOf(slides.album)));
  const draw = (needle = '') => {
    const fits = (text) => text.toLowerCase().includes(needle);
    ideaBox.hidden = !!needle;
    const { top, groups } = needle ? { top: catalog.designs.filter((d) => fits(d.name) || fits(folderOf(d, catalog.folders)?.name || '')), groups: [] } : pickGroups(catalog.designs, catalog.folders, shownId);
    const albums = albumList.filter((a) => a.list.length && fits(a.name));
    const rows = lists.filter((p) => fits(p.name));
    const single = photos.filter((p) => fits(photoTitle(p)));
    fill(results,
      (top.length > 0 || groups.length > 0) && group(t('Pages'), top.length > 0 && pages(t('Pages'), top),
        groups.map((g) => {
          const inside = h('div', { class: 'aufklapper__inhalt' });
          // Bilder erst holen, wenn der Ordner aufgeht.
          const box = h('details', { class: 'aufklapper', on: { toggle: () => { if (box.open && !inside.firstChild) fill(inside, pages(g.name, g.pages)); } } },
            h('summary', null, icon('chevron-right', { size: 20 }), icon('folder', { size: 20 }), h('span', null, h('strong', null, g.name), h('small', null, tn(g.pages.length, '{n} page', '{n} pages')))), inside);
          box.open = g.pages.some((d) => same({ type: 'design', id: d.id }));
          return box;
        })),
      albums.length > 0 && group(t('Photos in turn'), grid(t('Photos in turn'), albums, (a) => ({
        id: a.id, title: a.name, meta: `${a.text || tn(a.list.length, '{n} photo', '{n} photos')}${chosen(a) && ask ? `, ${lower(periodText(slides.every))}` : ''}`, node: mosaic(a.list), badges: chosen(a) ? [{ label: t('Selected'), icon: 'check' }] : [],
      }), (a) => (ask ? askSlides({ ...(slides || {}), album: chosen(a) ? slides.album : a.id }, t('Slideshow “{name}”', { name: a.name })) : onPick({ type: 'album', id: a.id })))),
      rows.length > 0 && group(t('Sequences'), grid(t('Sequences'), rows, (p) => ({ id: p.id, title: p.name, meta: periodText(p.every_minutes), node: listImage(p), badges: same({ type: 'playlist', id: p.id }) ? [{ label: t('Selected'), icon: 'check' }] : [] }), (p) => onPick({ type: 'playlist', id: p.id }))),
      single.length > 0 && group(t('A single photo'), gradually(t('Photos'), single, (p) => ({ id: p.filename, title: photoTitle(p), src: thumb(p.filename, p.rotate), badges: same({ type: 'photo', name: p.filename }) ? [{ label: t('Selected'), icon: 'check' }] : [] }), (p) => onPick({ type: 'photo', name: p.filename }))),
      needle && !top.length && !albums.length && !rows.length && !single.length && h('p', { role: 'status' }, t('Nothing found. Check the spelling.')));
  };

  const neu = buttonRow(can('POST /api/albums') && button({ label: t('New slideshow'), icon: 'images', onClick: () => askSlides({}, t('New slideshow')) }), back && button({ label: t('New page'), icon: 'plus', onClick: () => newPage() }));
  if (!catalog.designs.length && !photos.length) {
    fill(root, emptyState({ icon: 'image-plus', title: t('Nothing to show yet'), text: t('Upload photos for a slideshow or create a page.'), action: neu }));
    return root;
  }
  const total = catalog.designs.length + catalog.albums.length + lists.length + photos.length;
  let timer;
  const search = total > SEARCH_FROM && textField({ label: t('Search'), type: 'search', onChange: (v) => { clearTimeout(timer); timer = setTimeout(() => draw(v.trim().toLowerCase()), 150); } });
  loadCss(import.meta.url, './plan.css').catch(() => {});
  styles().catch(() => {});
  drawIdeas([]);
  if (back) loadTemplates().then((list) => { if (Array.isArray(list) && list.length) drawIdeas(list); }, (error) => { if (!isAborted(error)) throw error; });
  draw();
  fill(root, ideaBox, h('section', { class: 'plan-gruppe' }, h('h3', null, t('Create new')), neu), search, results);
  return root;
}

/** Auswahl im Dialog; liefert { show, playlist } oder undefined. */
export function pickDialog(data, { title, text, ...options }) {
  return openDialog({ title, text, wide: true, body: (d) => contentPicker(data, { ...options, back: options.back && { ...options.back, park: () => { options.back.park?.(); d.close(); } }, onPick: (show, playlist) => d.close({ show, playlist }) }) }).result;
}
