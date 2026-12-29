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
import { knownCalendars, loadContext, pageMaker, pageSaver, picture } from '../data.js';
import { alike, settle } from '../entwurf.js';
import { copyPage, deletePage } from '../list.js';
import { answer, applyKnown, complete, everyYear, greet, questions, upcoming, usesPlaces, withSamples } from './felder.js';
import { questionField } from './fragen.js';
import { KINDS } from './inhalte.js';
import { LAYOUTS, canSplit, cellsOf, layoutBase, partners, where } from './raster.js';
import * as recipe from './rezept.js';
import { STYLES } from './stile.js';
import { template } from './vorlagen.js';
import { drawQr, withoutQr } from './wlan.js';
import { t, tn } from '../../core/sprache.js';

const BLANK = { width: 800, height: 480, background: '#FFFFFF' };
const STEPS = [['aufteilung', t('Layout')], ['inhalte', t('Content|step')], ['stil', t('Style')]];

/** Vorlagen mit `plan` gehören zu einem Anlass: Nach dem Anlegen bieten wir den Eintrag im Plan an (Schlüssel wie in plan/model.js, suggestion). */
const OCCASIONS = { geburtstag: t('for a birthday'), advent: t('for Advent, 1 to 24 December'), weihnachten: t('for Christmas'), silvester: t('for New Year’s Eve and New Year'), halloween: t('for Halloween'), ostern: t('for Easter'), morgens: t('for mornings, daily until 11:00'), mittags: t('for midday, daily from 11:00 to 14:00'), feierabend: t('for after work, Monday to Friday from 16:00'), abends: t('for evenings, daily from 18:00'), nachts: t('for nights, daily from 21:00'), sonntag: t('for Sundays'), wochenende: t('for the weekend') };

/** #seiten/neu/<vorlage> und #seiten/neu/baukasten */
export async function createView(root, ctx, id) {
  await ctx.loadCss(import.meta.url, './baukasten.css');
  const { ordner } = ctx.route.query;
  ctx.setHeader({ title: t('New page'), back: { label: t('All templates'), href: ctx.link('seiten', 'neu', ...(ordner ? [{ ordner }] : [])) } });
  await load(root, async (s) => {
    const [tpl, context] = await Promise.all([id === 'baukasten' ? { id, name: t('My page'), canvas: BLANK, elements: null } : template(id, s), loadContext(s)]);
    if (!tpl) throw new Error(t('This template no longer exists. Please pick another one.'));
    const calendars = tpl.elements && !questions(tpl.elements).some((q) => q.kind === 'calendar') ? [] : await knownCalendars(s).catch(() => []);
    return { tpl, context, calendars };
  }, { signal: ctx.signal, placeholder: () => skeleton('bild'), render: ({ tpl, context, calendars }) => {
    const known = { place: context.place, state: context.state, calendar: calendars[0]?.url, photo: { first: context.photos[0]?.filename } };
    const elements = tpl.elements ? greet(applyKnown(upcoming(complete(tpl.elements)), known), context.quiet) : recipe.rebuild(recipe.start('gross-zwei', 'klar'), known);
    let wanted = false;
    const maker = pageMaker(ordner, api.get('/api/designs', { signal: ctx.signal }).then((a) => a.designs.map((d) => d.id), () => null));
    const draft = ctx.draft({ key: `neu:${id}`, label: t('New page'), value: { name: tpl.name, canvas: { ...tpl.canvas }, elements }, save: (v) => maker.save({ ...v, name: v.name.trim() || tpl.name }) });
    return build(ctx, { draft, context, known, back: { label: t('All templates'), href: ctx.link('seiten', 'neu', ...(ordner ? [{ ordner }] : [])) }, sample: tpl.elements && !tpl.own ? templateImage(tpl) : null, step: tpl.elements ? null : 'aufteilung', create: async (show) => {
      wanted ||= show; // Wer beide Knöpfe tippt, will es sehen.
      if (!draft.value.name.trim()) draft.set({ name: tpl.name });
      // Wer beim Anlegen weitertippt (auch Diktat und Autokorrektur kommen verspätet), bekommt das Letzte auf die Seite und aufs Display.
      do { if (!(await draft.save())) { if (draft.error) throw draft.error; return; } } while (draft.dirty && !ctx.signal.aborted);
      if (ctx.signal.aborted) return;
      if (wanted) showNow({ show: { type: 'design', id: maker.id }, until: null }).catch(() => {});
      ctx.navigate(ctx.link('seiten', maker.id, { neu: wanted ? 'gezeigt' : 'ja', ...(tpl.plan ? { anlass: tpl.plan } : {}) }), { replace: true });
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
    const draft = ctx.draft({ key: `seite:${id}`, label: t('Page “{name}”', { name: design.name }), value: design, scope: `seiten/${id}/ausfuellen`, save: pageSaver(id, () => draft, ctx.signal) });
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
  const view = panelView({ alt: t('Page preview'), mode: 'bare' });
  let timer; let running; let at = null; // Vorschau einer anderen Tageszeit
  const preview = (wait = 250) => {
    clearTimeout(timer);
    timer = setTimeout(async () => {
      running?.abort(); const mine = running = new AbortController(); const v = draft.value; view.dataset.arbeitet = 'ja';
      try { await picture({ inline: { ...v, id: (remote && id) || '', version: 2, elements: withSamples(v.elements) } }, { at: at || undefined, clientId: id ? `seite-${id}` : 'neue-seite', signal: mine.signal, onPicture: async (a) => { await view.show(a, { alt: t('Preview of the page “{name}”', { name: v.name }) }); fill(trouble); } }); } catch (error) { if (!isAborted(error) && !mine.signal.aborted) fill(trouble, problem(error, { title: t('The preview is out of date'), retry: () => preview(0) })); } finally { if (running === mine) delete view.dataset.arbeitet; }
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
    else list = questions(elements()).filter((q) => !['place', 'state'].includes(q.kind)).map((q) => { const e = elements().filter((x) => q.ids.includes(x.id) && !x.rotation); if (!e.length) return null; const x = Math.min(...e.map((o) => o.x)); const y = Math.min(...e.map((o) => o.y)); return { x, y, w: Math.max(...e.map((o) => o.x + o.width)) - x, h: Math.max(...e.map((o) => o.y + o.height)) - y, label: q.ask || KINDS[q.kind]?.name || t('Field'), go: () => jump(fields.get(q.id)) }; }).filter(Boolean).sort((a, b) => b.w * b.h - a.w * a.h);
    fill(spots, list.map((s) => h('button', { type: 'button', class: 'bk-treffer__feld', aria: { label: t('{label}: change', { label: s.label }) }, style: { '--x': `${s.x / 8}%`, '--y': `${s.y / 4.8}%`, '--w': `${s.w / 8}%`, '--h': `${s.h / 4.8}%` }, on: { click: s.go } })));
  };
  const jump = (el) => { if (!el) return; el.scrollIntoView({ block: 'start', behavior: 'auto' }); el.classList.add('bk-gemeint'); setTimeout(() => el.classList.remove('bk-gemeint'), 1600); el.querySelector('input:not([type=hidden]), textarea, select, button')?.focus({ preventScroll: true }); };

  /* --- Ändern --- */
  let dropUndo = () => {}; // „Rückgängig“ gilt nur bis zur nächsten Änderung, sonst ginge die mit verloren.
  const put = (q) => (value) => { dropUndo(); draft.set((d) => { const next = answer(d.elements, q, value); return { ...d, elements: q.kind === 'wifi' ? drawQr(next) : next }; }); q.value = value; preview(); };
  /** Umbauen setzt Lage und Aussehen neu. Handgemachtes wird vorher genannt. */
  const change = async (fn, { undo } = {}) => {
    if (!agreed) {
      const own = recipe.handmade(withoutQr(elements())); const parts = [own.changed && tn(own.changed, 'You moved or restyled one element yourself. That will be reset.', 'You moved or restyled {n} elements yourself. They will be reset.'), own.removed && tn(own.removed, 'One deleted element comes back.', '{n} deleted elements come back.'), own.added && tn(own.added, 'One element you added stays where it is.', '{n} elements you added stay where they are.')].filter(Boolean);
      if ((own.changed || own.removed) && !(await confirmDialog({ title: t('Rearrange the page?'), text: `${parts.join(' ')} ${t('Your texts, photos and calendars stay. After saving you’ll find the current version under “Earlier versions”.')}`, confirm: t('Rearrange'), cancel: t('Keep as is') }))) return;
      agreed = true;
    }
    dropUndo(); const before = draft.value;
    draft.set((d) => ({ ...d, elements: drawQr(recipe.rebuild(fn(recipe.read(d.elements)), known)) }));
    drawAll(); preview(80);
    if (undo) dropUndo = undoBar({ text: undo, undo: () => { draft.set(() => before); drawAll(); preview(0); } }).close;
  };

  /* --- Schritte --- */
  const steps = h('div', { class: 'bk-schritte', role: 'group', aria: { label: t('Steps') } });
  const setStep = (name) => { if (step === name) return; step = name; drawAll(); };
  const drawSteps = () => fill(steps, STEPS.map(([key, label], i) => h('button', { type: 'button', class: 'bk-schritt', aria: { pressed: step === key }, on: { click: () => setStep(key) } }, h('span', { class: 'bk-schritt__zahl', aria: { hidden: 'true' } }, String(i + 1)), label)));
  const mini = (code, marked) => h('span', { class: 'bk-mini', aria: { hidden: 'true' } }, cellsOf(code).map((c) => h('span', { class: c.id === marked ? 'bk-mini__an' : undefined, style: { '--x': `${c.x / 8}%`, '--y': `${c.y / 4.8}%`, '--w': `${c.w / 8}%`, '--h': `${c.h / 4.8}%` } })));
  const forward = (label, to) => h('div', { class: 'bk-weiter' }, button({ label, icon: 'chevron-right', onClick: () => { setStep(to); scrollTo(0, 0); steps.querySelector('[aria-pressed=true]').focus({ preventScroll: true }); } }));
  const layouts = (r) => [h('ul', { class: 'bk-aufteilungen', aria: { label: t('Layout') } }, Object.entries(LAYOUTS).map(([key, l]) => h('li', null, h('button', { type: 'button', aria: { pressed: layoutBase(r.layout) === key }, on: { click: async (e) => { await change((x) => recipe.setLayout(x, key)); announce(t('{name} selected|layout', { name: l.name })); work.querySelectorAll('.bk-aufteilungen button')[Object.keys(LAYOUTS).indexOf(key)]?.focus({ preventScroll: true }); e.preventDefault(); } } }, mini(key), h('span', null, l.name))))),
    r.shelf.length > 0 && h('p', { class: 'feld__hinweis' }, t('No room right now: {names}. With more spots everything comes back.', { names: r.shelf.map((c) => KINDS[c.kind].name).join(', ') })), forward(t('Next: content'), 'inhalte')];
  const styles = (r) => [h('ul', { class: 'bk-stile', aria: { label: t('Style') } }, Object.entries(STYLES).map(([key, s]) => h('li', null, h('button', { type: 'button', aria: { pressed: r.style === key }, on: { click: async () => { await change((x) => recipe.setStyle(x, key)); announce(t('Style {name} selected', { name: s.name })); work.querySelector(`[data-stil="${key}"]`)?.closest('button').focus({ preventScroll: true }); } } }, h('span', { class: 'bk-probe', data: { stil: key }, aria: { hidden: 'true' } }, h('b', null, 'Aa'), h('i')), h('span', null, h('strong', null, s.name), h('small', null, s.about))))))];
  const chooseKind = async (cell, now) => {
    const groups = [...new Set(Object.values(KINDS).map((k) => k.group))];
    const kind = await openDialog({ title: cell.w >= 799 && cell.h >= 479 ? t('What should go on the page?') : t('What should go in the {place} spot?', { place: where(cell) }), wide: true, body: (d) => h('div', { class: 'stapel' }, groups.map((g) => [h('h3', null, g), h('div', { class: 'pages-arten' }, Object.entries(KINDS).filter(([, k]) => k.group === g).map(([key, k]) => h('button', { class: 'pages-art', type: 'button', aria: { pressed: key === now }, on: { click: () => d.close(key) } }, icon(k.icon), h('span', null, h('strong', null, k.name), h('small', null, k.about)))))])) }).result;
    if (kind && kind !== now) { await change((x) => recipe.setKind(x, cell.id, kind), { undo: t('{name} replaced with {x2}', { name: KINDS[now].name, x2: KINDS[kind].name }) }); jump(work.querySelector(`[data-feld="${cell.id}"]`)); }
  };
  const ask = (list) => list.map((q) => { const el = questionField(q, { put: put(q), context, signal, moment: (tpl) => { if (tpl !== at) { at = tpl; preview(0); } }, el: () => elements().find((e) => e.id === q.ids[0])?.properties, redraw: () => { drawAll(); jump(fields.get(q.id)); } }); fields.set(q.id, el); return el; });
  const contents = (r) => {
    const all = questions(withoutQr(elements())); const cells = cellsOf(r.layout); const own = (c) => all.filter((q) => q.slot === `feld-${c.id}` && !['place', 'state'].includes(q.kind)); const used = new Set();
    const nodes = cells.map((c) => {
      const cell = r.cells[c.id]; const def = KINDS[cell.kind]; const mine = own(c); mine.forEach((q) => used.add(q)); const near = partners(r.layout, c.id); const others = cells.filter((o) => o.id !== c.id);
      const name = (o) => `${KINDS[r.cells[o.id].kind].name} (${where(o)})`;
      return h('section', { class: 'karte bk-feld', data: { feld: c.id }, aria: { label: `${def.name}, ${where(c)}` } },
        h('div', { class: 'bk-feld__kopf' }, mini(r.layout, c.id), h('h2', null, def.name, h('small', null, where(c))), button({ label: cell.kind === 'empty' ? t('Fill|spot') : t('Switch'), small: true, onClick: () => chooseKind(c, cell.kind) }),
          (others.length > 0 || canSplit(r.layout)) && menu({ label: t('More about {name}, {c}', { name: def.name, c: where(c) }), small: true, items: [...others.map((o) => ({ label: t('Swap with {o}', { o: name(o) }), icon: 'repeat', onSelect: () => change((x) => recipe.swap(x, c.id, o.id), { undo: t('Spots swapped') }) })), ...near.map((o) => ({ label: t('Merge with {o}', { o: name(o) }), icon: 'square', onSelect: () => change((x) => recipe.mergeCells(x, c.id, o.id), { undo: t('Spots merged') }) })), canSplit(r.layout) && { label: t('Split the last merge'), icon: 'grid-3x3', onSelect: () => change(recipe.splitCells, { undo: t('Spot split') }) }].filter(Boolean) })),
        mine.length > 0 && h('div', { class: 'stapel' }, ask(mine)));
    });
    const rest = all.filter((q) => !used.has(q));
    return [nodes, rest.length > 0 && h('section', { class: 'karte bk-feld', aria: { label: t('For the whole page') } }, h('h2', null, t('For the whole page')), h('div', { class: 'stapel' }, ask(rest))), forward(t('Next: style'), 'stil')];
  };
  const name = textField({ label: t('Page name'), value: draft.value.name, maxlength: 80, onChange: (v) => { dropUndo(); draft.set({ name: v }); } });
  const drawWork = () => {
    fields = new Map(); const r = rec(); steps.hidden = !r;
    if (r) { drawSteps(); fill(work, step === 'aufteilung' ? layouts(r) : step === 'stil' ? styles(r) : contents(r)); return; }
    const list = questions(withoutQr(elements()));
    fill(work, h('section', { class: 'karte bk-feld', aria: { label: t('Fill in') } }, h('h2', { class: 'nur-vorlesen' }, t('Fill in')), list.length ? h('div', { class: 'stapel' }, ask(list)) : h('p', null, t('There’s nothing to fill in here. The page updates by itself.'))));
  };
  const drawAll = () => { drawWork(); drawSpots(); };

  /* --- Kopf, Speichern, Zeigen --- */
  const show = () => showNow({ show: { type: 'design', id }, until: null }, (s) => say(s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', s.text), { signal });
  let headState = '';
  const free = () => button({ label: t('Design freely'), icon: 'pencil', small: true, onClick: async () => { if (await settle(draft)) ctx.navigate(ctx.link('seiten', id, 'gestalten')); } });
  const asTemplate = async () => { try { const { templateNotice } = await import('../vorlage.js'); const done = await templateNotice(draft.value, { names: { photos: context.names, albums: context.albums }, signal }); if (done) { fill(message, done); message.scrollIntoView({ block: 'nearest' }); } } catch (error) { if (!isAborted(error)) fill(message, problem(error)); } };
  const head = () => {
    if (create) { ctx.setHeader({ title: t('New page'), back: up, actions: [button({ label: t('Save as template'), small: true, onClick: asTemplate })] }); return; } const key = `${draft.value.name}|${draft.dirty}`; if (key === headState) return; headState = key;
    ctx.setHeader({ title: draft.value.name || t('Page'), back: backToList(ctx), actions: [!draft.dirty && button({ label: t('Show now|page'), icon: 'send', small: true, onClick: show }), free(), menu({ small: true, items: [
      { label: t('Earlier versions'), icon: 'history', onSelect: () => ctx.navigate(ctx.link('seiten', id, 'verlauf')) },
      { label: t('Save as template'), icon: 'layout-dashboard', onSelect: asTemplate },
      { label: t('Make a copy'), icon: 'copy', onSelect: async () => { try { await copyPage(ctx, draft); } catch (error) { fill(message, problem(error)); } } },
      { label: t('Save as file'), icon: 'download', onSelect: async () => { if (draft.dirty) { say('info', t('Save the page first, or your latest changes will be missing from the file.')); return; } try { await (await import('../share.js')).saveAsFile({ id, name: draft.saved.name }, { signal }); } catch (error) { fill(message, problem(error)); } } },
      { label: t('Delete page'), icon: 'trash-2', danger: true, onSelect: async () => { try { if (await deletePage({ id, name: draft.saved.name, unsaved: draft.dirty }, () => ctx.navigate(ctx.link('seiten', id)))) { draft.discard(); draft.forget(); ctx.navigate(ctx.link('seiten')); } } catch (error) { fill(message, problem(error)); } } }] })] });
  };
  if (!create) draft.onChange(head);
  let seen = draft.value; let savedAt = draft.savedAt;
  draft.onChange(() => { seen = draft.value; });
  draft.onReset(() => {
    // Nach dem Speichern steht meist nur ein neuer Zeitpunkt da: Dann bleiben die Felder stehen, samt Tastatur und angefangener Eingabe.
    const quiet = draft.savedAt !== savedAt && alike(seen, draft.value); savedAt = draft.savedAt;
    if (quiet) return;
    name.value = draft.value.name; drawAll(); preview(0);
  });
  const failed = h('div', { role: 'alert' });
  const foot = create
    ? h('div', { class: 'speicherleiste bk-anlegen' }, failed, h('div', { class: 'bk-anlegen__knoepfe' }, button({ label: t('Create page'), kind: 'main', busy: t('Creating'), onClick: () => create(false) }), button({ label: t('Create and show'), icon: 'send', busy: t('Creating'), onClick: () => create(true) })))
    : saveBar(draft, { extra: { label: t('Save and show'), run: async () => { if (await settle(draft).catch(() => false)) await show(); } } });

  if (context.loadError) say('warning', t('Place, photos or albums couldn’t be loaded. You can add them later.'));
  const { neu, zurueck, anlass } = ctx.route.query; const season = neu && OCCASIONS[anlass]; const back = id && way.pending(id);
  if (zurueck) say('success', t('The version from {zurueck} is back.', { zurueck: dayTime(zurueck) }));
  else if (back) fill(message, notice({ kind: 'info', title: t('Your new page is ready'), text: t('You can still change it or use it right away.'), actions: button({ label: back.label, icon: 'check', kind: 'main', busy: t('Saving'), onClick: async () => { if (await settle(draft)) ctx.navigate(way.finish({ show: { type: 'design', id } })); } }) }));
  else if (season) fill(message, notice({ kind: 'success', title: neu === 'gezeigt' ? t('Created. The frame will show it in a moment.') : t('Created'), text: t('This page is perfect {season}. In the schedule it then appears by itself.', { season }), actions: button({ label: t('Add to schedule'), icon: 'calendar-plus', onClick: async () => { if (anlass !== 'ostern') draft.set((d) => ({ ...d, elements: everyYear(d.elements) })); if (!(await settle(draft))) return; way.begin({ slot: 'neu', label: '', known: [], hash: `#plan/neu?vorlage=${anlass}` }); ctx.navigate(way.finish({ show: { type: 'design', id } })); } }) }));
  else if (neu) say('success', neu === 'gezeigt' ? t('Created. The frame will show it in a moment.') : t('Created. “Show now” puts it on the frame.'));
  if (create && draft.restored) fill(message, notice({ kind: 'info', text: t('What you entered before is still here.'), actions: button({ label: t('Start over'), icon: 'undo-2', small: true, onClick: () => { const old = draft.discard(); fill(message); undoBar({ text: t('Changes discarded'), undo: () => draft.restore(old) }); } }) }));
  if (usesPlaces(elements()) && !context.place && !create) say('info', t('Your place is still missing for the weather. You’ll find the question below.'));
  drawAll(); head(); preview(0);
  return h('div', { class: 'bk' }, h('div', { class: 'bk-bild' }, view, trouble), h('div', { class: 'bk-seite' }, message, steps, work, h('section', { class: 'karte', aria: { label: 'Name' } }, name)), foot);
}
