// Alben: anlegen, wählen, umbenennen, löschen.
import { api, ApiError, url } from '../core/api.js';
import { textField, checkField, form } from '../core/fields.js';
import { h } from '../core/dom.js';
import { button, confirmDialog, openDialog } from '../core/ui.js';
import { allPhotos, thumb, titleOf } from './common.js';
import { t, tn } from '../core/sprache.js';

/** Ändert ein Album. Wirft, wenn kein einziges Foto dabei war: Der Rahmen meldet das nur in der Antwort. */
async function change(album, action, names) {
  const answer = await api.post('/api/photos/bulk', { names, action, album: album.id });
  if (answer.failed.length && !answer.ok.length) throw new ApiError('rejected', answer.failed[0].message);
  return answer.ok;
}

const nameForm = (dialog, { submit, busy, value, save }) => {
  const name = textField({ label: t('Album name'), value, maxlength: 100 });
  return form({
    fields: [name], submit, busy,
    check: () => [!name.value.trim() && [name, t('Give the album a name.')]],
    onSubmit: async () => dialog.close(await save(name.value.trim())),
  });
};

export async function createAlbum(photos = []) {
  return openDialog({ title: t('New album'), body: (d) => nameForm(d, { submit: t('Create album'), busy: t('Creating'), save: (name) => api.post('/api/albums', { name, photos }) }) }).result;
}

export async function renameAlbum(album) {
  return openDialog({ title: t('Rename album'), body: (d) => nameForm(d, { submit: t('Save name'), busy: t('Saving'), value: album.name, save: (name) => api.patch(url`/api/albums/${album.id}`, { name }) }) }).result;
}

/** true, wenn gelöscht wurde. Ist das Album eingeplant, wird das vorher gesagt. */
export async function deleteAlbum(album) {
  let used = null;
  const done = await confirmDialog({
    title: t('Delete album “{name}”?', { name: album.name }), text: t('The photos themselves are kept.'), confirm: t('Delete album'), danger: true, busy: t('Deleting'),
    onConfirm: async () => {
      try { await api.delete(url`/api/albums/${album.id}`); } catch (error) {
        if (error.code !== 'in_use') throw error;
        used = error.data?.used_by || [];
      }
    },
  });
  if (!done || !used) return done;
  return confirmDialog({
    title: t('This album is scheduled'),
    text: t('It’s used in: {x1}. Without the album the frame shows something else there.', { x1: used.map((u) => t('“{name}”', { name: u.name })).join(', ') }),
    confirm: t('Delete anyway'), danger: true, busy: t('Deleting'),
    onConfirm: () => api.delete(`${url`/api/albums/${album.id}`}?force=true`),
  });
}

/** Fragt, in welches Album die Fotos sollen. Liefert { album } oder undefined. */
export async function chooseAlbum(albums, names) {
  return openDialog({
    title: tn(names.length, 'Add {n} photo to an album', 'Add {n} photos to an album'),
    body: (d) => h('div', { class: 'stapel' },
      albums.map((album) => button({
        label: album.name, icon: 'folder', busy: t('Adding'),
        onClick: async () => {
          const add = names.filter((n) => !album.photos.includes(n));
          const added = add.length ? await change(album, 'add_album', add) : [];
          d.close({ album, added });
        },
      })),
      button({ label: t('New album'), icon: 'folder-plus', onClick: async () => { const album = await createAlbum(names); if (album) d.close({ album, added: names }); } })),
  }).result;
}

/** Vorhandene Fotos in ein Album legen. Liefert die Zahl oder undefined. */
export async function pickPhotos(album, signal) {
  const rest = (await allPhotos(signal)).filter((p) => !album.photos.includes(p.filename));
  const chosen = new Set();
  return openDialog({
    title: t('Photos for “{name}”', { name: album.name }), wide: true,
    text: rest.length ? t('Tap all the ones that belong in the album.') : t('All your photos are already in this album.'),
    body: h('div', { class: 'photos-auswahl' }, rest.map((p) => h('label', { class: 'photos-auswahl__bild' },
      h('input', { type: 'checkbox', aria: { label: titleOf(p) }, on: { change: (e) => { if (e.target.checked) chosen.add(p.filename); else chosen.delete(p.filename); } } }),
      h('img', { src: thumb(p.filename, p.rotate), alt: '', loading: 'lazy' })))),
    actions: rest.length ? (d) => [button({ label: t('Add to album'), kind: 'main', busy: t('Adding'), onClick: async () => {
      if (chosen.size) await change(album, 'add_album', [...chosen]);
      d.close(chosen.size);
    } })] : undefined,
  }).result;
}

/** Häkchen je Album für ein einzelnes Foto. */
export async function albumsOfPhoto(name) {
  const albums = await api.get('/api/albums');
  return openDialog({
    title: t('In which albums?'),
    body: (d) => {
      const boxes = albums.map((a) => checkField({ label: a.name, value: a.photos.includes(name) }));
      const save = async () => {
        for (const [i, album] of albums.entries()) {
          const has = album.photos.includes(name);
          if (boxes[i].value === has) continue;
          await change(album, has ? 'remove_album' : 'add_album', [name]);
        }
        d.close(true);
      };
      return h('div', { class: 'stapel' }, albums.length ? boxes : h('p', null, t('You don’t have an album yet.')),
        button({ label: t('New album with this photo'), icon: 'folder-plus', onClick: async () => { if (await createAlbum([name])) await save(); } }),
        albums.length > 0 && button({ label: t('Save selection'), kind: 'main', busy: t('Saving'), onClick: save }));
    },
  }).result;
}
