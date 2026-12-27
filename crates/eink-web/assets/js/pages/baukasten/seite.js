// Eine Seite ausfüllen: neu aus einer Vorlage, neu aus dem Baukasten oder eine vorhandene.
// Vorschau bleibt immer sichtbar. Beim Baukasten kommen Aufteilung und Stil als weitere Schritte dazu.
import { remote } from '../../core/basis.js';
import { api, isAborted, url } from '../../core/api.js';
import { announce, fill, h, icon } from '../../core/dom.js';
import { textField } from '../../core/fields.js';
import { dayTime } from '../../core/format.js';
import { panelView } from '../../core/panel.js';
import { showNow } from '../../core/status.js';
import { hint, templateImage } from '../../core/thumbs.js';
import { button, confirmDialog, load, menu, notice, openDialog, problem, saveBar, skeleton, undoBar } from '../../core/ui.js';
import * as way from '../../core/way.js';
import { backToList } from '../back.js';
import { knownCalendars, loadContext, picture, putPage } from '../data.js';
import { copyPage, deletePage } from '../list.js';
import { answer, applyKnown, complete, everyYear, greet, questions, upcoming, usesPlaces, withSamples } from './felder.js';
import { questionField } from './fragen.js';
import { KINDS } from './inhalte.js';
import { LAYOUTS, canSplit, cellsOf, layoutBase, partners, where } from './raster.js';
import * as recipe from './rezept.js';
import { STYLES } from './stile.js';
import { template } from './vorlagen.js';
import { drawQr, withoutQr } from './wlan.js';

const BLANK = { width: 800, height: 480, background: '#FFFFFF' };
const STEPS = [['aufteilung', 'Aufteilung'], ['inhalte', 'Inhalte'], ['stil', 'Stil']];

/** Vorlagen mit `plan` gehören zu einem Anlass: Nach dem Anlegen bieten wir den Eintrag im Plan an (Schlüssel wie in plan/model.js, suggestion). */
const OCCASIONS = { geburtstag: 'zu einem Geburtstag', advent: 'zum Advent, vom 1. bis 24. Dezember', weihnachten: 'zu Weihnachten', silvester: 'zu Silvester und Neujahr', halloween: 'zu Halloween', ostern: 'zu Ostern', morgens: 'zum Morgen, täglich bis 11 Uhr', mittags: 'zum Mittag, täglich von 11 bis 14 Uhr', feierabend: 'zum Feierabend, montags bis freitags ab 16 Uhr', abends: 'zum Abend, täglich ab 18 Uhr', nachts: 'zur Nacht, täglich ab 21 Uhr', sonntag: 'zum Sonntag', wochenende: 'zum Wochenende' };

/** #seiten/neu/<vorlage> und #seiten/neu/baukasten */
export async function createView(root, ctx, id) {
  await ctx.loadCss(import.meta.url, './baukasten.css');
  const { ordner } = ctx.route.query;
  ctx.setHeader({ title: 'Neue Seite', back: { label: 'Alle Vorlagen', href: ctx.link('seiten', 'neu', ...(ordner ? [{ ordner }] : [])) } });
  await load(root, async (s) => {
    const [t, context] = await Promise.all([id === 'baukasten' ? { id, name: 'Meine Seite', canvas: BLANK, elements: null } : template(id, s), loadContext(s)]);
    if (!t) throw new Error('Diese Vorlage gibt es nicht mehr. Such dir eine andere aus.');
    const calendars = t.elements && !questions(t.elements).some((q) => q.kind === 'calendar') ? [] : await knownCalendars(s).catch(() => []);
    return { t, context, calendars };
  }, { signal: ctx.signal, placeholder: () => skeleton('bild'), render: ({ t, context, calendars }) => {
    const known = { place: context.place, state: context.state, calendar: calendars[0]?.url, photo: { first: context.photos[0]?.filename } };
    const elements = t.elements ? greet(applyKnown(upcoming(complete(t.elements)), known), context.quiet) : recipe.rebuild(recipe.start('gross-zwei', 'klar'), known);
    let made = null;
    const draft = ctx.draft({ key: `neu:${id}`, label: 'Neue Seite', value: { name: t.name, canvas: { ...t.canvas }, elements }, save: async (v) => { made = (await api.post('/api/designs', { name: v.name.trim() || t.name, canvas: v.canvas, elements: v.elements, folder: ordner })).id; } });
    return build(ctx, { draft, context, known, back: { label: 'Alle Vorlagen', href: ctx.link('seiten', 'neu', ...(ordner ? [{ ordner }] : [])) }, sample: t.elements && !t.own ? templateImage(t) : null, step: t.elements ? null : 'aufteilung', create: async (show) => {
      if (!draft.value.name.trim()) draft.set({ name: t.name });
      if (!(await draft.save())) throw draft.error;
      if (show) showNow({ show: { type: 'design', id: made }, until: null }).catch(() => {});
      ctx.navigate(ctx.link('seiten', made, { neu: show ? 'gezeigt' : 'ja', ...(t.plan ? { anlass: t.plan } : {}) }), { replace: true });
    } });
  } });
}
/** #seiten/<id>: vorhandene Seite. design ist schon geladen. */
export async function fillView(root, ctx, id, design) {
  await ctx.loadCss(import.meta.url, './baukasten.css');
  ctx.setHeader({ title: design.name, back: backToList(ctx) });
  await load(root, (s) => loadContext(s), { signal: ctx.signal, placeholder: () => skeleton('bild'), render: (context) => {
    const known = { place: context.place, state: context.state, photo: { first: context.photos[0]?.filename } };
    knownCalendars(ctx.signal).then((l) => { known.calendar = l[0]?.url; }, () => {});
    const draft = ctx.draft({ key: `seite:${id}`, label: `Seite „${design.name}“`, value: design, scope: `seiten/${id}/ausfuellen`, save: async (value) => {
      const now = await api.get(url`/api/designs/${id}`, { signal: ctx.signal });
      if (now.updated_at !== draft.saved.updated_at && !(await confirmDialog({ title: 'Diese Seite wurde woanders geändert', text: `Zuletzt ${dayTime(now.updated_at)}, an einem anderen Gerät oder in einem anderen Fenster. Speicherst du jetzt, gilt deine Fassung. Die andere bleibt unter „Frühere Fassungen“.`, confirm: 'Meine Fassung speichern' }))) throw Object.assign(new Error('abgebrochen'), { name: 'AbortError' });
      return putPage(id, value);
    } });
    return build(ctx, { id, draft, context, known });
  } });
}

function build(ctx, { id, back: up, draft, context, known, sample, step: first, create }) {
  const { signal } = ctx;
  const elements = () => draft.value.elements;
  const rec = () => recipe.read(elements());
  let step = first || 'inhalte'; let agreed = !id; let fields = new Map();
  const message = h('div', { class: 'stapel' }); const trouble = h('div'); const work = h('div', { class: 'bk-arbeit' });
  const say = (kind, text, title) => fill(message, notice({ kind, text, title }));

  /* --- Vorschau --- */
  const view = panelView({ alt: 'Vorschau der Seite', mode: 'bare' });
  let timer; let running; let at = null; // Vorschau einer anderen Tageszeit
  const preview = (wait = 250) => {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      running?.abort(); const mine = running = new AbortController(); const v = draft.value; view.dataset.arbeitet = 'ja';
      try { await picture({ inline: { ...v, id: (remote && id) || '', version: 2, elements: withSamples(v.elements) } }, { at: at || undefined, clientId: id ? `seite-${id}` : 'neue-seite', signal: mine.signal, onPicture: async (a) => { await view.show(a, { alt: `Vorschau der Seite „${v.name}“` }); fill(trouble); } }); } catch (error) { if (!isAborted(error) && !mine.signal.aborted) fill(trouble, problem(error, { title: 'Die Vorschau ist nicht aktuell', retry: () => preview(0) })); } finally { if (running === mine) delete view.dataset.arbeitet; }
    }, wait);
  };
  signal.addEventListener('abort', () => { clearTimeout(timer); running?.abort(); });
  if (sample) { const img = new Image(); img.onload = () => view.hint(img); img.src = sample; } else if (id) hint(view, { design: id }, { signal });

  /* Felder im Bild antippen führt zu ihren Fragen. */
  const spots = h('div', { class: 'bk-treffer' });
  view.overlay.append(spots);
  const drawSpots = () => {
    const r = rec(); let list;
    if (r) list = cellsOf(r.layout).map((c) => ({ ...c, label: `${KINDS[r.cells[c.id].kind].name}, ${where(c)}`, go: () => { setStep('inhalte'); jump(work.querySelector(`[data-feld="${c.id}"]`)); } }));
    else list = questions(elements()).filter((q) => !['place', 'state'].includes(q.kind)).map((q) => { const e = elements().filter((x) => q.ids.includes(x.id) && !x.rotation); if (!e.length) return null; const x = Math.min(...e.map((o) => o.x)); const y = Math.min(...e.map((o) => o.y)); return { x, y, w: Math.max(...e.map((o) => o.x + o.width)) - x, h: Math.max(...e.map((o) => o.y + o.height)) - y, label: q.ask || KINDS[q.kind]?.name || 'Feld', go: () => jump(fields.get(q.id)) }; }).filter(Boolean).sort((a, b) => b.w * b.h - a.w * a.h);
    fill(spots, list.map((s) => h('button', { type: 'button', class: 'bk-treffer__feld', aria: { label: `${s.label}: ändern` }, style: { '--x': `${s.x / 8}%`, '--y': `${s.y / 4.8}%`, '--w': `${s.w / 8}%`, '--h': `${s.h / 4.8}%` }, on: { click: s.go } })));
  };
  const jump = (el) => { if (!el) return; el.scrollIntoView({ block: 'start', behavior: 'auto' }); el.classList.add('bk-gemeint'); setTimeout(() => el.classList.remove('bk-gemeint'), 1600); el.querySelector('input:not([type=hidden]), textarea, select, button')?.focus({ preventScroll: true }); };

  /* --- Ändern --- */
  let dropUndo = () => {}; // „Rückgängig“ gilt nur bis zur nächsten Änderung, sonst ginge die mit verloren.
  const put = (q) => (value) => { dropUndo(); draft.set((d) => { const next = answer(d.elements, q, value); return { ...d, elements: q.kind === 'wifi' ? drawQr(next) : next }; }); q.value = value; preview(); };
  /** Umbauen setzt Lage und Aussehen neu. Handgemachtes wird vorher genannt. */
  const change = async (fn, { undo } = {}) => {
    if (!agreed) {
      const own = recipe.handmade(withoutQr(elements())); const parts = [own.changed && `${own.changed === 1 ? 'Ein Element hast' : `${own.changed} Elemente hast`} du selbst verschoben oder anders gestaltet, das wird zurückgesetzt.`, own.removed && `${own.removed === 1 ? 'Ein gelöschtes Element kommt' : `${own.removed} gelöschte Elemente kommen`} zurück.`, own.added && `${own.added === 1 ? 'Ein eigenes Element bleibt' : `${own.added} eigene Elemente bleiben`}, wo ${own.added === 1 ? 'es ist' : 'sie sind'}.`].filter(Boolean);
      if ((own.changed || own.removed) && !(await confirmDialog({ title: 'Die Seite neu anordnen?', text: `${parts.join(' ')} Deine Texte, Fotos und Kalender bleiben. Den jetzigen Stand findest du nach dem Speichern unter „Frühere Fassungen“.`, confirm: 'Neu anordnen', cancel: 'So lassen' }))) return;
      agreed = true;
    }
    dropUndo(); const before = draft.value;
    draft.set((d) => ({ ...d, elements: drawQr(recipe.rebuild(fn(recipe.read(d.elements)), known)) }));
    drawAll(); preview(80);
    if (undo) dropUndo = undoBar({ text: undo, undo: () => { draft.set(() => before); drawAll(); preview(0); } }).close;
  };

  /* --- Schritte --- */
  const steps = h('div', { class: 'bk-schritte', role: 'group', aria: { label: 'Schritte' } });
  const setStep = (name) => { if (step === name) return; step = name; drawAll(); };
  const drawSteps = () => fill(steps, STEPS.map(([key, label], i) => h('button', { type: 'button', class: 'bk-schritt', aria: { pressed: step === key }, on: { click: () => setStep(key) } }, h('span', { class: 'bk-schritt__zahl', aria: { hidden: 'true' } }, String(i + 1)), label)));
  const mini = (code, marked) => h('span', { class: 'bk-mini', aria: { hidden: 'true' } }, cellsOf(code).map((c) => h('span', { class: c.id === marked ? 'bk-mini__an' : undefined, style: { '--x': `${c.x / 8}%`, '--y': `${c.y / 4.8}%`, '--w': `${c.w / 8}%`, '--h': `${c.h / 4.8}%` } })));
  const forward = (label, to) => h('div', { class: 'bk-weiter' }, button({ label, icon: 'chevron-right', onClick: () => { setStep(to); scrollTo(0, 0); steps.querySelector('[aria-pressed=true]').focus({ preventScroll: true }); } }));
  const layouts = (r) => [h('ul', { class: 'bk-aufteilungen', aria: { label: 'Aufteilung' } }, Object.entries(LAYOUTS).map(([key, l]) => h('li', null, h('button', { type: 'button', aria: { pressed: layoutBase(r.layout) === key }, on: { click: async (e) => { await change((x) => recipe.setLayout(x, key)); announce(`${l.name} gewählt`); work.querySelectorAll('.bk-aufteilungen button')[Object.keys(LAYOUTS).indexOf(key)]?.focus({ preventScroll: true }); e.preventDefault(); } } }, mini(key), h('span', null, l.name))))),
    r.shelf.length > 0 && h('p', { class: 'feld__hinweis' }, `Gerade ohne Platz: ${r.shelf.map((c) => KINDS[c.kind].name).join(', ')}. Mit mehr Feldern kommt alles zurück.`), forward('Weiter zu den Inhalten', 'inhalte')];
  const styles = (r) => [h('ul', { class: 'bk-stile', aria: { label: 'Stil' } }, Object.entries(STYLES).map(([key, s]) => h('li', null, h('button', { type: 'button', aria: { pressed: r.style === key }, on: { click: async () => { await change((x) => recipe.setStyle(x, key)); announce(`Stil ${s.name} gewählt`); work.querySelector(`[data-stil="${key}"]`)?.closest('button').focus({ preventScroll: true }); } } }, h('span', { class: 'bk-probe', data: { stil: key }, aria: { hidden: 'true' } }, h('b', null, 'Aa'), h('i')), h('span', null, h('strong', null, s.name), h('small', null, s.about))))))];
  const chooseKind = async (cell, now) => {
    const groups = [...new Set(Object.values(KINDS).map((k) => k.group))];
    const kind = await openDialog({ title: `Was soll ${where(cell) === 'ganze Seite' ? 'auf der Seite' : where(cell)} stehen?`, wide: true, body: (d) => h('div', { class: 'stapel' }, groups.map((g) => [h('h3', null, g), h('div', { class: 'pages-arten' }, Object.entries(KINDS).filter(([, k]) => k.group === g).map(([key, k]) => h('button', { class: 'pages-art', type: 'button', aria: { pressed: key === now }, on: { click: () => d.close(key) } }, icon(k.icon), h('span', null, h('strong', null, k.name), h('small', null, k.about)))))])) }).result;
    if (kind && kind !== now) { await change((x) => recipe.setKind(x, cell.id, kind), { undo: `${KINDS[now].name} durch ${KINDS[kind].name} ersetzt` }); jump(work.querySelector(`[data-feld="${cell.id}"]`)); }
  };
  const ask = (list) => list.map((q) => { const el = questionField(q, { put: put(q), context, signal, moment: (t) => { if (t !== at) { at = t; preview(0); } }, el: () => elements().find((e) => e.id === q.ids[0])?.properties, redraw: () => { drawAll(); jump(fields.get(q.id)); } }); fields.set(q.id, el); return el; });
  const contents = (r) => {
    const all = questions(withoutQr(elements())); const cells = cellsOf(r.layout); const own = (c) => all.filter((q) => q.slot === `feld-${c.id}` && !['place', 'state'].includes(q.kind)); const used = new Set();
    const nodes = cells.map((c) => {
      const cell = r.cells[c.id]; const def = KINDS[cell.kind]; const mine = own(c); mine.forEach((q) => used.add(q)); const near = partners(r.layout, c.id); const others = cells.filter((o) => o.id !== c.id);
      const name = (o) => `${KINDS[r.cells[o.id].kind].name} (${where(o)})`;
      return h('section', { class: 'karte bk-feld', data: { feld: c.id }, aria: { label: `${def.name}, ${where(c)}` } },
        h('div', { class: 'bk-feld__kopf' }, mini(r.layout, c.id), h('h2', null, def.name, h('small', null, where(c))), button({ label: cell.kind === 'empty' ? 'Füllen' : 'Wechseln', small: true, onClick: () => chooseKind(c, cell.kind) }),
          (others.length > 0 || canSplit(r.layout)) && menu({ label: `Mehr zu ${def.name}, ${where(c)}`, small: true, items: [...others.map((o) => ({ label: `Tauschen mit ${name(o)}`, icon: 'repeat', onSelect: () => change((x) => recipe.swap(x, c.id, o.id), { undo: 'Felder getauscht' }) })), ...near.map((o) => ({ label: `Zusammenlegen mit ${name(o)}`, icon: 'square', onSelect: () => change((x) => recipe.mergeCells(x, c.id, o.id), { undo: 'Felder zusammengelegt' }) })), canSplit(r.layout) && { label: 'Zuletzt Zusammengelegtes teilen', icon: 'grid-3x3', onSelect: () => change(recipe.splitCells, { undo: 'Feld geteilt' }) }].filter(Boolean) })),
        mine.length > 0 && h('div', { class: 'stapel' }, ask(mine)));
    });
    const rest = all.filter((q) => !used.has(q));
    return [nodes, rest.length > 0 && h('section', { class: 'karte bk-feld', aria: { label: 'Für die ganze Seite' } }, h('h2', null, 'Für die ganze Seite'), h('div', { class: 'stapel' }, ask(rest))), forward('Weiter zum Stil', 'stil')];
  };
  const name = textField({ label: 'Name der Seite', value: draft.value.name, maxlength: 80, onChange: (v) => draft.set({ name: v }) });
  const drawWork = () => {
    fields = new Map(); const r = rec(); steps.hidden = !r;
    if (r) { drawSteps(); fill(work, step === 'aufteilung' ? layouts(r) : step === 'stil' ? styles(r) : contents(r)); return; }
    const list = questions(withoutQr(elements()));
    fill(work, h('section', { class: 'karte bk-feld', aria: { label: 'Ausfüllen' } }, h('h2', { class: 'nur-vorlesen' }, 'Ausfüllen'), list.length ? h('div', { class: 'stapel' }, ask(list)) : h('p', null, 'Hier gibt es nichts auszufüllen. Die Seite aktualisiert sich von selbst.')));
  };
  const drawAll = () => { drawWork(); drawSpots(); };

  /* --- Kopf, Speichern, Zeigen --- */
  const show = () => showNow({ show: { type: 'design', id }, until: null }, (s) => say(s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', s.text), { signal });
  let headState = '';
  const free = () => button({ label: 'Frei gestalten', icon: 'pencil', small: true, onClick: async () => { if (draft.dirty && !(await draft.save())) { if (draft.error) throw draft.error; return; } ctx.navigate(ctx.link('seiten', id, 'gestalten')); } });
  const asTemplate = async () => { try { const { templateNotice } = await import('../vorlage.js'); const done = await templateNotice(draft.value, { names: { photos: context.names, albums: context.albums }, signal }); if (done) { fill(message, done); message.scrollIntoView({ block: 'nearest' }); } } catch (error) { if (!isAborted(error)) fill(message, problem(error)); } };
  const head = () => {
    if (create) { ctx.setHeader({ title: 'Neue Seite', back: up, actions: [button({ label: 'Als Vorlage speichern', small: true, onClick: asTemplate })] }); return; } const key = `${draft.value.name}|${draft.dirty}`; if (key === headState) return; headState = key;
    ctx.setHeader({ title: draft.value.name || 'Seite', back: backToList(ctx), actions: [!draft.dirty && button({ label: 'Jetzt zeigen', icon: 'send', small: true, onClick: show }), free(), menu({ small: true, items: [
      { label: 'Frühere Fassungen', icon: 'history', onSelect: () => ctx.navigate(ctx.link('seiten', id, 'verlauf')) },
      { label: 'Als Vorlage speichern', icon: 'layout-dashboard', onSelect: asTemplate },
      { label: 'Kopie anlegen', icon: 'copy', onSelect: async () => { try { await copyPage(ctx, draft); } catch (error) { fill(message, problem(error)); } } },
      { label: 'Als Datei speichern', icon: 'download', onSelect: async () => { if (draft.dirty) { say('info', 'Speichere die Seite zuerst, sonst fehlen deine letzten Änderungen in der Datei.'); return; } try { await (await import('../share.js')).saveAsFile({ id, name: draft.saved.name }, { signal }); } catch (error) { fill(message, problem(error)); } } },
      { label: 'Seite löschen', icon: 'trash-2', danger: true, onSelect: async () => { try { if (await deletePage({ id, name: draft.saved.name, unsaved: draft.dirty }, () => ctx.navigate(ctx.link('seiten', id)))) { draft.discard(); draft.forget(); ctx.navigate(ctx.link('seiten')); } } catch (error) { fill(message, problem(error)); } } }] })] });
  };
  if (!create) draft.onChange(head);
  draft.onReset(() => { name.value = draft.value.name; drawAll(); preview(0); });
  const failed = h('div', { role: 'alert' });
  const foot = create
    ? h('div', { class: 'speicherleiste bk-anlegen' }, failed, h('div', { class: 'bk-anlegen__knoepfe' }, button({ label: 'Seite anlegen', kind: 'main', busy: 'Wird angelegt', onClick: () => create(false) }), button({ label: 'Anlegen und zeigen', icon: 'send', busy: 'Wird angelegt', onClick: () => create(true) })))
    : saveBar(draft, { extra: { label: 'Speichern und anzeigen', run: show } });

  if (context.loadError) say('warning', 'Ort, Fotos oder Alben ließen sich nicht laden. Du kannst sie später ergänzen.');
  const { neu, zurueck, anlass } = ctx.route.query; const season = neu && OCCASIONS[anlass]; const back = id && way.pending(id);
  if (zurueck) say('success', `Die Fassung von ${dayTime(zurueck)} ist wieder da.`);
  else if (back) fill(message, notice({ kind: 'info', title: 'Deine neue Seite ist da', text: 'Du kannst sie noch ändern oder gleich verwenden.', actions: button({ label: back.label, icon: 'check', kind: 'main', busy: 'Wird gespeichert', onClick: async () => { if (draft.dirty && !(await draft.save())) throw draft.error; ctx.navigate(way.finish({ show: { type: 'design', id } })); } }) }));
  else if (season) fill(message, notice({ kind: 'success', title: neu === 'gezeigt' ? 'Angelegt. Der Rahmen zeigt sie gleich.' : 'Angelegt', text: `Diese Seite passt ${season}. Im Plan kommt sie dann von selbst.`, actions: button({ label: 'In den Plan', icon: 'calendar-plus', onClick: async () => { if (anlass !== 'ostern') draft.set((d) => ({ ...d, elements: everyYear(d.elements) })); if (draft.dirty && !(await draft.save())) { if (draft.error) throw draft.error; return; } way.begin({ slot: 'neu', label: '', known: [], hash: `#plan/neu?vorlage=${anlass}` }); ctx.navigate(way.finish({ show: { type: 'design', id } })); } }) }));
  else if (neu) say('success', neu === 'gezeigt' ? 'Angelegt. Der Rahmen zeigt sie gleich.' : 'Angelegt. Mit „Jetzt zeigen“ kommt sie auf den Rahmen.');
  if (usesPlaces(elements()) && !context.place && !create) say('info', 'Für das Wetter fehlt noch dein Ort. Du findest die Frage unten.');
  drawAll(); head(); preview(0);
  return h('div', { class: 'bk' }, h('div', { class: 'bk-bild' }, view, trouble), h('div', { class: 'bk-seite' }, message, steps, work, h('section', { class: 'karte', aria: { label: 'Name' } }, name)), foot);
}
