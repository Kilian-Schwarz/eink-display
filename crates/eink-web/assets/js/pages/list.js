// Alle Seiten: ansehen, zeigen, umbenennen, kopieren, löschen.
import { EMPTIED, withoutMarks } from '../core/marken.js';
import { HOME_PAGE } from './zuhause.js';
import { can, mayChange, remote } from '../core/basis.js';
import { api, url } from '../core/api.js';
import { fill, h, icon } from '../core/dom.js';
import { form, textField } from '../core/fields.js';
import { folderOf, overview, undoMoves } from '../core/folders.js';
import { dayTime, plural, shorten } from '../core/format.js';
import { panelView } from '../core/panel.js';
import { frame, onStatus, showNow } from '../core/status.js';
import { button, buttonRow, confirmDialog, emptyState, load, menu, notice, openDialog, skeleton, undoBar } from '../core/ui.js';
import { loadContext, previewQueue } from './data.js';
import { lastList } from './back.js';
import { folderTile, moveDialog, nameDialog, selectionBar } from './folderview.js';

/**
 * Legt die Seite in den Papierkorb, "Rückgängig" holt sie zurück; restored() läuft danach. Nur wenn sie im Plan steckt
 * oder Ungespeichertes verloren ginge, wird vorher gefragt. Liefert true nach dem Löschen.
 */
export async function deletePage({ id, name, unsaved = false }, restored) {
  if (unsaved && !await confirmDialog({ title: 'Seite mit ungespeicherten Änderungen löschen?', text: 'Die Seite liegt danach im Papierkorb, deine letzten Änderungen daran sind weg.', confirm: 'Seite löschen', danger: true })) return false;
  try { await api.delete(url`/api/designs/${id}`); } catch (error) {
    if (error.code !== 'in_use') throw error;
    const used = error.data?.used_by || [];
    if (!await confirmDialog({
      title: 'Diese Seite ist eingeplant', text: `Sie steht im Plan unter ${used.map((x) => `„${x.name}“`).join(', ')}. Zu diesen Zeiten zeigt der Rahmen dann deine Standardseite.`, confirm: 'Trotzdem löschen', cancel: 'Seite behalten', danger: true, busy: 'Wird gelöscht',
      onConfirm: () => api.delete(`${url`/api/designs/${id}`}?force=true`),
    })) return false;
  }
  undoBar({ text: `Seite „${shorten(name, 30)}“ liegt im Papierkorb`, undo: async () => { await api.post(url`/api/gone-designs/${id}/restore`); await restored?.(); } });
  return true;
}
/** Kopie der Seite, wie sie gerade zu sehen ist, auch mit Ungespeichertem. Danach steht man in der Kopie. */
export async function copyPage(ctx, draft) {
  const { name, canvas, elements } = draft.value;
  const { id: from, folder } = draft.saved;
  // Der eigene Entwurf der Vorlage bleibt liegen, die Rückfrage beim Verlassen entscheidet darüber.
  const bare = withoutMarks(elements);
  const copy = await api.post('/api/designs', { name: `Kopie von ${name}`.slice(0, 80), canvas, elements: bare.elements, folder: folder || undefined });
  undoBar({ text: `Kopie von „${shorten(name, 30)}“ angelegt.${bare.emptied ? ` ${EMPTIED}` : ''}`, undo: async () => { await api.delete(url`/api/designs/${copy.id}`); ctx.navigate(ctx.link('seiten', from)); } });
  ctx.navigate(ctx.link('seiten', copy.id, ...ctx.route.path.slice(1, 2)));
}
export async function renamePage(design) {
  const dialog = openDialog({ title: 'Seite umbenennen', body: (d) => { const name = textField({ label: 'Name der Seite', value: design.name, maxlength: 80 }); return form({ fields: [name], submit: 'Namen speichern', busy: 'Wird gespeichert', check: () => [!name.value.trim() && [name, 'Gib der Seite einen Namen.']], onSubmit: async () => { await api.patch(url`/api/designs/${design.id}`, { name: name.value.trim() }); d.close(true); } }); } });
  return dialog.result;
}

/** Alle Seiten; mit folderId der Inhalt eines Ordners. */
export async function listView(root, ctx, folderId = null) {
  const { signal } = ctx;
  const message = h('div', { class: 'stapel' });
  const area = h('div', { class: 'stapel' });
  root.append(message, area);
  let designs = [];
  let folders = [];
  let view = null;
  const selection = new Set();
  let focus = ctx.route.query.neu;

  const show = (design) => showNow({ show: { type: 'design', id: design.id }, until: null }, (s) => { fill(message, notice({ kind: s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', title: `Seite „${shorten(design.name, 40)}“`, text: s.text })); message.scrollIntoView({ block: 'nearest' }); }, { signal });
  const say = (kind, text) => fill(message, notice({ kind, text }));
  // Menüpunkte haben keinen eigenen Knopf für den Fehler, darum steht er oben.
  const act = (fn) => async () => { fill(message); try { await fn(); } catch (error) { say('error', error.message); } };

  // --- Ordner ---
  const nameOfPages = (ids) => (ids.length === 1 ? `„${shorten(designs.find((d) => d.id === ids[0])?.name || 'Seite', 40)}“` : plural(ids.length, 'Seite', 'Seiten'));
  const back = async (moves) => { for (const m of moves) await api.post('/api/page-folders/move', m); };
  const move = async (ids, folder, made) => {
    const before = undoMoves(designs, folders, ids);
    if (!made) await api.post('/api/page-folders/move', { pages: ids, folder: folder?.id || null });
    const text = folder ? `${nameOfPages(ids)} in „${shorten(folder.name, 30)}“ gelegt` : `${nameOfPages(ids)} aus dem Ordner genommen`;
    selection.clear();
    await refresh();
    undoBar({ text, undo: async () => { await back(before); if (made) await api.delete(url`/api/page-folders/${folder.id}`); fill(message); await refresh(); } });
  };
  const sortIn = async (ids) => {
    const choice = await moveDialog({ ids, designs, folders });
    if (choice) await move(ids, choice.folder, choice.made);
  };
  const newFolder = async () => {
    const folder = await nameDialog({ title: 'Neuer Ordner', submit: 'Ordner anlegen', save: (name) => api.post('/api/page-folders', { name, pages: [] }) });
    if (!folder) return;
    await refresh();
    say('success', `Ordner „${shorten(folder.name, 40)}“ angelegt. Lege Seiten über „In Ordner legen“ hinein.`);
  };
  const renameFolder = async () => {
    const { folder } = view;
    if (await nameDialog({ title: 'Ordner umbenennen', value: folder.name, submit: 'Namen speichern', save: (name) => api.patch(url`/api/page-folders/${folder.id}`, { name }) })) await refresh();
  };
  const removeFolder = async () => {
    const { folder, pages } = view;
    await api.delete(url`/api/page-folders/${folder.id}`);
    ctx.navigate(ctx.link('seiten'));
    undoBar({ text: `Ordner „${shorten(folder.name, 30)}“ gelöscht, die Seiten sind geblieben`, undo: async () => { const again = await api.post('/api/page-folders', { name: folder.name, pages: pages.map((p) => p.id) }); ctx.navigate(ctx.link('seiten', 'ordner', again.id)); } });
  };

  const connect = (kind, label) => button({ label, onClick: async () => { const { connectDialog } = await import('./verbinden.js'); connectDialog(kind); } });
  const header = () => {
    const folder = view?.folder;
    const add = button({ label: 'Neue Seite', icon: 'plus', kind: 'main', href: folderId ? ctx.link('seiten', 'neu', { ordner: folderId }) : ctx.link('seiten', 'neu') });
    const slides = button({ label: 'Neue Diashow', icon: 'images', onClick: async () => { const { slideshowPage } = await import('../diashow/launch.js'); await slideshowPage({ folder: folderId || undefined }); } });
    if (!can('POST /api/designs')) return ctx.setHeader({ title: folderId ? folder?.name || 'Ordner' : 'Seiten', back: folderId && { label: 'Alle Seiten', href: ctx.link('seiten') } });
    if (!folderId) return ctx.setHeader({ title: 'Seiten', actions: [slides, button({ label: 'Neuer Ordner', icon: 'folder-plus', onClick: newFolder }), add] });
    ctx.setHeader({ title: folder ? folder.name : 'Ordner', back: { label: 'Alle Seiten', href: ctx.link('seiten') }, actions: folder && [
      menu({ label: 'Ordner ändern', items: [{ label: 'Ordner umbenennen', icon: 'pencil', onSelect: act(renameFolder) }, { label: 'Ordner löschen', icon: 'trash-2', onSelect: act(removeFolder) }] }), slides, add] });
  };

  const bar = selectionBar({ selection, total: () => view?.pages.length || 0, onAll: (on) => { selection.clear(); if (on) for (const p of view.pages) selection.add(p.id); mark(); }, actions: () => [button({ label: 'In Ordner legen', icon: 'folder', kind: 'main', small: true, onClick: () => sortIn([...selection]) })] });
  const mark = () => {
    for (const cell of area.querySelectorAll('.pages-karte')) { const on = selection.has(cell.dataset.id); cell.classList.toggle('kachel--gewaehlt', on); const box = cell.querySelector('.kachel__wahl input'); if (box) box.checked = on; }
    bar.paint();
  };
  const pick = (id, on) => { if (on) selection.add(id); else selection.delete(id); mark(); };

  const cardFor = (design, queue) => {
    const open = ctx.link('seiten', design.id);
    const edit = can('PUT /api/designs/{id}') && !design.nur_zuhause;
    const view = panelView({ alt: 'Vorschau', mode: 'thumb' });
    queue.add(view, { design: design.id });
    const onFrame = frame.status?.shown?.page?.design === design.id;
    const items = [
      { label: 'In Ordner legen', icon: 'folder', onSelect: act(() => sortIn([design.id])) },
      edit && { label: 'Frei gestalten', icon: 'layout-dashboard', onSelect: () => ctx.navigate(ctx.link('seiten', design.id, 'gestalten')) },
      edit && { label: 'Umbenennen', icon: 'pencil', onSelect: act(async () => { if (await renamePage(design)) await refresh(); }) },
      edit && { label: 'Kopie anlegen', icon: 'copy', onSelect: act(async () => { const copy = await api.post(url`/api/designs/${design.id}/duplicate`); focus = copy.id; await refresh(); }) },
      !design.active && can('POST /api/designs/{id}/activate') && { label: 'Als Standardseite festlegen', icon: 'star', onSelect: act(async () => { const old = designs.find((d) => d.active); await api.post(url`/api/designs/${design.id}/activate`); await refresh(); say('success', `„${shorten(design.name, 40)}“ ist jetzt die Standardseite. Der Rahmen zeigt sie, wenn nichts anderes geplant ist.`); if (old) undoBar({ text: 'Standardseite geändert', undo: async () => { await api.post(url`/api/designs/${old.id}/activate`); fill(message); await refresh(); } }); }) },
      edit && { label: 'Als Vorlage speichern', icon: 'layout-dashboard', onSelect: act(async () => { const { templateNotice } = await import('./vorlage.js'); const [page, { names }] = await Promise.all([api.get(url`/api/designs/${design.id}`, { signal }), loadContext(signal)]); const done = await templateNotice(page, { names: { photos: names }, signal }); if (done) { fill(message, done); message.scrollIntoView({ block: 'nearest' }); } }) },
      can('GET /api/designs/{id}/file') && { label: 'Als Datei speichern', icon: 'download', onSelect: act(async () => { const { saveAsFile } = await import('./share.js'); await saveAsFile(design, { signal }); }) },
      edit && { label: 'Frühere Fassungen', icon: 'history', onSelect: () => ctx.navigate(ctx.link('seiten', design.id, 'verlauf')) },
      { label: 'Löschen', icon: 'trash-2', danger: true, onSelect: act(async () => { if (await deletePage(design, refresh)) await refresh(); }) },
    ].filter(Boolean);
    const inside = !folderId && folderOf(design, folders);
    // Während der Auswahl wählt ein Tippen auf das Bild aus, statt zu öffnen.
    const click = (e) => { if (selection.size) { e.preventDefault(); pick(design.id, !selection.has(design.id)); } };
    // Ziehen auf einen Ordner geht nur zusätzlich, der Weg für alle ist das Menü.
    const drag = (e) => e.dataTransfer.setData('text/x-seiten', JSON.stringify(selection.has(design.id) ? [...selection] : [design.id]));
    return h('li', { class: 'pages-karte', data: { id: design.id }, on: { dragstart: drag } },
      h(edit ? 'a' : 'div', { class: 'kachel__knopf', href: edit ? open : undefined, on: edit ? { click } : undefined }, h('span', { class: 'kachel__bild' }, view), h('span', { class: 'kachel__titel' }, design.name), h('span', { class: 'kachel__zusatz' }, design.nur_zuhause ? HOME_PAGE : inside ? `Im Ordner „${inside.name}“` : `Geändert ${dayTime(design.updated_at || design.created_at)}`)),
      can('POST /api/page-folders/move') && h('label', { class: 'kachel__wahl' }, h('input', { type: 'checkbox', aria: { label: `${design.name} auswählen` }, on: { change: (e) => pick(design.id, e.target.checked) } }), h('span', { aria: { hidden: 'true' } }, icon('check', { size: 18 }))),
      (onFrame || design.active) && h('span', { class: 'kachel__marken' }, onFrame && h('span', { class: 'marke' }, 'Jetzt auf dem Rahmen'), design.active && h('span', { class: 'marke' }, 'Standardseite')),
      can('POST /api/show_now') && h('div', { class: 'knopfreihe' }, button({ label: 'Jetzt zeigen', icon: 'send', small: true, onClick: () => show(design) }), can('DELETE /api/designs/{id}') && menu({ label: `Mehr zu ${shorten(design.name, 30)}`, items, small: true })));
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
    if (view.missing) return emptyState({ icon: 'folder', title: 'Diesen Ordner gibt es nicht mehr', text: 'Seine Seiten sind noch da.', action: button({ label: 'Alle Seiten ansehen', kind: 'main', href: ctx.link('seiten') }) });
    if (folderId && !view.pages.length) return emptyState({ icon: 'folder', title: 'Noch nichts in diesem Ordner', text: !can('POST /api/designs') ? null : 'Leg hier eine neue Seite an. Vorhandene Seiten holst du unter „Alle Seiten“ mit „In Ordner legen“ her.', action: can('POST /api/designs') && button({ label: 'Neue Seite', icon: 'plus', kind: 'main', href: ctx.link('seiten', 'neu', { ordner: folderId }) }) });
    if (!folderId && !designs.length && !folders.length) return emptyState({ icon: 'layout-dashboard', title: 'Noch keine Seiten', text: !can('POST /api/designs') ? 'Sobald es Seiten gibt, siehst du sie hier.' : 'Such dir eine Vorlage aus, zum Beispiel ein Foto mit Datum oder deinen Kalender.', action: can('POST /api/designs') && buttonRow(button({ label: 'Vorlage aussuchen', kind: 'main', href: ctx.link('seiten', 'neu') }), button({ label: 'Papierkorb ansehen', icon: 'trash-2', href: '#fotos/papierkorb?von=seiten' })) });
    const grid = view.pages.length && h('ul', { class: 'kacheln pages-liste', aria: { label: 'Seiten' } }, view.pages.map((d) => cardFor(d, queue)));
    queueMicrotask(mark);
    return h('div', { class: 'stapel' },
      view.tiles.length > 0 && h('ul', { class: 'kacheln pages-ordner', aria: { label: 'Ordner' } }, view.tiles.map((t) => folderTile(t, { href: ctx.link('seiten', 'ordner', t.id), queue, shownId, onDrop: (ids) => act(() => move(ids, t))() }))),
      view.tiles.length > 0 && grid && h('h2', null, 'Seiten ohne Ordner und im Einsatz'),
      grid, remote && mayChange() && !can('POST /api/designs') && h('p', { class: 'hinweis' }, 'Aktualisiere den Rahmen, dann kannst du Seiten auch von hier ändern.'), can('POST /api/designs') && !folderId && buttonRow(connect('kalender', 'Kalender verbinden'), connect('muell', 'Müllabfuhr verbinden'), button({ label: 'Papierkorb', icon: 'trash-2', kind: 'quiet', href: '#fotos/papierkorb?von=seiten' })), bar.el);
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
