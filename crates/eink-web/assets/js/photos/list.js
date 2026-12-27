// Übersicht: alle Fotos oder ein Album.
import { api, errorText, isAborted, query, url } from '../core/api.js';
import { can } from '../core/basis.js';
import { h, fill, announce } from '../core/dom.js';
import { date, plural } from '../core/format.js';
import { tileGrid } from '../core/tiles.js';
import { autoLoad, button, buttonRow, emptyState, load, menu, notice, skeleton, undoBar } from '../core/ui.js';
import { chooseAlbum, createAlbum, deleteAlbum, pickPhotos, renameAlbum } from './albums.js';
import { showControl, thumb, titleOf } from './common.js';
import { launchSlideshow } from '../diashow/launch.js';
import { photoSource } from './source.js';
import { add, uploadPanel } from './upload.js';
import { bundledOffer } from './bundled.js';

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
    label: albumId ? 'Fotos in dieses Album laden' : 'Fotos hinzufügen', signal: ctx.signal,
    hint: albumId ? 'Neue Fotos kommen gleich in dieses Album.' : 'Du kannst viele Fotos auf einmal auswählen.', onFiles: (files) => add(files, albumId),
  });
  if (picker && ctx.route.path[0] === 'hinzufuegen') picker.classList.add('photos-bereit');
  const problemLine = h('div');
  const chips = h('nav', { class: 'photos-alben', aria: { label: 'Alben' } });
  const albumBar = h('div', { class: 'stapel' });
  const gridHost = h('div', { class: 'stapel' });
  const content = h('div', { class: 'stapel' });
  const offerHost = h('div');
  const grid = tileGrid({
    label: 'Fotos',
    tile: (p) => ({
      id: p.filename, title: titleOf(p), src: thumb(p.filename, p.rotate), alt: '', muted: p.hidden && !onlyHidden,
      meta: p.taken_at ? date(p.taken_at) : null,
      badges: p.hidden && !onlyHidden ? [{ label: 'Ausgeblendet', icon: 'eye-off' }] : [],
    }),
    href: (p) => ctx.link('fotos', 'bild', p.filename, ...(albumId ? [{ album: albumId }] : [])),
    actions: can('POST /api/photos/bulk') ? (ids) => selectionActions(ids) : undefined,
  });

  async function refresh() {
    try {
      apply(await fetchAll(ctx.signal));
      fill(problemLine);
    } catch (error) {
      if (!isAborted(error)) fill(problemLine, notice({ kind: 'error', text: errorText(error), actions: button({ label: 'Erneut versuchen', onClick: refresh }) }));
    }
  }

  async function bulk(names, action, extra) {
    const answer = await api.post('/api/photos/bulk', { names, action, ...extra });
    if (answer.failed.length) fill(problemLine, notice({ kind: 'error', text: `${plural(answer.failed.length, 'Foto', 'Fotos')} konnten nicht geändert werden. ${answer.failed[0].message}`, onClose: () => {} }));
    grid.clearSelection();
    await refresh();
    return answer.ok;
  }

  function selectionActions(ids) {
    const chosen = photos.filter((p) => ids.includes(p.filename));
    const step = (label, icon, action, done, back, extra, kind) => button({
      label, icon, kind, small: true, busy: 'Einen Moment',
      onClick: async () => {
        const ok = await bulk(ids, action, extra);
        if (ok.length) undoBar({ text: done(ok.length), undo: async () => { await back(ok); await refresh(); } });
      },
    });
    const many = (n) => plural(n, 'Foto', 'Fotos');
    return [
      chosen.some((p) => !p.hidden) && step('Ausblenden', 'eye-off', 'hide', (n) => `${many(n)} ausgeblendet`, (ok) => api.post('/api/photos/bulk', { names: ok, action: 'show' })),
      chosen.some((p) => p.hidden) && step('Einblenden', 'eye', 'show', (n) => `${many(n)} wieder eingeblendet`, (ok) => api.post('/api/photos/bulk', { names: ok, action: 'hide' })),
      button({ label: 'Ins Album', icon: 'folder-plus', small: true, onClick: async () => {
        const result = await chooseAlbum(albums, ids);
        if (!result) return;
        grid.clearSelection();
        await refresh();
        announce(`In das Album ${result.album.name} gelegt`);
        undoBar({ text: `Im Album „${result.album.name}“`, undo: result.added.length ? async () => { await api.post('/api/photos/bulk', { names: result.added, action: 'remove_album', album: result.album.id }); await refresh(); } : undefined });
      } }),
      albumId && step('Aus Album nehmen', 'minus', 'remove_album', (n) => `${many(n)} aus dem Album genommen`, (ok) => api.post('/api/photos/bulk', { names: ok, action: 'add_album', album: albumId }), { album: albumId }),
      step('In den Papierkorb', 'trash-2', 'trash', (n) => `${many(n)} in den Papierkorb gelegt`, async (ok) => { for (const name of ok) await api.post(url`/api/trash/${name}/restore`); }, undefined, 'danger'),
    ].filter(Boolean);
  }

  function chip(label, href, current, icon) {
    const el = button({ label, href, icon, small: true });
    if (current) el.setAttribute('aria-current', 'page');
    return el;
  }

  function apply(data) {
    ({ albums, photos, total, away, missing } = data);
    fill(offerHost, bundledOffer({ albumId, onlyHidden, missing, allowed: can('POST /api/photos/bundled'), add: async () => {
      try {
        const { added } = await api.post('/api/photos/bundled');
        announce(`${plural(added, 'Bild', 'Bilder')} hinzugefügt`);
        await refresh();
      } catch (error) {
        fill(problemLine, notice({ kind: 'error', text: errorText(error), onClose: () => {} }));
        problemLine.scrollIntoView({ block: 'nearest' });
      }
    } }));
    album = albums.find((a) => a.id === albumId) || null;
    if (albumId) ctx.setHeader({ title: onlyHidden ? `${album?.name || 'Album'}: ausgeblendet` : album?.name || 'Album', back: onlyHidden ? { label: album?.name || 'Album', href: ctx.link('fotos', 'album', albumId) } : { label: 'Alle Fotos', href: '#fotos' } });
    fill(chips,
      chip('Alle Fotos', '#fotos', !albumId && !onlyHidden),
      albums.map((a) => chip(`${a.name} (${a.photos.length})`, ctx.link('fotos', 'album', a.id), a.id === albumId, 'folder')),
      can('POST /api/albums') && button({ label: 'Neues Album', icon: 'folder-plus', small: true, kind: 'quiet', onClick: async () => { const made = await createAlbum(); if (made) ctx.navigate(ctx.link('fotos', 'album', made.id)); } }),
      chip(!albumId && away ? `Ausgeblendet (${away})` : 'Ausgeblendet', '#fotos?nur=ausgeblendet', onlyHidden && !albumId, 'eye-off'),
      can('POST /api/trash/{f}/restore') && chip('Papierkorb', '#fotos/papierkorb', false, 'trash-2'));
    // Ohne „activate“ ließe sich die vorige Standardseite nicht zurückholen.
    const slides = photos.length > 0 && !onlyHidden && can('POST /api/designs/{id}/activate') && button({ label: album ? 'Als Diashow zeigen' : 'Neue Diashow', icon: 'images', onClick: () => launchSlideshow({ album: album?.id, say: (node) => { fill(problemLine, node); if (node) problemLine.scrollIntoView({ block: 'nearest' }); } }) });
    fill(albumBar, !album && slides && buttonRow(slides), album && [
      album.photos.length > 0 && can('POST /api/show_now') && showControl({ override: () => ({ show: { type: 'album', id: album.id }, until: null }), signal: ctx.signal, label: 'Album jetzt anzeigen', kind: 'plain' }),
      buttonRow(
        slides,
        can('POST /api/photos/bulk') && button({ label: 'Vorhandene Fotos wählen', icon: 'images', onClick: async () => { if (await pickPhotos(album, ctx.signal)) await refresh(); } }),
        can('PATCH /api/albums/{id}') && menu({ label: 'Album ändern', items: [
          { label: 'Umbenennen', icon: 'pencil', onSelect: async () => { if (await renameAlbum(album)) await refresh(); } },
          can('DELETE /api/albums/{id}') && { label: 'Album löschen', icon: 'trash-2', danger: true, onSelect: async () => { if (await deleteAlbum(album)) ctx.navigate('#fotos'); } },
        ].filter(Boolean) })),
    ]);
    grid.update(photos);
    const seeHidden = away > 0 && !onlyHidden && button({ label: 'Ausgeblendete ansehen', icon: 'eye-off', small: true, kind: 'quiet', href: albumId ? ctx.link('fotos', 'album', albumId, { nur: 'ausgeblendet' }) : '#fotos?nur=ausgeblendet' });
    if (!photos.length) {
      const text = onlyHidden ? ['eye', 'Nichts ausgeblendet', 'Ausgeblendete Fotos zeigt der Rahmen nicht. Sie bleiben gespeichert.']
        : seeHidden ? ['eye-off', albumId ? 'Hier ist alles ausgeblendet' : 'Alle Fotos sind ausgeblendet', `${plural(away, 'Foto ist', 'Fotos sind')} ausgeblendet. Der Rahmen zeigt sie nicht von selbst.`]
        : !picker ? ['images', albumId ? 'Dieses Album ist noch leer' : 'Noch keine Fotos', 'Sobald jemand Fotos schickt, siehst du sie hier.']
        : albumId ? ['folder', 'Dieses Album ist noch leer', 'Lade neue Fotos hinein oder wähle vorhandene aus.']
          : ['images', 'Noch keine Fotos', 'Füge oben welche hinzu. Danach zeigt der Rahmen deine Bilder.'];
      fill(gridHost, emptyState({ icon: text[0], title: text[1], text: text[2], action: seeHidden || undefined }));
    } else {
      const count = h('p', { class: 'photos-zahl' });
      const says = () => { count.textContent = plural(total, 'Foto', 'Fotos'); };
      says();
      fill(gridHost, count, albumId && seeHidden && h('p', null, `${plural(away, 'Foto', 'Fotos')} ausgeblendet. `, seeHidden), grid, total > photos.length && autoLoad({ signal: ctx.signal, more: async () => {
        limit += STEP * 2;
        ({ photos, total, away } = await fetchAll(ctx.signal));
        grid.extend(photos);
        says();
        return total > photos.length;
      } }));
    }
  }

  if (picker && ctx.route.path[0] === 'hinzufuegen') queueMicrotask(() => picker.querySelector('button').focus());
  const area = h('div');
  fill(root, h('div', { class: 'stapel photos-liste-ansicht' }, picker, can('POST /api/photos') && uploadPanel({ signal: ctx.signal, onStored: refresh }), area));
  await load(area, fetchAll, {
    signal: ctx.signal, keep: `fotos:${albumId || ''}:${onlyHidden}`, placeholder: () => skeleton('kacheln', 8),
    render: (data) => {
      if (albumId && !data.albums.some((a) => a.id === albumId)) return emptyState({ icon: 'folder', title: 'Dieses Album gibt es nicht mehr', action: button({ label: 'Alle Fotos', kind: 'main', href: '#fotos' }) });
      fill(content, problemLine, chips, albumBar, gridHost, offerHost);
      apply(data);
      return content;
    },
  });
}
