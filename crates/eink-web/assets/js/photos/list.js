// Übersicht: alle Fotos oder ein Album.
import { api, errorText, isAborted, query, url } from '../core/api.js';
import { can } from '../core/basis.js';
import { h, fill, announce } from '../core/dom.js';
import { date } from '../core/format.js';
import { tileGrid } from '../core/tiles.js';
import { autoLoad, button, buttonRow, emptyState, load, menu, notice, skeleton, undoBar } from '../core/ui.js';
import { chooseAlbum, createAlbum, deleteAlbum, pickPhotos, renameAlbum } from './albums.js';
import { showControl, thumb, titleOf } from './common.js';
import { launchSlideshow } from '../diashow/launch.js';
import { photoSource } from './source.js';
import { add, uploadPanel } from './upload.js';
import { bundledOffer } from './bundled.js';
import { paintTile } from './paint.js';
import { shelfTiles } from './shelf.js';
import { SHELF, takePanel } from './take.js';
import { t, tn } from '../core/sprache.js';

const STEP = 60;

export async function listView(root, ctx, albumId) {
  const onlyHidden = ctx.route.query.nur === 'ausgeblendet';
  let limit = STEP;
  let albums = [];
  let album = null;
  let photos = [];
  let total = 0;
  let missing = 0;
  // Ausgeblendete stehen nur in ihrer eigenen Ansicht. Hier zählt, wie viele fehlen.
  let away = 0;

  const fetchAll = async (signal) => {
    const [list, answer, gone] = await Promise.all([
      api.get('/api/albums', { signal }),
      api.get(`/api/photos${query({ album: albumId, hidden: String(onlyHidden), limit: Math.min(500, limit), page: 1 })}`, { signal }),
      onlyHidden ? null : api.get(`/api/photos${query({ album: albumId, hidden: 'true', limit: 1 })}`, { signal }),
    ]);
    let more = answer.photos;
    // Der Rahmen liefert höchstens 500 je Anfrage.
    for (let page = 2; more.length < Math.min(limit, answer.total); page++) {
      const next = await api.get(`/api/photos${query({ album: albumId, hidden: String(onlyHidden), limit: 500, page })}`, { signal });
      if (!next.photos.length) break;
      more = more.concat(next.photos);
    }
    return { albums: list, photos: more, total: answer.total, missing: answer.bundled_missing, away: gone ? gone.total : answer.total };
  };

  const picker = !onlyHidden && can('POST /api/photos') && photoSource({
    label: albumId ? t('Upload photos to this album') : t('Add photos'), signal: ctx.signal,
    hint: albumId ? t('New photos go straight into this album.') : t('You can select many photos at once.'), onFiles: (files) => add(files, albumId),
  });
  if (picker && ctx.route.path[0] === 'hinzufuegen') picker.classList.add('photos-bereit');
  const problemLine = h('div');
  const chips = h('nav', { class: 'photos-alben', aria: { label: t('Albums') } });
  const albumBar = h('div', { class: 'stapel' });
  const gridHost = h('div', { class: 'stapel' });
  const content = h('div', { class: 'stapel' });
  const offerHost = h('div');
  const others = !albumId && !onlyHidden && shelfTiles({ signal: ctx.signal });
  const grid = tileGrid({
    label: t('Photos'),
    tile: (p) => ({
      id: p.filename, title: titleOf(p), src: thumb(p.filename, p.rotate), alt: '', muted: p.hidden && !onlyHidden,
      meta: p.taken_at ? date(p.taken_at) : null,
      badges: p.hidden && !onlyHidden ? [{ label: t('Hidden'), icon: 'eye-off' }] : [],
    }),
    href: (p) => ctx.link('fotos', 'bild', p.filename, ...(albumId ? [{ album: albumId }] : [])),
    actions: can('POST /api/photos/bulk') ? (ids) => selectionActions(ids) : undefined,
  });

  // Nur die neueste Antwort gilt: Sonst dreht eine langsame ältere die Liste zurück.
  let latest = 0;
  let stuck = null; // eigene Fehlermeldung; andere Meldungen in problemLine lässt ein Neuladen stehen
  async function refresh() {
    const mine = ++latest;
    try {
      const data = await fetchAll(ctx.signal);
      if (mine !== latest) return;
      apply(data);
      stuck?.remove();
    } catch (error) {
      if (!isAborted(error) && mine === latest) fill(problemLine, stuck = notice({ kind: 'error', text: errorText(error), actions: button({ label: t('Try again'), onClick: refresh }) }));
    }
  }

  async function bulk(names, action, extra) {
    const answer = await api.post('/api/photos/bulk', { names, action, ...extra });
    if (answer.failed.length) fill(problemLine, notice({ kind: 'error', text: tn(answer.failed.length, '{n} photo couldn’t be changed. {message}', '{n} photos couldn’t be changed. {message}', { message: answer.failed[0].message }), onClose: () => {} }));
    grid.clearSelection();
    await refresh();
    return answer.ok;
  }

  function selectionActions(ids) {
    const chosen = photos.filter((p) => ids.includes(p.filename));
    const step = (label, icon, action, done, back, extra, kind) => button({
      label, icon, kind, small: true, busy: t('One moment'),
      onClick: async () => {
        const ok = await bulk(ids, action, extra);
        if (ok.length) undoBar({ text: done(ok.length), undo: async () => { await back(ok); await refresh(); } });
      },
    });
    return [
      chosen.some((p) => !p.hidden) && step(t('Hide|plan'), 'eye-off', 'hide', (n) => tn(n, '{n} photo hidden', '{n} photos hidden'), (ok) => api.post('/api/photos/bulk', { names: ok, action: 'show' })),
      chosen.some((p) => p.hidden) && step(t('Unhide'), 'eye', 'show', (n) => tn(n, '{n} photo shown again', '{n} photos shown again'), (ok) => api.post('/api/photos/bulk', { names: ok, action: 'hide' })),
      button({ label: t('To album'), icon: 'folder-plus', small: true, onClick: async () => {
        const result = await chooseAlbum(albums, ids);
        if (!result) return;
        grid.clearSelection();
        await refresh();
        announce(t('Added to the album {name}', { name: result.album.name }));
        undoBar({ text: t('In the album “{name}”', { name: result.album.name }), undo: result.added.length ? async () => { await api.post('/api/photos/bulk', { names: result.added, action: 'remove_album', album: result.album.id }); await refresh(); } : undefined });
      } }),
      albumId && step(t('Remove from album'), 'minus', 'remove_album', (n) => tn(n, '{n} photo removed from the album', '{n} photos removed from the album'), (ok) => api.post('/api/photos/bulk', { names: ok, action: 'add_album', album: albumId }), { album: albumId }),
      step(t('Move to trash'), 'trash-2', 'trash', (n) => tn(n, '{n} photo moved to trash', '{n} photos moved to trash'), async (ok) => { for (const name of ok) await api.post(url`/api/trash/${name}/restore`); }, undefined, 'danger'),
    ].filter(Boolean);
  }

  function chip(label, href, current, icon) {
    const el = button({ label, href, icon, small: true });
    if (current) el.setAttribute('aria-current', 'page');
    return el;
  }

  let waiting = null;
  albumBar.addEventListener('toggle', (e) => { if (e.newState !== 'closed' || !waiting) return; const draw = waiting; const focus = albumBar.contains(document.activeElement); waiting = null; draw(); if (focus) albumBar.querySelector('.menue-halter > .knopf')?.focus({ preventScroll: true }); }, { capture: true });
  function apply(data) {
    ({ albums, photos, total, away, missing } = data);
    fill(offerHost, bundledOffer({ albumId, onlyHidden, missing, allowed: can('POST /api/photos/bundled'), add: async () => {
      try {
        const { added } = await api.post('/api/photos/bundled');
        announce(tn(added, '{n} picture added', '{n} pictures added'));
        await refresh();
      } catch (error) {
        fill(problemLine, notice({ kind: 'error', text: errorText(error), onClose: () => {} }));
        problemLine.scrollIntoView({ block: 'nearest' });
      }
    } }));
    album = albums.find((a) => a.id === albumId) || null;
    if (albumId) ctx.setHeader({ title: onlyHidden ? t('{name}: hidden', { name: album?.name || t('Album') }) : album?.name || t('Album'), back: onlyHidden ? { label: album?.name || t('Album'), href: ctx.link('fotos', 'album', albumId) } : { label: t('All photos'), href: '#fotos' } });
    fill(chips,
      chip(t('All photos'), '#fotos', !albumId && !onlyHidden),
      albums.map((a) => chip(`${a.name} (${a.photos.length})`, ctx.link('fotos', 'album', a.id), a.id === albumId, 'folder')),
      can('POST /api/albums') && button({ label: t('New album'), icon: 'folder-plus', small: true, kind: 'quiet', onClick: async () => { const made = await createAlbum(); if (made) ctx.navigate(ctx.link('fotos', 'album', made.id)); } }),
      chip(!albumId && away ? t('Hidden ({away})', { away }) : t('Hidden'), '#fotos?nur=ausgeblendet', onlyHidden && !albumId, 'eye-off'),
      can('POST /api/trash/{f}/restore') && chip(t('Trash'), '#fotos/papierkorb', false, 'trash-2'));
    // Ohne „activate“ ließe sich die vorige Standardseite nicht zurückholen.
    const slides = photos.length > 0 && !onlyHidden && can('POST /api/designs/{id}/activate') && button({ label: album ? t('Show as slideshow') : t('New slideshow'), icon: 'images', onClick: () => launchSlideshow({ album: album?.id, say: (node) => { fill(problemLine, node); if (node) problemLine.scrollIntoView({ block: 'nearest' }); } }) });
    const drawBar = () => fill(albumBar, !album && slides && buttonRow(slides), album && [
      album.photos.length > 0 && can('POST /api/show_now') && showControl({ override: () => ({ show: { type: 'album', id: album.id }, until: null }), signal: ctx.signal, label: t('Show album now'), kind: 'plain' }),
      buttonRow(
        slides,
        can('POST /api/photos/bulk') && button({ label: t('Choose existing photos'), icon: 'images', onClick: async () => { if (await pickPhotos(album, ctx.signal)) await refresh(); } }),
        can('PATCH /api/albums/{id}') && menu({ label: t('Change album'), items: [
          { label: t('Rename'), icon: 'pencil', onSelect: async () => { if (await renameAlbum(album)) await refresh(); } },
          can('DELETE /api/albums/{id}') && { label: t('Delete album'), icon: 'trash-2', danger: true, onSelect: async () => { if (await deleteAlbum(album)) ctx.navigate('#fotos'); } },
        ].filter(Boolean) })),
    ]);
    // Ein fertiges Foto darf ein offenes Menü nicht unter dem Finger schließen: Die Zeile wird neu, sobald es zu ist.
    waiting = drawBar;
    if (!albumBar.querySelector('.menue:popover-open')) { waiting = null; drawBar(); }
    grid.update(photos);
    const seeHidden = away > 0 && !onlyHidden && button({ label: t('View hidden photos'), icon: 'eye-off', small: true, kind: 'quiet', href: albumId ? ctx.link('fotos', 'album', albumId, { nur: 'ausgeblendet' }) : '#fotos?nur=ausgeblendet' });
    if (!photos.length) {
      const text = onlyHidden ? ['eye', t('Nothing hidden'), t('The frame doesn’t show hidden photos. They stay saved.')]
        : seeHidden ? ['eye-off', albumId ? t('Everything here is hidden') : t('All photos are hidden'), tn(away, '{n} photo is hidden. The frame doesn’t show it on its own.', '{n} photos are hidden. The frame doesn’t show them on its own.')]
        : !picker ? ['images', albumId ? t('This album is still empty') : t('No photos yet'), t('As soon as someone sends photos, you’ll see them here.')]
        : albumId ? ['folder', t('This album is still empty'), t('Upload new photos into it or choose existing ones.')]
          : ['images', t('No photos yet'), t('Add some above. Then the frame shows your pictures.')];
      fill(gridHost, emptyState({ icon: text[0], title: text[1], text: text[2], action: seeHidden || undefined }));
    } else {
      const count = h('p', { class: 'photos-zahl' });
      const says = () => { count.textContent = tn(total, '{n} photo', '{n} photos'); };
      says();
      fill(gridHost, count, albumId && seeHidden && h('p', null, tn(away, '{n} photo hidden.', '{n} photos hidden.'), ' ', seeHidden), grid, total > photos.length && autoLoad({ signal: ctx.signal, more: async () => {
        limit += STEP * 2;
        const mine = latest;
        const data = await fetchAll(ctx.signal);
        if (mine !== latest) return true;
        ({ photos, total, away } = data);
        grid.extend(photos);
        says();
        return total > photos.length;
      } }));
    }
  }

  if (picker && ctx.route.path[0] === 'hinzufuegen') queueMicrotask(() => picker.querySelector('button').focus());
  const area = h('div');
  fill(root, h('div', { class: 'stapel photos-liste-ansicht' }, picker, can('POST /api/photos') && uploadPanel({ signal: ctx.signal, onStored: refresh }), !albumId && !onlyHidden && paintTile(), can(SHELF) && takePanel({ signal: ctx.signal, onEnd: refresh }), area));
  await load(area, fetchAll, {
    signal: ctx.signal, keep: `fotos:${albumId || ''}:${onlyHidden}`, placeholder: () => skeleton('kacheln', 8),
    render: (data) => {
      if (albumId && !data.albums.some((a) => a.id === albumId)) return emptyState({ icon: 'folder', title: t('This album doesn’t exist anymore'), action: button({ label: t('All photos'), kind: 'main', href: '#fotos' }) });
      fill(content, problemLine, chips, albumBar, others, gridHost, offerHost);
      apply(data);
      return content;
    },
  });
}
