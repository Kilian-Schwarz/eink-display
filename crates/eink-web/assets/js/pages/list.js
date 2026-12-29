// Alle Seiten: ansehen, zeigen, umbenennen, kopieren, löschen.
import { EMPTIED, withoutMarks } from '../core/marken.js';
import { HOME_PAGE } from './zuhause.js';
import { can, mayChange, remote } from '../core/basis.js';
import { api, url } from '../core/api.js';
import { fill, h, icon } from '../core/dom.js';
import { form, textField } from '../core/fields.js';
import { folderOf, overview, undoMoves } from '../core/folders.js';
import { dayTime, shorten } from '../core/format.js';
import { panelView } from '../core/panel.js';
import { frame, onStatus, showNow } from '../core/status.js';
import { button, buttonRow, confirmDialog, emptyState, load, menu, notice, openDialog, skeleton, undoBar } from '../core/ui.js';
import { loadContext, pageMaker, previewQueue } from './data.js';
import { lastList } from './back.js';
import { folderTile, moveDialog, nameDialog, selectionBar } from './folderview.js';
import { t, tn } from '../core/sprache.js';

/**
 * Legt die Seite in den Papierkorb, "Rückgängig" holt sie zurück; restored() läuft danach. Nur wenn sie im Plan steckt
 * oder Ungespeichertes verloren ginge, wird vorher gefragt. Liefert true nach dem Löschen.
 */
export async function deletePage({ id, name, unsaved = false }, restored) {
  if (unsaved && !await confirmDialog({ title: t('Delete page with unsaved changes?'), text: t('The page goes to the trash, and your latest changes to it are lost.'), confirm: t('Delete page'), danger: true })) return false;
  try { await api.delete(url`/api/designs/${id}`); } catch (error) {
    if (error.code !== 'in_use') throw error;
    const used = error.data?.used_by || [];
    if (!await confirmDialog({
      title: t('This page is scheduled'), text: t('It is in your schedule under {names}. At those times the frame will show your default page instead.', { names: used.map((x) => t('“{name}”', { name: x.name })).join(', ') }), confirm: t('Delete anyway'), cancel: t('Keep page'), danger: true, busy: t('Deleting'),
      onConfirm: () => api.delete(`${url`/api/designs/${id}`}?force=true`),
    })) return false;
  }
  undoBar({ text: t('Page “{name}” is in the trash', { name: shorten(name, 30) }), undo: async () => { await api.post(url`/api/gone-designs/${id}/restore`); await restored?.(); } });
  return true;
}
const copying = new WeakMap(); // je Entwurf: Kopie, deren Antwort ausblieb. Der nächste Versuch findet sie.
/** Kopie der Seite, wie sie gerade zu sehen ist, auch mit Ungespeichertem. Danach steht man in der Kopie. */
export async function copyPage(ctx, draft) {
  const { name, canvas, elements } = draft.value;
  const { id: from, folder } = draft.saved;
  // Der eigene Entwurf der Vorlage bleibt liegen, die Rückfrage beim Verlassen entscheidet darüber.
  const bare = withoutMarks(elements);
  if (!copying.has(draft)) copying.set(draft, pageMaker(folder || undefined, api.get('/api/designs').then((a) => a.designs.map((d) => d.id), () => null)));
  const copy = copying.get(draft);
  await copy.save({ name: t('Copy of {name}', { name }).slice(0, 80), canvas, elements: bare.elements });
  copying.delete(draft);
  undoBar({ text: [t('Copied “{name}”.', { name: shorten(name, 30) }), bare.emptied && EMPTIED].filter(Boolean).join(' '), undo: async () => { await api.delete(url`/api/designs/${copy.id}`); ctx.navigate(ctx.link('seiten', from)); } });
  ctx.navigate(ctx.link('seiten', copy.id, ...ctx.route.path.slice(1, 2)));
}
export async function renamePage(design) {
  const dialog = openDialog({ title: t('Rename page'), body: (d) => { const name = textField({ label: t('Page name'), value: design.name, maxlength: 80 }); return form({ fields: [name], submit: t('Save name'), busy: t('Saving'), check: () => [!name.value.trim() && [name, t('Give the page a name.')]], onSubmit: async () => { await api.patch(url`/api/designs/${design.id}`, { name: name.value.trim() }); d.close(true); } }); } });
  return dialog.result;
}

/** Alle Seiten; mit folderId der Inhalt eines Ordners. */
export async function listView(root, ctx, folderId = null) {
  const { signal } = ctx;
  const message = h('div', { class: 'stapel' });
  const area = h('div', { class: 'stapel' });
  // Seiten verbundener Rahmen und ein laufendes Übernehmen, nur in der Übersicht.
  const others = !folderId && h('div', { class: 'stapel pages-fremde' });
  if (others) Promise.all([import('../photos/shelf.js'), import('../photos/take.js'), ctx.loadCss(import.meta.url, '../photos/photos.css')]).then(([{ shelfTiles }, { takePanel, SHELF }]) => { if (can(SHELF)) others.append(takePanel({ signal, onEnd: () => { refresh(); } }), shelfTiles({ signal, what: 'pages' })); }).catch(() => { /* Die eigenen Seiten gehen vor. */ });
  root.append(message, ...(others ? [others] : []), area);
  let designs = [];
  let folders = [];
  let view = null;
  const selection = new Set();
  let focus = ctx.route.query.neu;

  const show = (design) => showNow({ show: { type: 'design', id: design.id }, until: null }, (s) => { fill(message, notice({ kind: s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', title: t('Page “{name}”', { name: shorten(design.name, 40) }), text: s.text })); message.scrollIntoView({ block: 'nearest' }); }, { signal });
  const say = (kind, text) => fill(message, notice({ kind, text }));
  // Menüpunkte haben keinen eigenen Knopf für den Fehler, darum steht er oben.
  const act = (fn) => async () => { fill(message); try { await fn(); } catch (error) { say('error', error.message); } };

  // --- Ordner ---
  const nameOfPages = (ids) => (ids.length === 1 ? t('“{name}”', { name: shorten(designs.find((d) => d.id === ids[0])?.name || t('Page'), 40) }) : tn(ids.length, '{n} page', '{n} pages'));
  const back = async (moves) => { for (const m of moves) await api.post('/api/page-folders/move', m); };
  const move = async (ids, folder, made) => {
    const before = undoMoves(designs, folders, ids);
    if (!made) await api.post('/api/page-folders/move', { pages: ids, folder: folder?.id || null });
    const text = folder ? t('Moved {ids} to “{name}”', { ids: nameOfPages(ids), name: shorten(folder.name, 30) }) : t('Took {ids} out of the folder', { ids: nameOfPages(ids) });
    selection.clear();
    await refresh();
    undoBar({ text, undo: async () => { await back(before); if (made) await api.delete(url`/api/page-folders/${folder.id}`); fill(message); await refresh(); } });
  };
  const sortIn = async (ids) => {
    const choice = await moveDialog({ ids, designs, folders });
    if (choice) await move(ids, choice.folder, choice.made);
  };
  const newFolder = async () => {
    const folder = await nameDialog({ title: t('New folder'), submit: t('Create folder'), save: (name) => api.post('/api/page-folders', { name, pages: [] }) });
    if (!folder) return;
    await refresh();
    say('success', t('Folder “{name}” created. Use “Move to folder” to put pages in it.', { name: shorten(folder.name, 40) }));
  };
  const renameFolder = async () => {
    const { folder } = view;
    if (await nameDialog({ title: t('Rename folder'), value: folder.name, submit: t('Save name'), save: (name) => api.patch(url`/api/page-folders/${folder.id}`, { name }) })) await refresh();
  };
  const removeFolder = async () => {
    const { folder, pages } = view;
    await api.delete(url`/api/page-folders/${folder.id}`);
    ctx.navigate(ctx.link('seiten'));
    undoBar({ text: t('Folder “{name}” deleted, its pages are still there', { name: shorten(folder.name, 30) }), undo: async () => { const again = await api.post('/api/page-folders', { name: folder.name, pages: pages.map((p) => p.id) }); ctx.navigate(ctx.link('seiten', 'ordner', again.id)); } });
  };

  const connect = (kind, label) => button({ label, onClick: async () => { const { connectDialog } = await import('./verbinden.js'); connectDialog(kind); } });
  const header = () => {
    const folder = view?.folder;
    const add = button({ label: t('New page'), icon: 'plus', kind: 'main', href: folderId ? ctx.link('seiten', 'neu', { ordner: folderId }) : ctx.link('seiten', 'neu') });
    const slides = button({ label: t('New slideshow'), icon: 'images', onClick: async () => { const { slideshowPage } = await import('../diashow/launch.js'); await slideshowPage({ folder: folderId || undefined }); } });
    if (!can('POST /api/designs')) return ctx.setHeader({ title: folderId ? folder?.name || t('Folder') : t('Pages'), back: folderId && { label: t('All pages'), href: ctx.link('seiten') } });
    if (!folderId) return ctx.setHeader({ title: t('Pages'), actions: [slides, button({ label: t('New folder'), icon: 'folder-plus', onClick: newFolder }), add] });
    ctx.setHeader({ title: folder ? folder.name : t('Folder'), back: { label: t('All pages'), href: ctx.link('seiten') }, actions: folder && [
      menu({ label: t('Edit folder'), items: [{ label: t('Rename folder'), icon: 'pencil', onSelect: act(renameFolder) }, { label: t('Delete folder'), icon: 'trash-2', onSelect: act(removeFolder) }] }), slides, add] });
  };

  const bar = selectionBar({ selection, total: () => view?.pages.length || 0, onAll: (on) => { selection.clear(); if (on) for (const p of view.pages) selection.add(p.id); mark(); }, actions: () => [button({ label: t('Move to folder'), icon: 'folder', kind: 'main', small: true, onClick: () => sortIn([...selection]) })] });
  const mark = () => {
    for (const cell of area.querySelectorAll('.pages-karte')) { const on = selection.has(cell.dataset.id); cell.classList.toggle('kachel--gewaehlt', on); const box = cell.querySelector('.kachel__wahl input'); if (box) box.checked = on; }
    bar.paint();
  };
  const pick = (id, on) => { if (on) selection.add(id); else selection.delete(id); mark(); };

  const cardFor = (design, queue) => {
    const open = ctx.link('seiten', design.id);
    const edit = can('PUT /api/designs/{id}') && !design.nur_zuhause;
    const view = panelView({ alt: t('Preview'), mode: 'thumb' });
    queue.add(view, { design: design.id });
    const onFrame = frame.status?.shown?.page?.design === design.id;
    const items = [
      { label: t('Move to folder'), icon: 'folder', onSelect: act(() => sortIn([design.id])) },
      edit && { label: t('Design freely'), icon: 'layout-dashboard', onSelect: () => ctx.navigate(ctx.link('seiten', design.id, 'gestalten')) },
      edit && { label: t('Rename'), icon: 'pencil', onSelect: act(async () => { if (await renamePage(design)) await refresh(); }) },
      edit && { label: t('Make a copy'), icon: 'copy', onSelect: act(async () => { const copy = await api.post(url`/api/designs/${design.id}/duplicate`); focus = copy.id; await refresh(); }) },
      !design.active && can('POST /api/designs/{id}/activate') && { label: t('Set as default page'), icon: 'star', onSelect: act(async () => { const old = designs.find((d) => d.active); await api.post(url`/api/designs/${design.id}/activate`); await refresh(); say('success', t('“{name}” is now the default page. The frame shows it when nothing else is scheduled.', { name: shorten(design.name, 40) })); if (old) undoBar({ text: t('Default page changed'), undo: async () => { await api.post(url`/api/designs/${old.id}/activate`); fill(message); await refresh(); } }); }) },
      edit && { label: t('Save as template'), icon: 'layout-dashboard', onSelect: act(async () => { const { templateNotice } = await import('./vorlage.js'); const [page, { names }] = await Promise.all([api.get(url`/api/designs/${design.id}`, { signal }), loadContext(signal)]); const done = await templateNotice(page, { names: { photos: names }, signal }); if (done) { fill(message, done); message.scrollIntoView({ block: 'nearest' }); } }) },
      can('GET /api/designs/{id}/file') && { label: t('Save as file'), icon: 'download', onSelect: act(async () => { const { saveAsFile } = await import('./share.js'); await saveAsFile(design, { signal }); }) },
      edit && { label: t('Earlier versions'), icon: 'history', onSelect: () => ctx.navigate(ctx.link('seiten', design.id, 'verlauf')) },
      { label: t('Delete'), icon: 'trash-2', danger: true, onSelect: act(async () => { if (await deletePage(design, refresh)) await refresh(); }) },
    ].filter(Boolean);
    const inside = !folderId && folderOf(design, folders);
    // Während der Auswahl wählt ein Tippen auf das Bild aus, statt zu öffnen.
    const click = (e) => { if (selection.size) { e.preventDefault(); pick(design.id, !selection.has(design.id)); } };
    // Ziehen auf einen Ordner geht nur zusätzlich, der Weg für alle ist das Menü.
    const drag = (e) => e.dataTransfer.setData('text/x-seiten', JSON.stringify(selection.has(design.id) ? [...selection] : [design.id]));
    return h('li', { class: 'pages-karte', data: { id: design.id }, on: { dragstart: drag } },
      h(edit ? 'a' : 'div', { class: 'kachel__knopf', href: edit ? open : undefined, on: edit ? { click } : undefined }, h('span', { class: 'kachel__bild' }, view), h('span', { class: 'kachel__titel' }, design.name), h('span', { class: 'kachel__zusatz' }, design.nur_zuhause ? HOME_PAGE : inside ? t('In folder “{name}”', { name: inside.name }) : t('Changed {dayTime}', { dayTime: dayTime(design.updated_at || design.created_at) }))),
      can('POST /api/page-folders/move') && h('label', { class: 'kachel__wahl' }, h('input', { type: 'checkbox', aria: { label: t('Select {name}', { name: design.name }) }, on: { change: (e) => pick(design.id, e.target.checked) } }), h('span', { aria: { hidden: 'true' } }, icon('check', { size: 18 }))),
      (onFrame || design.active) && h('span', { class: 'kachel__marken' }, onFrame && h('span', { class: 'marke' }, t('On the frame now')), design.active && h('span', { class: 'marke' }, t('Default page'))),
      can('POST /api/show_now') && h('div', { class: 'knopfreihe' }, button({ label: t('Show now|page'), icon: 'send', small: true, onClick: () => show(design) }), can('DELETE /api/designs/{id}') && menu({ label: t('More for {name}', { name: shorten(design.name, 30) }), items, small: true })));
  };
  const render = (a) => {
    designs = a.designs;
    folders = a.folders;
    const shownId = frame.status?.shown?.page?.design;
    view = overview(designs, folders, { folderId, shownId });
    lastList(view.folder);
    header();
    for (const id of selection) if (!view.pages.some((p) => p.id === id)) selection.delete(id);
    const queue = previewQueue(signal, 'seiten-liste');
    if (view.missing) return emptyState({ icon: 'folder', title: t('This folder no longer exists'), text: t('Its pages are still there.'), action: button({ label: t('View all pages'), kind: 'main', href: ctx.link('seiten') }) });
    if (folderId && !view.pages.length) return emptyState({ icon: 'folder', title: t('Nothing in this folder yet'), text: !can('POST /api/designs') ? null : t('Create a new page here. To add existing pages, go to “All pages” and choose “Move to folder”.'), action: can('POST /api/designs') && button({ label: t('New page'), icon: 'plus', kind: 'main', href: ctx.link('seiten', 'neu', { ordner: folderId }) }) });
    if (!folderId && !designs.length && !folders.length) return emptyState({ icon: 'layout-dashboard', title: t('No pages yet'), text: !can('POST /api/designs') ? t('As soon as there are pages, you will see them here.') : t('Pick a template, for example a photo with the date or your calendar.'), action: can('POST /api/designs') && buttonRow(button({ label: t('Choose template'), kind: 'main', href: ctx.link('seiten', 'neu') }), button({ label: t('View trash'), icon: 'trash-2', href: '#fotos/papierkorb?von=seiten' })) });
    const grid = view.pages.length && h('ul', { class: 'kacheln pages-liste', aria: { label: t('Pages') } }, view.pages.map((d) => cardFor(d, queue)));
    queueMicrotask(mark);
    return h('div', { class: 'stapel' },
      view.tiles.length > 0 && h('ul', { class: 'kacheln pages-ordner', aria: { label: t('Folder') } }, view.tiles.map((t) => folderTile(t, { href: ctx.link('seiten', 'ordner', t.id), queue, shownId, onDrop: (ids) => act(() => move(ids, t))() }))),
      view.tiles.length > 0 && grid && h('h2', null, t('Pages in use or without a folder')),
      grid, remote && mayChange() && !can('POST /api/designs') && h('p', { class: 'hinweis' }, t('Update the frame to change pages from here too.')), can('POST /api/designs') && !folderId && buttonRow(connect('kalender', t('Connect calendar')), connect('muell', t('Connect trash collection')), button({ label: t('Trash'), icon: 'trash-2', kind: 'quiet', href: '#fotos/papierkorb?von=seiten' })), bar.el);
  };
  const refresh = () => load(area, async (s) => {
    const [{ designs: list }, all] = await Promise.all([api.get('/api/designs', { signal: s }), api.get('/api/page-folders', { signal: s })]);
    return { designs: list, folders: all };
  }, { signal, keep: 'seiten', placeholder: () => skeleton('kacheln', 6), render }).then(() => { if (!focus) return; const card = area.querySelector(`.pages-karte[data-id="${CSS.escape(focus)}"]`); focus = null; card?.scrollIntoView({ block: 'center' }); card?.querySelector('a')?.focus({ preventScroll: true }); card?.classList.add('kachel--neu'); });
  header();
  const stop = onStatus(() => {});
  signal.addEventListener('abort', stop);
  await refresh();
}
