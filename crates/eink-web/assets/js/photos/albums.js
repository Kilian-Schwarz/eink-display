// Alben: anlegen, wählen, umbenennen, löschen.
import { api, url } from '../core/api.js';
import { textField, checkField, form } from '../core/fields.js';
import { h } from '../core/dom.js';
import { button, confirmDialog, openDialog } from '../core/ui.js';
import { plural } from '../core/format.js';
import { allPhotos, thumb, titleOf } from './common.js';

const nameForm = (dialog, { submit, busy, value, save }) => {
  const name = textField({ label: 'Name des Albums', value, maxlength: 100 });
  return form({
    fields: [name], submit, busy,
    check: () => [!name.value.trim() && [name, 'Gib dem Album einen Namen.']],
    onSubmit: async () => dialog.close(await save(name.value.trim())),
  });
};

export async function createAlbum(photos = []) {
  return openDialog({ title: 'Neues Album', body: (d) => nameForm(d, { submit: 'Album anlegen', busy: 'Wird angelegt', save: (name) => api.post('/api/albums', { name, photos }) }) }).result;
}

export async function renameAlbum(album) {
  return openDialog({ title: 'Album umbenennen', body: (d) => nameForm(d, { submit: 'Namen speichern', busy: 'Wird gespeichert', value: album.name, save: (name) => api.patch(url`/api/albums/${album.id}`, { name }) }) }).result;
}

/** true, wenn gelöscht wurde. Ist das Album eingeplant, wird das vorher gesagt. */
export async function deleteAlbum(album) {
  let used = null;
  const done = await confirmDialog({
    title: `Album „${album.name}“ löschen?`, text: 'Die Fotos selbst bleiben erhalten.', confirm: 'Album löschen', danger: true, busy: 'Wird gelöscht',
    onConfirm: async () => {
      try { await api.delete(url`/api/albums/${album.id}`); } catch (error) {
        if (error.code !== 'in_use') throw error;
        used = error.data?.used_by || [];
      }
    },
  });
  if (!done || !used) return done;
  return confirmDialog({
    title: 'Dieses Album ist eingeplant',
    text: `Es wird verwendet in: ${used.map((u) => `„${u.name}“`).join(', ')}. Ohne das Album zeigt der Rahmen dort etwas anderes.`,
    confirm: 'Trotzdem löschen', danger: true, busy: 'Wird gelöscht',
    onConfirm: () => api.delete(`${url`/api/albums/${album.id}`}?force=true`),
  });
}

/** Fragt, in welches Album die Fotos sollen. Liefert { album } oder undefined. */
export async function chooseAlbum(albums, names) {
  return openDialog({
    title: `${plural(names.length, 'Foto', 'Fotos')} in ein Album legen`,
    body: (d) => h('div', { class: 'stapel' },
      albums.map((album) => button({
        label: album.name, icon: 'folder', busy: 'Wird hineingelegt',
        onClick: async () => {
          const add = names.filter((n) => !album.photos.includes(n));
          if (add.length) await api.post('/api/photos/bulk', { names: add, action: 'add_album', album: album.id });
          d.close({ album, added: add });
        },
      })),
      button({ label: 'Neues Album', icon: 'folder-plus', onClick: async () => { const album = await createAlbum(names); if (album) d.close({ album, added: names }); } })),
  }).result;
}

/** Vorhandene Fotos in ein Album legen. Liefert die Zahl oder undefined. */
export async function pickPhotos(album, signal) {
  const rest = (await allPhotos(signal)).filter((p) => !album.photos.includes(p.filename));
  const chosen = new Set();
  return openDialog({
    title: `Fotos für „${album.name}“`, wide: true,
    text: rest.length ? 'Tippe alle an, die ins Album sollen.' : 'Alle deine Fotos sind schon in diesem Album.',
    body: h('div', { class: 'photos-auswahl' }, rest.map((p) => h('label', { class: 'photos-auswahl__bild' },
      h('input', { type: 'checkbox', aria: { label: titleOf(p) }, on: { change: (e) => { if (e.target.checked) chosen.add(p.filename); else chosen.delete(p.filename); } } }),
      h('img', { src: thumb(p.filename, p.rotate), alt: '', loading: 'lazy' })))),
    actions: rest.length ? (d) => [button({ label: 'Ins Album legen', kind: 'main', busy: 'Wird hineingelegt', onClick: async () => {
      if (chosen.size) await api.post('/api/photos/bulk', { names: [...chosen], action: 'add_album', album: album.id });
      d.close(chosen.size);
    } })] : undefined,
  }).result;
}

/** Häkchen je Album für ein einzelnes Foto. */
export async function albumsOfPhoto(name) {
  const albums = await api.get('/api/albums');
  return openDialog({
    title: 'In welchen Alben?',
    body: (d) => {
      const boxes = albums.map((a) => checkField({ label: a.name, value: a.photos.includes(name) }));
      return h('div', { class: 'stapel' }, albums.length ? boxes : h('p', null, 'Du hast noch kein Album.'),
        button({ label: 'Neues Album mit diesem Foto', icon: 'folder-plus', onClick: async () => { if (await createAlbum([name])) d.close(true); } }),
        albums.length > 0 && button({ label: 'Auswahl speichern', kind: 'main', busy: 'Wird gespeichert', onClick: async () => {
          for (const [i, album] of albums.entries()) {
            const has = album.photos.includes(name);
            if (boxes[i].value === has) continue;
            await api.post('/api/photos/bulk', { names: [name], action: has ? 'remove_album' : 'add_album', album: album.id });
          }
          d.close(true);
        } }));
    },
  }).result;
}
