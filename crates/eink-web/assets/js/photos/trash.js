import { api, url } from '../core/api.js';
import { can, remote } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { bytes, date, plural, shorten } from '../core/format.js';
import { pageImage } from '../core/thumbs.js';
import { button, buttonRow, confirmDialog, emptyState, load, menu, notice, openDialog, section, skeleton, undoBar } from '../core/ui.js';
import { thumb } from './common.js';

const titleOf = (t) => t.extra?.title || t.extra?.caption || t.name.replace(/-[0-9a-f]{8}(-\d+)?(?=\.[^.]+$)/, '').replace(/\.[^.]+$/, '');

const sum = (list) => list.reduce((n, t) => n + t.size, 0);
const names = (list) => { const all = [...new Set(list)]; return all.slice(0, 3).map((n) => `„${shorten(n, 28)}“`).join(', ') + (all.length > 3 ? ` und ${all.length - 3} weitere` : ''); };

/** Wer das Foto noch braucht, in einem Satz; leer, wenn niemand. */
export function needed({ uses }) {
  if (!uses) return '';
  const parts = [
    uses.pages.length && `der Seite ${names(uses.pages)}`,
    uses.versions && `${plural(uses.versions, 'früheren Fassung', 'früheren Fassungen')} von ${names(uses.version_pages)}`,
    uses.plan && 'dem Plan',
  ].filter(Boolean);
  return parts.length ? `Wird noch gebraucht in ${parts.join(' und in ')}` : '';
}

function emptyDialog(list, reload) {
  const used = list.filter((t) => t.uses);
  const free = list.filter((t) => !t.uses);
  const erase = async (d, photos) => { await api.post('/api/trash/erase', { names: photos.map((t) => t.name) }); d.close(); await reload(); };
  const count = (l) => plural(l.length, 'Foto', 'Fotos');
  openDialog({
    title: 'Alle Fotos endgültig löschen?',
    body: h('div', { class: 'stapel' },
      h('p', null, `${count(list)} (${bytes(sum(list))}) ${list.length === 1 ? 'wird' : 'werden'} endgültig gelöscht. Das lässt sich nicht rückgängig machen.`),
      used.length > 0 && notice({ kind: 'warning', title: `${count(used)} ${used.length === 1 ? 'wird' : 'werden'} noch gebraucht`, text: `Betroffen: ${names(used.flatMap((t) => [...t.uses.pages, ...t.uses.version_pages, ...(t.uses.plan ? ['Plan'] : [])]))}. Dort fehlt danach das Bild, auch wenn du eine alte Fassung zurückholst.` })),
    actions: (d) => [
      button({ label: 'Abbrechen', onClick: () => d.close() }),
      used.length > 0 && free.length > 0 && button({ label: 'Nur nicht gebrauchte löschen', busy: 'Wird gelöscht', onClick: () => erase(d, free) }),
      button({ label: used.length ? 'Trotzdem alle löschen' : `${count(list)} endgültig löschen`, kind: 'danger', busy: 'Wird gelöscht', onClick: () => erase(d, list) }),
    ].filter(Boolean),
  });
}

/** Eine gelöschte Seite; ihre früheren Fassungen liegen mit im Papierkorb. */
function pageRow(page, { reload, signal }) {
  const name = shorten(page.name, 36);
  const versions = plural(page.versions, 'Fassung', 'Fassungen');
  return h('li', { class: 'photos-zeile' },
    // Bilder früherer Fassungen verlassen das Haus nicht.
    !remote && h('span', { class: 'photos-zeile__bild' }, pageImage({ version: [page.id, page.last] }, { signal })),
    h('div', { class: 'photos-zeile__text' }, h('strong', null, name), h('span', null, `Gelöscht am ${date(page.deleted_at)}, ${versions}`)),
    button({ label: 'Zurückholen', icon: 'undo-2', small: true, busy: 'Einen Moment', onClick: async () => {
      await api.post(url`/api/gone-designs/${page.id}/restore`);
      await reload();
      undoBar({ text: `Seite „${name}“ zurückgeholt`, undo: async () => { await api.delete(url`/api/designs/${page.id}` + '?force=true'); await reload(); } });
    } }),
    can('DELETE /api/gone-designs/{id}') && more({ items: [{ label: 'Endgültig löschen', icon: 'trash-2', danger: true, onSelect: () => confirmDialog({
      title: `Seite „${name}“ endgültig löschen?`, text: `Die Seite und ${page.versions === 1 ? 'ihre letzte Fassung' : `alle ${versions}`} sind danach weg. Das lässt sich nicht rückgängig machen. Deine Fotos bleiben.`, confirm: 'Endgültig löschen', danger: true, busy: 'Wird gelöscht',
      onConfirm: async () => { await api.delete(url`/api/gone-designs/${page.id}`); await reload(); },
    }) }] }));
  function more({ items }) {
    const box = menu({ label: 'Mehr', small: true, items });
    (box.matches('button') ? box : box.querySelector('button')).setAttribute('aria-label', `Mehr zu „${name}“`);
    return box;
  }
}

function templateRow(t, { reload }) {
  const name = shorten(t.name, 36); const path = url`/api/gone-templates/${t.id}`;
  const erase = can('DELETE /api/gone-templates/{id}') && button({ label: 'Endgültig löschen', small: true, kind: 'quiet', onClick: () => confirmDialog({ title: `Vorlage „${name}“ endgültig löschen?`, text: 'Das lässt sich nicht rückgängig machen. Deine Seiten und Fotos bleiben.', confirm: 'Endgültig löschen', danger: true, busy: 'Wird gelöscht', onConfirm: async () => { await api.delete(path); await reload(); } }) });
  if (erase) erase.setAttribute('aria-label', `„${name}“ endgültig löschen`);
  return h('li', { class: 'photos-zeile' },
    h('div', { class: 'photos-zeile__text' }, h('strong', null, name), h('span', null, `Gelöscht am ${date(t.deleted_at)}`)),
    button({ label: 'Zurückholen', icon: 'undo-2', small: true, busy: 'Einen Moment', onClick: async () => { await api.post(`${path}/restore`); await reload(); undoBar({ text: `Vorlage „${name}“ zurückgeholt`, undo: async () => { await api.delete(url`/api/templates/${t.id}`); await reload(); } }); } }), erase);
}

export async function trashView(root, ctx) {
  // Von den Seiten aus geöffnet, führt der Weg dorthin zurück.
  const back = ctx.route.query?.von === 'seiten' ? { label: 'Alle Seiten', href: '#seiten' } : { label: 'Alle Fotos', href: '#fotos' };
  ctx.setHeader({ title: 'Papierkorb', back });
  const restore = (name) => api.post(url`/api/trash/${name}/restore`);
  const area = h('div');
  const reload = () => load(area, async (signal) => { const [photos, pages, templates] = await Promise.all([api.get('/api/trash', { signal }), can('GET /api/gone-designs') ? api.get('/api/gone-designs', { signal }) : [], can('GET /api/gone-templates') ? api.get('/api/gone-templates', { signal }) : []]); return { photos, pages, templates }; }, {
    signal: ctx.signal, placeholder: () => skeleton('zeilen', 4),
    empty: ({ photos, pages, templates }) => (photos.length || pages.length || templates.length ? null : emptyState({ icon: 'trash-2', title: 'Der Papierkorb ist leer', text: `Gelöschte Fotos${can('GET /api/gone-designs') ? ', Seiten und Vorlagen' : ''} ${can('POST /api/trash/erase') ? 'bleiben hier, bis du sie endgültig löschst' : can('POST /api/trash/{f}/restore') ? 'bleiben hier und lassen sich zurückholen' : 'landen hier'}.` })),
    render: ({ photos, pages, templates }) => h('div', { class: 'photos-papierkorb' },
      pages.length > 0 && section({ title: 'Seiten', text: `${plural(pages.length, 'Seite', 'Seiten')} mit allen früheren Fassungen. ${can('DELETE /api/gone-designs/{id}') ? 'Alles bleibt hier, bis du es endgültig löschst.' : 'Endgültig löschen kannst du sie zu Hause.'}`, children: h('ul', { class: 'photos-liste' }, pages.map((p) => pageRow(p, { reload, signal: ctx.signal }))) }),
      templates.length > 0 && section({ title: 'Vorlagen', text: 'Deine eigenen Vorlagen. Seiten, die daraus entstanden sind, bleiben unverändert.', children: h('ul', { class: 'photos-liste' }, templates.map((t) => templateRow(t, { reload }))) }),
      photos.length > 0 && section({ title: 'Fotos', children: photoPart(photos) })),
  });
  const photoPart = (list) => h('div', { class: 'stapel' },
      h('p', null, `${plural(list.length, 'Foto', 'Fotos')}, ${bytes(sum(list))}. ${can('POST /api/trash/erase') ? 'Alles bleibt hier, bis du es endgültig löschst.' : 'Endgültig löschen kannst du sie zu Hause, dort findest du auch gelöschte Seiten.'}`),
      h('ul', { class: 'photos-liste' }, list.map((t) => h('li', { class: 'photos-zeile' },
        h('img', { class: 'photos-zeile__bild', src: thumb(t.name, t.extra?.rotate), alt: '', loading: 'lazy' }),
        h('div', { class: 'photos-zeile__text' }, h('strong', null, shorten(titleOf(t), 36)), h('span', null, `Gelöscht am ${date(t.deleted_at)}`), needed(t) && h('span', null, needed(t))),
        can('POST /api/trash/{f}/restore') && button({ label: 'Zurückholen', icon: 'undo-2', small: true, busy: 'Einen Moment', onClick: async () => {
          await restore(t.name);
          await reload();
          undoBar({ text: 'Foto zurückgeholt', undo: async () => { await api.post('/api/photos/bulk', { names: [t.name], action: 'trash' }); await reload(); } });
        } })))),
      buttonRow(
        list.length > 1 && can('POST /api/trash/{f}/restore') && button({ label: 'Alle zurückholen', icon: 'undo-2', busy: 'Wird zurückgeholt', onClick: async () => { try { for (const t of list) await restore(t.name); } finally { await reload(); } } }),
        can('POST /api/trash/erase') && button({ label: 'Alle Fotos endgültig löschen', icon: 'trash-2', kind: 'danger', onClick: () => emptyDialog(list, reload) })));
  fill(root, area);
  await reload();
}
