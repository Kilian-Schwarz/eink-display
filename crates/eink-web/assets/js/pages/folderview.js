// Ordnerkachel, Namensdialog, "In Ordner legen" und die Auswahlleiste.
import { api } from '../core/api.js';
import { h, icon } from '../core/dom.js';
import { form, textField } from '../core/fields.js';
import { folderOf } from '../core/folders.js';
import { panelView } from '../core/panel.js';
import { button, openDialog, row } from '../core/ui.js';
import { t, tn } from '../core/sprache.js';

export function folderTile({ name, pages }, { href, queue, shownId, onDrop }) {
  const first = pages.slice(0, 4).map((d) => { const view = panelView({ alt: '', mode: 'thumb' }); queue.add(view, { design: d.id }); return h('span', null, view); });
  const marks = [pages.some((d) => d.id === shownId) && t('On the frame now'), pages.some((d) => d.active) && t('With default page')].filter(Boolean);
  const dragged = (e) => e.dataTransfer.types.includes('text/x-seiten');
  const over = (on) => (e) => { if (!dragged(e)) return; e.preventDefault(); e.currentTarget.classList.toggle('pages-ordner--ziel', on); };
  return h('li', { class: 'kachel', on: { dragenter: over(true), dragover: over(true), dragleave: over(false), drop: (e) => { if (!dragged(e)) return; over(false)(e); onDrop(JSON.parse(e.dataTransfer.getData('text/x-seiten'))); } } },
    h('a', { class: 'kachel__knopf', href },
      h('span', { class: 'kachel__bild pages-ordner__bild' }, first.length ? first : icon('folder', { size: 32 })),
      h('span', { class: 'kachel__titel' }, icon('folder', { size: 18 }), ` ${name}`),
      h('span', { class: 'kachel__zusatz' }, pages.length ? tn(pages.length, '{n} page', '{n} pages') : t('Still empty')),
      marks.length > 0 && h('span', { class: 'kachel__marken' }, marks.map((m) => h('span', { class: 'marke' }, m)))));
}

const nameForm = ({ value = '', submit, save, done }) => {
  const field = textField({ label: t('Folder name'), value, maxlength: 60 });
  return form({ fields: [field], submit, busy: t('Saving'), check: () => [!field.value.trim() && [field, t('Give the folder a name.')]], onSubmit: async () => done(await save(field.value.trim())) });
};

/** Liefert, was save(name) ergibt, oder undefined. */
export function nameDialog({ title, ...options }) {
  return openDialog({ title, body: (d) => nameForm({ ...options, done: (result) => d.close(result) }) }).result;
}

/** Liefert { folder, made } (folder null = aus dem Ordner) oder undefined. made: gerade angelegt, Seiten liegen schon darin. */
export function moveDialog({ ids, designs, folders }) {
  const now = designs.filter((d) => ids.includes(d.id)).map((d) => folderOf(d, folders)?.id || null);
  return openDialog({
    title: ids.length === 1 ? t('Move to folder') : t('Put {n} pages in a folder', { n: ids.length }),
    body: (d) => h('div', { class: 'stapel' },
      h('div', { class: 'zeilenliste' },
        folders.filter((f) => !now.every((id) => id === f.id)).map((f) => row({ title: f.name, text: tn(f.count, '{n} page', '{n} pages'), icon: 'folder', onClick: () => d.close({ folder: f }) })),
        now.some(Boolean) && row({ title: t('Take out of the folder'), text: t('It will be back under “All pages”'), icon: 'undo-2', onClick: () => d.close({ folder: null }) })),
      h('h3', null, t('New folder')),
      nameForm({ submit: t('Create and move'), save: (name) => api.post('/api/page-folders', { name, pages: ids }), done: (folder) => d.close({ folder, made: true }) })),
  }).result;
}

/** Leiste, sobald etwas ausgewählt ist. */
export function selectionBar({ selection, total, onAll, actions }) {
  const el = h('div', { class: 'auswahlleiste', role: 'region', aria: { label: t('Selection') }, hidden: true });
  const paint = () => {
    const n = selection.size;
    el.hidden = n === 0;
    if (!n) return;
    el.replaceChildren(h('strong', { role: 'status' }, t('{n} selected', { n })),
      button({ label: n < total() ? t('Select all') : t('Clear selection'), kind: 'quiet', small: true, onClick: () => onAll(n < total()) }),
      button({ label: t('Done'), kind: 'quiet', small: true, onClick: () => onAll(false) }),
      h('div', { class: 'auswahlleiste__knoepfe' }, actions()));
  };
  return { el, paint };
}
