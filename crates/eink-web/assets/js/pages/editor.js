// Freier Editor einer Seite. Hält Auswahl, Rückgängig und Vorschau zusammen; gerechnet wird in den reinen Modulen.
import { can } from '../core/basis.js';
import { EMPTIED, withoutMarks } from '../core/marken.js';
import { homeOnly } from './zuhause.js';
import * as way from '../core/way.js';
import { slideshowDialog } from '../diashow/dialog.js';
import { withPeek } from '../diashow/rotation.js';
import { backToList } from './back.js';
import { api, url } from '../core/api.js';
import { announce, fill, h, icon, randomId } from '../core/dom.js';
import { form, selectField, textField } from '../core/fields.js';
import { dayTime } from '../core/format.js';
import { showNow } from '../core/status.js';
import { hint } from '../core/thumbs.js';
import { button, confirmDialog, iconButton, load, menu, notice, openDialog, problem, saveBar, skeleton, undoBar } from '../core/ui.js';
import { fillIn, readGreeting, writeGreeting } from './tageszeit.js';
import { ELEMENTS, STATE_TEXT, VARIANTS, kindOf } from './catalog.js';
import { choosePhoto } from './choose.js';
import { knownCalendars, loadContext, picture, putPage } from './data.js';
import { hasCalendar } from './kalender.js';
import { endText, hasPickups } from '../core/pickups.js';
import { listed, todayHere } from '../core/format.js';
import { createInspector } from './inspector.js';
import { copyPage, deletePage } from './list.js';
import { held, insert, remember, takeFor } from './ablage.js';
import { check, fixAll } from './hilfe.js';
import { isGuided } from './baukasten/felder.js';
import { colorField } from './look.js';
import { move } from './geometry.js';
import * as model from './model.js';
import { createStage } from './stage.js';
import { photoProps } from './templates.js';
import { t, tn } from '../core/sprache.js';

export async function editorView(root, ctx, id) {
  const { signal } = ctx;
  ctx.setHeader({ title: t('Page'), back: backToList(ctx) });
  let clean = () => {};
  await load(root, async (s) => { const [design, context, fonts] = await Promise.all([api.get(url`/api/designs/${id}`, { signal: s }), loadContext(s), api.get('/api/media/fonts', { signal: s }).catch(() => ({ fonts: [] }))]); return { design, context, fonts: fonts.fonts }; }, {
    signal, placeholder: () => skeleton('bild'),
    render: (data) => { if (data.design.nur_zuhause) return homeOnly(ctx, data.design); const view = build(ctx, id, data); clean = view.dispose; return view.el; },
  });
  return { unmount: () => clean() };
}

function build(ctx, id, { design, context, fonts }) {
  const { signal } = ctx;
  const selection = new Set();
  let boxes = new Map();
  let moment = null; // Zeitpunkt für die Vorschau einer anderen Tageszeit
  const peek = new Map(); // Diashow-Feld -> Foto, das nur die Vorschau zeigt
  let multi = false; let grid = false; let mode = null;
  const draft = ctx.draft({
    key: `seite:${id}`, label: t('Page “{name}”', { name: design.name }), value: design,
    scope: `seiten/${id}/bearbeiten`, // auch der Wechsel zu den früheren Fassungen fragt nach
    save: async (value) => {
      const now = await api.get(url`/api/designs/${id}`, { signal });
      if (now.updated_at !== draft.saved.updated_at && !(await confirmDialog({ title: t('This page was changed somewhere else'), text: t('Last changed {updated_at}, on another device or in another window. If you save now, your version counts. The other one stays under “Earlier versions”.', { updated_at: dayTime(now.updated_at) }), confirm: t('Save my version') }))) throw Object.assign(new Error('abgebrochen'), { name: 'AbortError' });
      return putPage(id, value);
    },
  });
  const undo = model.createUndo(model.content(draft.saved));
  undo.push(model.content(draft.value)); // Entwurf von vorhin

  const ed = {
    id, signal, context, fonts, selection,
    elements: () => draft.value.elements,
    canvas: () => draft.value.canvas,
    selected: () => model.pick(draft.value.elements, selection),
    names: () => ({ photos: context.names, albums: context.albums }),
    name: (el) => model.nameOf(el, ed.names()),
    multi: () => multi, grid: () => grid, mode: () => mode, dirty: () => draft.dirty,
    box: (elId) => boxes.get(elId),
    problem: (elId) => STATE_TEXT[boxes.get(elId)?.state]?.level === 'warning' || ['hidden', 'missing_image'].includes(boxes.get(elId)?.state),
    /** Neuer Inhalt; key fasst schnelle Folgen zu einem Rückgängig-Schritt zusammen. */
    set(part, { key = null, from } = {}) {
      const next = model.withContent(draft.value, part);
      for (const x of next.elements) if (peek.has(x.id) && JSON.stringify(x.properties.source) !== JSON.stringify(ed.elements().find((y) => y.id === x.id)?.properties.source)) peek.delete(x.id);
      if (!undo.push(model.content(next), key)) { if (from !== 'fields') refresh(); return; }
      draft.set(() => next);
      refresh(from);
      preview();
    },
    setElements: (elements, options) => ed.set({ elements }, options),
    apply: (fn, options) => ed.setElements(model.update(ed.elements(), selection, fn), options),
    applyList: (fn, options) => ed.setElements(model.replace(ed.elements(), fn(ed.selected().filter((el) => !el.locked))), options),
    quiet: context.quiet,
    setMoment(at) { if (at === moment) return; moment = at; preview(0); },
    peek: (elId) => peek.get(elId),
    setPeek(elId, name) { if (name) peek.set(elId, name); else peek.delete(elId); preview(0); },
    /** Im Dialog hochgeladene Fotos und neue Alben kennt die Seite ab jetzt auch. */
    know({ photos, albums }) { context.photos = photos.filter((p) => !p.hidden); context.albums = albums; context.names = Object.fromEntries(photos.map((p) => [p.filename, p.original_name || p.filename])); },
    commit: (changed) => ed.setElements(model.replace(ed.elements(), changed)),
    nudge: (dx, dy) => ed.applyList((list) => list.map((el) => move(el, dx, dy)), { key: 'schieben' }),
    select(ids, { add = false, toggle = false } = {}) {
      const before = [...selection].join();
      if (toggle) for (const x of ids) { if (!selection.delete(x)) selection.add(x); } else { if (!add) selection.clear(); for (const x of ids) selection.add(x); }
      if ([...selection].join() === before) return;
      if (peek.size) { peek.clear(); preview(0); }
      const chosen = ed.selected();
      announce(!chosen.length ? t('Nothing selected') : chosen.length === 1 ? t('{name} selected', { name: ed.name(chosen[0]) }) : t('{length} elements selected', { length: chosen.length }));
      refresh();
    },
    editText(elId) { if (!selection.has(elId)) ed.select([elId]); inspector.openText(); },
    async setFramePlace(place) {
      const before = context.place;
      await api.patch('/api/prefs', { place });
      context.place = place;
      ed.setElements(model.movePlace(ed.elements(), before, place));
      refresh();
    },
    /** Ändert die Auswahl als einen Schritt und bietet an, genau ihn zurückzunehmen. */
    applyUndo(fn, text) { const before = model.content(draft.value); ed.apply(fn); offerUndo(before, text); },
    /** Nach einer Änderung, die nicht auf der Seite steht (Liste der Geburtstage). */
    repaint() { preview(); },
    act(what) {
      const ids = [...selection];
      const list = ed.selected();
      if (!ids.length) return;
      if (what === 'duplicate') { const r = model.duplicate(ed.elements(), ids, randomId); const bare = withoutMarks(r.elements.filter((x) => r.ids.includes(x.id))); if (bare.emptied) { r.elements = model.replace(r.elements, bare.elements); say(notice({ kind: 'info', text: EMPTIED })); } selection.clear(); for (const x of r.ids) selection.add(x); ed.setElements(r.elements); announce(t('Copy made')); }
      if (what === 'remove') {
        const r = model.remove(ed.elements(), ids);
        const gone = ids.length - r.locked.length;
        if (!gone) { say(notice({ kind: 'info', text: t('Locked elements can’t be deleted. Unlock them first.') })); return; }
        const text = gone === 1 ? t('{x1} deleted', { x1: ed.name(list.find((el) => !r.locked.includes(el.id))) }) : t('{gone} elements deleted', { gone });
        selection.clear(); for (const x of r.locked) selection.add(x);
        ed.setElements(r.elements);
        const state = JSON.stringify(model.content(draft.value));
        undoBar({ text, undo: () => { if (JSON.stringify(model.content(draft.value)) === state) step('undo'); else ed.setElements([...ed.elements(), ...list.filter((el) => !r.locked.includes(el.id))]); } });
      }
      if (what === 'elsewhere') { copyElsewhere(list); return; }
      if (what === 'lock') { const on = !list.every((el) => el.locked); ed.apply((el) => ({ ...el, locked: on })); announce(on ? t('Locked') : t('Unlocked')); }
      if (what === 'hide') { const on = list.every((el) => !model.isVisible(el)); ed.apply((el) => ({ ...el, visible: on })); announce(on ? t('Shown') : t('Hidden')); }
      if (['up', 'down', 'front', 'back'].includes(what)) ed.setElements(model.reorder(ed.elements(), ids, what));
    },
  };
  const step = (direction) => {
    if (direction === 'undo' ? !undo.canUndo : !undo.canRedo) return;
    const state = undo[direction]();
    draft.set((d) => model.withContent(d, state));
    for (const x of [...selection]) if (!state.elements.some((el) => el.id === x)) selection.delete(x);
    refresh(); preview();
    announce(direction === 'undo' ? t('Undone') : t('Redone'));
  };

  /* --- Vorschau vom Rahmen --- */
  const trouble = h('div');
  const working = h('span', { class: 'pages-arbeitet', hidden: true }, t('Drawing'));
  let timer; let running;
  const preview = (wait = 250) => {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      if (stage.busy) { preview(); return; }
      running?.abort();
      const mine = running = new AbortController();
      const sent = draft.value;
      const slow = setTimeout(() => { working.hidden = false; }, 400);
      try {
        await picture({ inline: peek.size ? { ...sent, elements: withPeek(sent.elements, peek) } : sent }, { at: moment || undefined, mode: mode || undefined, clientId: `seite-${id}`, signal: mine.signal, onPicture: async (a) => {
          await stage.view.show(a, { alt: t('Page “{name}”', { name: sent.name }) });
          if (mine.signal.aborted) return;
          if (!mode) { mode = a.mode; own = a.mode; drawMode(); }
          const before = JSON.stringify([...boxes]);
          // "hidden" heißt nur: keine Daten. Steht dafür ein eigener Text da, ist alles, wie es soll.
          const ownText = new Set(sent.elements.filter((x) => x.properties?.whenEmpty === 'text' && x.properties.emptyText).map((x) => x.id));
          boxes = new Map(a.boxes.map((b) => [b.id, b.state === 'hidden' && ownText.has(b.id) ? { ...b, state: 'ok' } : b]));
          fill(trouble); stage.pictured(sent.elements); stage.draw(); drawHints();
          if (JSON.stringify([...boxes]) !== before) inspector.follow();
        } });
      } catch (error) {
        if (error.kind === 'aborted' || mine.signal.aborted) return;
        fill(trouble, problem(error, { title: t('The picture isn’t up to date'), retry: () => preview(0) }));
      } finally { clearTimeout(slow); if (running === mine) working.hidden = true; }
    }, wait);
  };
  signal.addEventListener('abort', () => { clearTimeout(timer); running?.abort(); });

  /* --- Umschalter der Displayart --- */
  let own = 'mono';
  const modeBox = h('div', { class: 'pages-modus', role: 'group', aria: { label: t('Preview for') }, hidden: true });
  const drawMode = () => {
    const other = own === 'color6' ? 'mono' : 'color6';
    const names = { mono: t('Black and white'), gray4: t('Grayscale'), color6: t('Color') };
    const list = own === 'color6' ? [other, own] : [own, other];
    modeBox.hidden = false;
    fill(modeBox, h('span', { class: 'pages-modus__name' }, t('Preview')), list.map((m) => h('button', { class: 'knopf knopf--klein', type: 'button', aria: { pressed: m === mode }, on: { click: () => { mode = m; drawMode(); refresh(); preview(0); } } }, names[m])));
  };

  /* --- Bausteine der Ansicht --- */
  const stage = createStage(ed);
  const inspector = createInspector(ed);
  const say = (...nodes) => fill(message, nodes);
  const message = h('div', { class: 'stapel pages-meldungen' });
  const undoButton = iconButton({ label: t('Undo'), icon: 'undo-2', kind: 'plain', onClick: () => step('undo') });
  const redoButton = iconButton({ label: t('Redo'), icon: 'redo-2', kind: 'plain', onClick: () => step('redo') });
  const zoomButton = iconButton({ label: t('Zoom in'), icon: 'zoom-in', kind: 'plain', onClick: () => { const on = stage.toggleZoom(); zoomButton.setAttribute('aria-pressed', String(on)); } });
  const toggle = (label, symbol, get, set) => { const b = h('button', { class: 'knopf knopf--klein', type: 'button', aria: { pressed: get() }, on: { click: () => { set(!get()); b.setAttribute('aria-pressed', String(get())); refresh(); } } }, icon(symbol, { size: 20 }), label); return b; };
  const gridButton = toggle(t('Grid'), 'grid-3x3', () => grid, (v) => { grid = v; });
  const multiButton = toggle(t('Select several'), 'check', () => multi, (v) => { multi = v; if (!v && selection.size > 1) selection.clear(); });
  const add = button({ label: t('Add'), icon: 'plus', kind: 'plain', onClick: () => { chooseElement(); } });
  const pasteButton = button({ label: t('Paste'), icon: 'copy', onClick: () => { const copy = held(); if (copy) announce(t('{copy} pasted', { copy: place(copy) })); } });
  const tools = h('div', { class: 'pages-werkzeug', role: 'toolbar', aria: { label: t('Edit') } }, add, pasteButton, undoButton, redoButton, zoomButton, working);
  const hints = h('div', { class: 'stapel' });
  /** Ändert die Elemente als einen Schritt; "Rückgängig" nimmt genau ihn zurück. */
  const mend = (fn, text) => {
    const before = model.content(draft.value);
    ed.setElements(fn(ed.elements()));
    offerUndo(before, text);
  };
  const offerUndo = (before, text) => {
    const after = JSON.stringify(model.content(draft.value));
    undoBar({ text, undo: () => { if (JSON.stringify(model.content(draft.value)) === after) step('undo'); else ed.set(before); } });
  };
  const drawHints = () => {
    const help = check(ed.elements(), ed.canvas(), boxes);
    const list = ed.elements().filter(model.isVisible).map((el) => {
      const state = boxes.get(el.id); const info = STATE_TEXT[state?.state];
      const text = model.usesPlace(el) && model.placeState(el, context.place) === 'none' ? t('No place yet. Set one under “Content”.') : kindOf(el) === 'widget_calendar' && !hasCalendar(el.properties) ? t('No calendar connected yet. Tap here and connect one under “Content”.') : kindOf(el) === 'widget_pickups' && !hasPickups(el.properties) ? t('No trash calendar yet. Tap here and connect one under “Content”.') : kindOf(el) === 'widget_pickups' && endText(el.properties, state, todayHere()) ? endText(el.properties, state, todayHere()) : el.properties.source && !context.photos.length ? t('No photos on the frame yet. They show up here as soon as you add some.') : info?.level === 'warning' ? info.text(state, el) : null;
      return text && !(state?.state === 'truncated' && help.some((x) => x.rule === 'abgeschnitten' && x.ids[0] === el.id)) && { ids: [el.id], name: ed.name(el), text };
    }).filter(Boolean);
    list.push(...help.map((x) => ({ ...x, name: x.ids.length > 2 ? t('{length} elements', { length: x.ids.length }) : listed(x.ids.map((i) => ed.name(ed.elements().find((el) => el.id === i)))) })));
    // Ein Umbau zeichnet die Liste neu; der Fokus soll danach nicht verloren sein.
    const solve = (fn, text) => () => { mend(fn, text); (hints.querySelector('.knopf') || undoButton).focus({ preventScroll: true }); };
    const away = context.place?.lat !== undefined ? model.otherPlaces(ed.elements(), context.place) : [];
    fill(hints,
      list.length > 0 && h('div', { class: 'pages-hinweise' }, h('h2', null, tn(list.length, '{n} note', '{n} notes')), h('ul', null, list.map(({ ids, name, text, label, fix }) => h('li', null, h('button', { class: 'pages-hinweis', type: 'button', on: { click: () => { ed.select(ids); stage.el.scrollIntoView({ block: 'nearest' }); } } }, icon('triangle-alert', { size: 20 }), h('span', null, h('strong', null, name), h('small', null, text))), fix && button({ label, small: true, onClick: solve(fix, t('Fixed')) })))),
        help.length > 1 && button({ label: t('Fix all'), small: true, onClick: solve((all) => fixAll(all, ed.canvas(), boxes), t('{length} issues fixed', { length: help.length })) })),
      away.length > 0 && notice({ kind: 'info', title: t('This shows a different place from the frame’s'), text: t('{names}. The frame is in {place}.', { names: away.map((el) => ed.name(el)).join(', '), place: context.place.name }), actions: button({ label: t('Use {name} everywhere', { name: context.place.name }), small: true, onClick: () => ed.setElements(model.update(ed.elements(), away.map((el) => el.id), (el) => model.followPlace(el, context.place))) }) }));
  };

  /* Ebenen: vorn zuerst, wie man sie sieht */
  const layers = h('ul', { class: 'pages-ebenen', aria: { label: t('Elements, frontmost first') } });
  const drawLayers = () => {
    const order = model.paintOrder(ed.elements()).reverse();
    const act = (el, what) => () => { const keep = [...selection]; selection.clear(); selection.add(el.id); ed.act(what); selection.clear(); for (const x of keep) selection.add(x); refresh(); };
    fill(layers, order.map((el, i) => h('li', { class: `pages-ebene${selection.has(el.id) ? ' pages-ebene--an' : ''}`, data: { id: el.id } },
      h('button', { class: 'pages-ebene__name', type: 'button', aria: { pressed: selection.has(el.id) }, on: { click: (e) => ed.select([el.id], { toggle: multi || e.shiftKey || e.ctrlKey || e.metaKey }) } }, icon(ELEMENTS[kindOf(el)]?.icon || 'square', { size: 20 }), h('span', null, ed.name(el), (!model.isVisible(el) || el.locked) && h('small', null, [!model.isVisible(el) && t('hidden'), el.locked && t('locked')].filter(Boolean).join(', ')))),
      h('span', { class: 'pages-ebene__knoepfe' },
        i > 0 ? iconButton({ label: t('{el}: bring forward', { el: ed.name(el) }), icon: 'arrow-up', onClick: act(el, 'up') }) : h('span'),
        i < order.length - 1 ? iconButton({ label: t('{el}: send backward', { el: ed.name(el) }), icon: 'arrow-down', onClick: act(el, 'down') }) : h('span')))));
    if (!order.length) fill(layers, h('li', { class: 'pages-ebenen__leer' }, t('The page is still empty. Tap “Add”.')));
  };
  const pageFields = h('div', { class: 'felder' });
  const drawPage = () => {
    const name = textField({ label: t('Page name'), value: draft.value.name, maxlength: 80, onChange: (v) => { if (!v.trim()) name.setError(t('Give the page a name.')); else ed.set({ name: v }, { key: 'name', from: 'fields' }); } });
    fill(pageFields, name, colorField({ label: t('Background'), value: draft.value.canvas.background || '#FFFFFF', onChange: (v) => ed.set({ canvas: { ...draft.value.canvas, background: v } }, { from: 'fields' }) }));
  };
  const page = h('div', { class: 'pages-seite' }, h('div', { class: 'karte' }, h('h2', null, t('Elements')), h('p', { class: 'feld__hinweis' }, t('The top one is in front. Tap one to change it.')), layers), h('div', { class: 'karte' }, h('h2', null, t('Page')), pageFields));

  const refresh = (from) => {
    const some = selection.size > 0;
    el.classList.toggle('pages-editor--auswahl', some);
    undoButton.disabled = !undo.canUndo; redoButton.disabled = !undo.canRedo;
    stage.draw(); drawLayers(); drawHints(); head();
    if (from === 'fields') { inspector.follow(); return; }
    inspector.show();
    // Am Handy liegt das Blatt über der unteren Hälfte; das Bild gehört dann nach oben.
    if (some && !hadSelection && matchMedia('(max-width: 1099px)').matches) scrollTo(0, el.getBoundingClientRect().top + scrollY);
    hadSelection = some;
    drawPage();
  };

  const chooseElement = async () => {
    const groups = [...new Set(Object.values(ELEMENTS).map((x) => x.group))];
    const picked = await openDialog({ title: t('What would you like to add?'), wide: true, body: (d) => h('div', { class: 'stapel' }, groups.map((g) => [h('h3', null, g), h('div', { class: 'pages-arten' }, [...Object.entries(ELEMENTS), ...Object.entries(VARIANTS)].filter(([, x]) => x.group === g).map(([key, x]) => h('button', { class: 'pages-art', type: 'button', on: { click: () => d.close(key) } }, icon(x.icon), h('span', null, h('strong', null, x.name), h('small', null, x.about)))))])) }).result;
    if (picked) await addElement(picked);
  };
  const addElement = async (picked) => {
    const type = VARIANTS[picked]?.type || picked;
    let props = {};
    if (picked === 'diashow') { const p = await slideshowDialog({ title: t('Add slideshow'), submit: t('Insert slideshow'), empty: true }); if (!p) return; ed.know(p); props = photoProps({ album: p.album, first: p.first, everyMinutes: p.every, order: p.order }); }
    if (picked === 'gruss') { const start = model.create('text', [], ed.canvas(), randomId); props = writeGreeting(start, fillIn({ ...readGreeting(start, { quiet: ed.quiet }), mode: 'parts', text: '' })).properties; props.fontSize = 48; }
    if (picked === 'zaehler') props = model.sinceProps();
    if (picked === 'image') { const p = await choosePhoto(context); if (!p) return; props = photoProps(p); }
    if (type === 'widget_calendar') { const known = await knownCalendars(signal).catch(() => []); const first = model.calendarsIn([draft.value])[0] || known[0]; if (first) props.icalUrl = first.url; }
    if (type === 'widget_holidays' && context.state) props.state = context.state;
    let made = model.create(type, ed.elements(), ed.canvas(), randomId, props);
    if (picked === 'gruss') made = { ...made, x: Math.round((ed.canvas().width - 460) / 2), width: 460, height: 130 };
    if (type === 'image' && !props.source) made = model.setProps(made, { source: undefined });
    if (model.usesPlace(made) && context.place) made = model.followPlace(made, context.place);
    selection.clear(); selection.add(made.id);
    inspector.openTab('content');
    ed.setElements([...ed.elements(), made]);
    announce(t('{name} added', { name: (VARIANTS[picked] || ELEMENTS[type]).name }));
  };

  /* --- Anzeigen auf dem Rahmen --- */
  const showOnFrame = () => showNow({ show: { type: 'design', id }, until: null }, (s) => say(notice({ kind: s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', text: s.text })), { signal });
  let headState = '';
  const head = () => {
    const key = `${draft.value.name}|${draft.dirty}`;
    if (key === headState) return;
    headState = key;
    ctx.setHeader({ title: draft.value.name || t('Page'), back: backToList(ctx), actions: [
      !draft.dirty && button({ label: t('Show now|page'), icon: 'send', small: true, onClick: showOnFrame }),
      isGuided(draft.saved.elements) && button({ label: t('Change content'), icon: 'pencil', small: true, onClick: async () => { if (draft.dirty && !(await draft.save())) { if (draft.error) throw draft.error; return; } ctx.navigate(ctx.link('seiten', id, 'ausfuellen')); } }),
      menu({ small: true, items: [
        { label: t('Earlier versions'), icon: 'history', onSelect: () => ctx.navigate(ctx.link('seiten', id, 'verlauf')) },
        { label: t('Save as template'), icon: 'layout-dashboard', onSelect: async () => { try { await asTemplate(); } catch (error) { say(problem(error)); } } },
        { label: t('Make a copy'), icon: 'copy', onSelect: async () => { try { await copyPage(ctx, draft); } catch (error) { say(problem(error)); } } },
        can('GET /api/designs/{id}/file') && { label: t('Save as file'), icon: 'download', onSelect: async () => { if (draft.dirty) { say(notice({ kind: 'info', text: t('Save the page first, or your latest changes will be missing from the file.') })); return; } try { const { saveAsFile } = await import('./share.js'); await saveAsFile({ id, name: draft.saved.name }, { signal: ctx.signal }); } catch (error) { say(problem(error)); } } },
        { label: t('Delete page'), icon: 'trash-2', danger: true, onSelect: async () => { try { if (await deletePage({ id, name: draft.saved.name, unsaved: draft.dirty }, () => ctx.navigate(ctx.link('seiten', id)))) { draft.discard(); draft.forget(); ctx.navigate(ctx.link('seiten')); } } catch (error) { say(problem(error)); } } }].filter(Boolean) })] });
  };
  const bar = saveBar(draft, { extra: { label: t('Save and show'), run: showOnFrame } });

  /* --- Kopieren zwischen Seiten --- */
  const drawPaste = () => { pasteButton.hidden = !held(); };
  const copyElsewhere = async (list) => {
    try {
      const { designs } = await api.get('/api/designs', { signal }); const others = designs.filter((d) => d.id !== id);
      if (!others.length) { say(notice({ kind: 'info', text: t('There is no other page yet.') })); return; }
      await openDialog({ title: list.length === 1 ? t('Copy element to another page') : t('Copy {length} elements to another page', { length: list.length }), body: (d) => { const to = selectField({ label: t('To which page?'), value: others[0].id, options: others.map((x) => ({ value: x.id, label: x.name })) }); return form({ fields: [to], submit: t('Copy and open page'), onSubmit: () => { remember({ from: id, elements: list, to: to.value }); d.close(); ctx.navigate(ctx.link('seiten', to.value, 'gestalten')); } }); } }).result;
    } catch (error) { if (error.kind !== 'aborted') say(problem(error)); }
  };
  const asTemplate = async (replace) => {
    const { saveAsTemplate, templateNotice } = await import('./vorlage.js');
    const options = { names: ed.names(), replace, signal };
    if (!replace) { const done = await templateNotice(draft.value, options); if (done) say(done); return; }
    // Diese Seite war nur zum Ändern der Vorlage da.
    const made = await saveAsTemplate(draft.value, options); if (!made) return;
    draft.discard(); draft.forget();
    await api.delete(`${url`/api/designs/${id}`}?force=true`);
    ctx.navigate(ctx.link('seiten', 'neu', { meine: made.id }));
  };

  /* --- Tastatur --- */
  const keys = (event) => {
    if (signal.aborted || document.querySelector('dialog[open]')) return;
    const typing = event.target.closest?.('input:not([type=radio]):not([type=checkbox]):not([type=range]), textarea, select');
    const cmd = event.ctrlKey || event.metaKey;
    const key = event.key.toLowerCase();
    const run = (fn) => { event.preventDefault(); fn(); };
    if (cmd && key === 's') { run(() => { if (draft.dirty) draft.save(); }); return; }
    if (typing) { if (key === 'escape') event.target.blur(); return; }
    if (cmd && key === 'z') run(() => step(event.shiftKey ? 'redo' : 'undo'));
    else if (cmd && key === 'y') run(() => step('redo'));
    else if (cmd && key === 'a') run(() => ed.select(ed.elements().filter((x) => model.isVisible(x) && !x.locked).map((x) => x.id)));
    else if (!selection.size) return;
    else if (cmd && key === 'd') run(() => ed.act('duplicate'));
    else if (cmd && key === 'c') { remember({ from: id, elements: ed.selected() }); drawPaste(); }
    else if (key === 'escape') run(() => { if (stage.busy) stage.cancel(); else ed.select([]); });
    else if ((key === 'delete' || key === 'backspace') && !cmd) run(() => ed.act('remove'));
    else if (event.key.startsWith('Arrow') && !cmd && !event.target.closest('[role=tablist], [role=menu], input')) { const n = event.shiftKey ? 10 : 1; run(() => ed.nudge(...{ ArrowLeft: [-n, 0], ArrowRight: [n, 0], ArrowUp: [0, -n], ArrowDown: [0, n] }[event.key])); }
  };
  const place = (copy) => {
    const r = insert(ed.elements(), copy.elements, randomId, { otherPage: copy.from !== id });
    const bare = withoutMarks(r.elements.filter((x) => r.ids.includes(x.id)));
    if (bare.emptied) { r.elements = model.replace(r.elements, bare.elements); say(notice({ kind: 'info', text: EMPTIED })); }
    selection.clear(); for (const x of r.ids) selection.add(x);
    ed.setElements(r.elements);
    // Noch einmal einfügen setzt die nächste Kopie wieder ein Stück weiter.
    remember({ from: id, elements: r.elements.filter((x) => r.ids.includes(x.id)) }); drawPaste();
    return tn(r.ids.length, '{n} element', '{n} elements');
  };
  const paste = (event) => { const copy = held(); if (!copy || event.target.closest?.('input, textarea') || document.querySelector('dialog[open]')) return; event.preventDefault(); announce(t('{copy} pasted', { copy: place(copy) })); };
  document.addEventListener('keydown', keys);
  document.addEventListener('paste', paste);

  draft.onReset(() => { if (undo.push(model.content(draft.value))) { refresh(); preview(); } });
  draft.onChange(() => { head(); inspector.follow(); });

  const flat = h('div', { class: 'pages-flaeche' }, tools, stage.el);
  let hadSelection = false;
  const el = h('div', { class: 'pages-editor' },
    flat,
    h('div', { class: 'pages-unter' }, h('div', { class: 'pages-ansicht' }, modeBox, gridButton, multiButton), trouble, message, hints),
    h('div', { class: 'pages-neben' }, inspector.el, page), bar);
  if (context.loadError) say(notice({ kind: 'warning', text: t('Place, photos or albums couldn’t be loaded. You can still design.') }));
  if (ctx.route.query.zurueck) say(notice({ kind: 'success', text: t('The version from {zurueck} is back.', { zurueck: dayTime(ctx.route.query.zurueck) }) }));
  hint(stage.view, { design: id }, { signal });
  drawPaste();
  refresh();
  preview(0);
  const brought = takeFor(id);
  if (brought) { const before = model.content(draft.value); const n = place(brought); offerUndo(before, t('{n} pasted', { n })); }
  const { vorlage, dazu } = ctx.route.query;
  // Von „Kalender verbinden“: das Element ergänzen, beim Neuladen nicht noch einmal.
  if (Object.hasOwn(ELEMENTS, dazu || '')) {
    const there = ed.elements().find((x) => kindOf(x) === dazu && model.isVisible(x));
    if (there) { inspector.openTab('content'); ed.select([there.id]); } else addElement(dazu).catch((error) => { say(problem(error)); });
  }
  if (vorlage) say(notice({ kind: 'info', title: t('You’re changing your template'), text: t('Design it here, then save it as a template. This draft disappears afterward.'), actions: button({ label: t('Save template'), small: true, onClick: () => asTemplate(vorlage) }) }));
  // Aus einer Auswahl heraus angelegt: Hier geht es dorthin zurück.
  const back = way.pending(id);
  const again = back && h('div', { class: 'stapel' }, notice({ kind: 'info', title: t('Your new page is ready'), text: t('You can still change it or use it right away.'), actions: button({ label: back.label, icon: 'check', kind: 'main', busy: t('Saving'), onClick: async () => {
    if (draft.dirty && !(await draft.save())) throw draft.error;
    ctx.navigate(way.finish({ show: { type: 'design', id } }));
  } }) }));
  return { el: again ? h('div', { class: 'stapel' }, again, el) : el, dispose() { document.removeEventListener('keydown', keys); document.removeEventListener('paste', paste); stage.dispose(); } };
}
