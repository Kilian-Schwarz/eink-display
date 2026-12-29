import { api, errorText, isAborted, url } from '../core/api.js';
import { can, remote } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { bytes, date, shorten } from '../core/format.js';
import { pageImage } from '../core/thumbs.js';
import { button, buttonRow, confirmDialog, emptyState, load, menu, notice, openDialog, section, skeleton, undoBar } from '../core/ui.js';
import { thumb } from './common.js';
import { t, tn } from '../core/sprache.js';

const titleOf = (x) => x.extra?.title || x.extra?.caption || x.name.replace(/-[0-9a-f]{8}(-\d+)?(?=\.[^.]+$)/, '').replace(/\.[^.]+$/, '');

const sum = (list) => list.reduce((n, x) => n + x.size, 0);
const names = (list) => { const all = [...new Set(list)]; return all.slice(0, 3).map((n) => t('“{name}”', { name: shorten(n, 28) })).join(', ') + (all.length > 3 ? t(' and {count} more', { count: all.length - 3 }) : ''); };

/** Was im leeren Papierkorb steht, je nachdem, was man hier darf. */
function trashHint(pages) {
  if (can('POST /api/trash/erase')) return pages ? t('Deleted photos, pages and templates stay here until you delete them forever.') : t('Deleted photos stay here until you delete them forever.');
  if (can('POST /api/trash/{f}/restore')) return pages ? t('Deleted photos, pages and templates stay here and can be restored.') : t('Deleted photos stay here and can be restored.');
  return pages ? t('Deleted photos, pages and templates end up here.') : t('Deleted photos end up here.');
}

/** Wer das Foto noch braucht, in einem Satz; leer, wenn niemand. */
export function needed({ uses }) {
  if (!uses) return '';
  const parts = [
    uses.pages.length && t('the page {pages}', { pages: names(uses.pages) }),
    uses.versions && t('{versions} of {version_pages}', { versions: tn(uses.versions, '{n} earlier version', '{n} earlier versions'), version_pages: names(uses.version_pages) }),
    uses.plan && t('the schedule'),
  ].filter(Boolean);
  return parts.length ? t('Still used in {places}', { places: parts.join(t(' and in |places')) }) : '';
}

function emptyDialog(list, reload) {
  const used = list.filter((x) => x.uses);
  const free = list.filter((x) => !x.uses);
  const erase = async (d, photos) => { await api.post('/api/trash/erase', { names: photos.map((x) => x.name) }); d.close(); await reload(); };
  openDialog({
    title: t('Delete all photos forever?'),
    body: h('div', { class: 'stapel' },
      h('p', null, tn(list.length, '{n} photo ({size}) will be deleted forever. This can’t be undone.', '{n} photos ({size}) will be deleted forever. This can’t be undone.', { size: bytes(sum(list)) })),
      used.length > 0 && notice({ kind: 'warning', title: tn(used.length, '{n} photo is still in use', '{n} photos are still in use'), text: t('Affected: {names}. The picture will be missing there, even if you restore an old version.', { names: names(used.flatMap((x) => [...x.uses.pages, ...x.uses.version_pages, ...(x.uses.plan ? [t('Schedule')] : [])])) }) })),
    actions: (d) => [
      button({ label: t('Cancel'), onClick: () => d.close() }),
      used.length > 0 && free.length > 0 && button({ label: t('Only delete unused ones'), busy: t('Deleting'), onClick: () => erase(d, free) }),
      button({ label: used.length ? t('Delete all anyway') : tn(list.length, 'Delete {n} photo forever', 'Delete {n} photos forever'), kind: 'danger', busy: t('Deleting'), onClick: () => erase(d, list) }),
    ].filter(Boolean),
  });
}

/** Eine gelöschte Seite; ihre früheren Fassungen liegen mit im Papierkorb. */
function pageRow(page, { reload, signal }) {
  const name = shorten(page.name, 36);
  const versions = tn(page.versions, '{n} version', '{n} versions');
  return h('li', { class: 'photos-zeile' },
    // Bilder früherer Fassungen verlassen das Haus nicht.
    !remote && h('span', { class: 'photos-zeile__bild' }, pageImage({ version: [page.id, page.last] }, { signal })),
    h('div', { class: 'photos-zeile__text' }, h('strong', null, name), h('span', null, t('Deleted on {deleted_at}, {versions}', { deleted_at: date(page.deleted_at), versions }))),
    button({ label: t('Restore'), icon: 'undo-2', small: true, busy: t('One moment'), onClick: async () => {
      await api.post(url`/api/gone-designs/${page.id}/restore`);
      await reload();
      undoBar({ text: t('Page “{name}” restored', { name }), undo: async () => { await api.delete(url`/api/designs/${page.id}` + '?force=true'); await reload(); } });
    } }),
    can('DELETE /api/gone-designs/{id}') && more({ items: [{ label: t('Delete forever'), icon: 'trash-2', danger: true, onSelect: () => confirmDialog({
      title: t('Delete page “{name}” forever?', { name }), text: page.versions === 1 ? t('The page and its last version will be gone. This can’t be undone. Your photos are kept.') : t('The page and all {versions} will be gone. This can’t be undone. Your photos are kept.', { versions }), confirm: t('Delete forever'), danger: true, busy: t('Deleting'),
      onConfirm: async () => { await api.delete(url`/api/gone-designs/${page.id}`); await reload(); },
    }) }] }));
  function more({ items }) {
    const box = menu({ label: t('More'), small: true, items });
    (box.matches('button') ? box : box.querySelector('button')).setAttribute('aria-label', t('More about “{name}”', { name }));
    return box;
  }
}

function templateRow(x, { reload }) {
  const name = shorten(x.name, 36); const path = url`/api/gone-templates/${x.id}`;
  const erase = can('DELETE /api/gone-templates/{id}') && button({ label: t('Delete forever'), small: true, kind: 'quiet', onClick: () => confirmDialog({ title: t('Delete template “{name}” forever?', { name }), text: t('This can’t be undone. Your pages and photos are kept.'), confirm: t('Delete forever'), danger: true, busy: t('Deleting'), onConfirm: async () => { await api.delete(path); await reload(); } }) });
  if (erase) erase.setAttribute('aria-label', t('Delete “{name}” forever', { name }));
  return h('li', { class: 'photos-zeile' },
    h('div', { class: 'photos-zeile__text' }, h('strong', null, name), h('span', null, t('Deleted on {deleted_at}', { deleted_at: date(x.deleted_at) }))),
    button({ label: t('Restore'), icon: 'undo-2', small: true, busy: t('One moment'), onClick: async () => { await api.post(`${path}/restore`); await reload(); undoBar({ text: t('Template “{name}” restored', { name }), undo: async () => { await api.delete(url`/api/templates/${x.id}`); await reload(); } }); } }), erase);
}

export async function trashView(root, ctx) {
  // Von den Seiten aus geöffnet, führt der Weg dorthin zurück.
  const back = ctx.route.query?.von === 'seiten' ? { label: t('All pages'), href: '#seiten' } : { label: t('All photos'), href: '#fotos' };
  ctx.setHeader({ title: t('Trash'), back });
  const restore = (name) => api.post(url`/api/trash/${name}/restore`);
  const area = h('div');
  const failed = h('div'); // außerhalb der Liste, sonst nähme das Neuladen die Meldung mit
  const reload = () => load(area, async (signal) => { const [photos, pages, templates] = await Promise.all([api.get('/api/trash', { signal }), can('GET /api/gone-designs') ? api.get('/api/gone-designs', { signal }) : [], can('GET /api/gone-templates') ? api.get('/api/gone-templates', { signal }) : []]); return { photos, pages, templates }; }, {
    signal: ctx.signal, placeholder: () => skeleton('zeilen', 4),
    empty: ({ photos, pages, templates }) => (photos.length || pages.length || templates.length ? null : emptyState({ icon: 'trash-2', title: t('The trash is empty'), text: trashHint(can('GET /api/gone-designs')) })),
    render: ({ photos, pages, templates }) => h('div', { class: 'photos-papierkorb' },
      pages.length > 0 && section({ title: t('Pages'), text: `${tn(pages.length, '{n} page with all earlier versions.', '{n} pages with all earlier versions.')} ${can('DELETE /api/gone-designs/{id}') ? t('Everything stays here until you delete it forever.') : t('You can delete them forever at home.')}`, children: h('ul', { class: 'photos-liste' }, pages.map((p) => pageRow(p, { reload, signal: ctx.signal }))) }),
      templates.length > 0 && section({ title: t('Templates'), text: t('Your own templates. Pages made from them stay as they are.'), children: h('ul', { class: 'photos-liste' }, templates.map((x) => templateRow(x, { reload }))) }),
      photos.length > 0 && section({ title: t('Photos'), children: photoPart(photos) })),
  });
  const photoPart = (list) => h('div', { class: 'stapel' },
      h('p', null, `${tn(list.length, '{n} photo', '{n} photos')}, ${bytes(sum(list))}. ${can('POST /api/trash/erase') ? t('Everything stays here until you delete it forever.') : t('You can delete them forever at home, where you’ll also find deleted pages.')}`),
      h('ul', { class: 'photos-liste' }, list.map((x) => h('li', { class: 'photos-zeile' },
        h('img', { class: 'photos-zeile__bild', src: thumb(x.name, x.extra?.rotate), alt: '', loading: 'lazy' }),
        h('div', { class: 'photos-zeile__text' }, h('strong', null, shorten(titleOf(x), 36)), h('span', null, t('Deleted on {deleted_at}', { deleted_at: date(x.deleted_at) })), needed(x) && h('span', null, needed(x))),
        can('POST /api/trash/{f}/restore') && button({ label: t('Restore'), icon: 'undo-2', small: true, busy: t('One moment'), onClick: async () => {
          await restore(x.name);
          await reload();
          undoBar({ text: t('Photo restored'), undo: async () => { await api.post('/api/photos/bulk', { names: [x.name], action: 'trash' }); await reload(); } });
        } })))),
      buttonRow(
        list.length > 1 && can('POST /api/trash/{f}/restore') && button({ label: t('Restore all'), icon: 'undo-2', busy: t('Restoring'), onClick: async () => {
          fill(failed);
          try { for (const x of list) await restore(x.name); } catch (error) {
            if (!isAborted(error)) fill(failed, notice({ kind: 'error', title: t('Not all photos were restored'), text: errorText(error), onClose: () => {} }));
          }
          await reload();
          failed.firstChild?.scrollIntoView({ block: 'nearest' });
        } }),
        can('POST /api/trash/erase') && button({ label: t('Delete all photos forever'), icon: 'trash-2', kind: 'danger', onClick: () => emptyDialog(list, reload) })));
  fill(root, h('div', { class: 'stapel' }, failed, area));
  await reload();
}
