// "Mein Plan": drei Gruppen in der Reihenfolge, in der sie gelten.
import { wallNow } from '../core/format.js';
import { can } from '../core/basis.js';
import { byDate, dayText, peopleHere, peopleRow } from '../core/people.js';
import { h, fill, icon } from '../core/dom.js';
import { switchField } from '../core/fields.js';
import { button, buttonRow, notice, problem, row, section, undoBar } from '../core/ui.js';
import { conflicts, conflictText, isOccasion, isPast, move, moveBefore, periodText, showText, skipReason, personKey, suggestion, unplanned, whenText, lower } from './model.js';
import { comingUp, filled, inDays, wordsFor } from './bald.js';
import { insertEntry } from './model.js';
import { catalog as templateList, template } from '../pages/baukasten/vorlagen.js';
import { templateImage } from '../core/thumbs.js';
import { api, errorText, isAborted, url } from '../core/api.js';
import * as way from '../core/way.js';
import { pickDialog } from './pick.js';
import { defaultShow, newId, setDefault } from './store.js';
import { nowCard } from './now.js';
import { showImage } from './thumb.js';
import { t, tn } from '../core/sprache.js';

export const tabs = (current) => h('nav', { class: 'plan-reiter', aria: { label: t('View') } },
  [['', t('My schedule'), 'sliders-horizontal'], ['kalender', t('What runs when'), 'calendar-days']].map(([path, label, symbol]) => h('a', { href: path ? `#plan/${path}` : '#plan', aria: { current: current === path ? 'page' : undefined } }, icon(symbol, { size: 20 }), label)));

export function suggestionRow(today, kinds = ['geburtstag', 'jahrestag', 'advent', 'weihnachten', 'ferien']) {
  return h('div', { class: 'plan-vorschlaege' }, h('p', null, t('Suggestions')), h('div', { class: 'knopfreihe' },
    kinds.map((k) => { const s = suggestion(k, today); return button({ label: s.label, icon: s.icon, href: `#plan/neu?vorlage=${k}` }); })));
}

/** Wer in der Liste steht, ist einen Tipp vom Plan entfernt: Tag und Name sind schon da. */
function fromList(data, today, above = []) {
  const list = byDate(unplanned(data.people, data.plan.entries).filter((p) => !above.includes(personKey(p))), today).slice(0, 6);
  return list.length > 0 && h('div', { class: 'plan-vorschlaege' }, h('p', null, t('From your list, not in the schedule yet')), h('div', { class: 'knopfreihe' },
    list.map((p) => button({ label: t('{name}, {day}', { name: p.name, day: dayText(p.day) }), icon: 'plus', href: `#plan/neu?vorlage=${p.kind === 'anniversary' ? 'jahrestag' : 'geburtstag'}&wer=${encodeURIComponent(personKey(p))}` }))));
}

/** Legt aus der Vorlage eine Seite an, wie es der Weg über „Neue Seite“ tut, nur ohne Fragen. */
async function pageFrom(item, signal) {
  const [{ loadContext, pageMaker }, { applyKnown, complete, greet }, tpl] = await Promise.all([import('../pages/data.js'), import('../pages/baukasten/felder.js'), template(item.template.id, signal)]);
  const context = await loadContext(signal);
  const elements = greet(applyKnown(filled(complete(tpl.elements), wordsFor(item)), { place: context.place, state: context.state }), context.quiet);
  const maker = pageMaker(null, Promise.resolve(null)); const name = item.name;
  await maker.save({ name, canvas: { ...tpl.canvas }, elements });
  return { id: maker.id, name };
}

/** Was bald ist und noch fehlt. Ein Tipp genügt; „Rückgängig“ nimmt Eintrag und neue Seite wieder weg. */
function soon(data, today, signal, shown) {
  const host = h('div');
  const add = (item, say) => async () => {
    try {
      const page = item.design || await pageFrom(item, signal);
      if (!item.design) data.catalog.designs = [...data.catalog.designs, page];
      const entry = { id: newId('e'), name: item.name, enabled: true, show: { type: 'design', id: page.id }, when: item.when };
      try { await data.save((plan) => ({ ...plan, entries: insertEntry(plan.entries, entry, today) })); } catch (error) { if (!item.design && !error.uncertain) await api.delete(url`/api/designs/${page.id}`).catch(() => {}); throw error; }
      undoBar({ text: t('“{name}” is in the schedule', { name: item.name }), undo: async () => { await data.save((plan) => ({ ...plan, entries: plan.entries.filter((e) => e.id !== entry.id) })); if (!item.design) await api.delete(url`/api/designs/${page.id}`); } });
    } catch (error) { if (!isAborted(error)) fill(say, notice({ kind: 'error', text: errorText(error) })); }
  };
  const own = (item) => `#plan/neu?vorlage=${item.kind}${item.person ? `&wer=${encodeURIComponent(item.key)}` : ''}`;
  const draw = (templates) => {
    const items = comingUp(data, today, templates);
    shown(items.map((x) => x.key));
    fill(host, items.length > 0 && h('ul', { class: 'plan-bald', aria: { label: t('Coming up') } }, items.map((item) => {
      const say = h('div'); const ready = item.design || item.template;
      return h('li', { data: { bald: item.key } },
        ready && h('div', { class: 'plan-bald__bild' }, item.design ? showImage({ type: 'design', id: item.design.id }, data, signal) : h('img', { src: templateImage(item.template), alt: '' })),
        h('div', { class: 'plan-bald__text' }, h('small', null, inDays(item.days)), h('strong', null, item.name), h('small', null, !ready ? t('Choose a photo or a page for it.') : item.design ? t('With your page “{name}”', { name: item.design.name }) : item.person ? t('With a ready-made page that says “{name}”', { name: wordsFor(item).name }) : t('With a ready-made page. You can change the text later.'))),
        h('div', { class: 'knopfreihe' }, ready && button({ label: t('Add to schedule'), icon: 'plus', kind: 'main', small: true, busy: t('One moment'), onClick: add(item, say) }), button({ label: ready ? t('Something else') : t('Choose'), small: true, kind: ready ? 'quiet' : 'main', href: own(item) })), say);
    })));
  };
  let known = [];
  host.redraw = () => draw(known);
  templateList(signal).then((list) => { known = list; draw(list); }, (error) => { if (!isAborted(error)) draw([]); });
  return host;
}

export function overview(data, { signal, view = signal }) {
  const root = h('div', { class: 'plan-seite' });
  const edit = can('PUT /api/plan');
  const today = wallNow(data.zone).date;
  const { playlists } = data.plan;
  // Was übersprungen wird, kann nichts verdecken.
  const hits = conflicts(data.plan.entries.filter((e) => !skipReason(e.show, data.catalog, playlists)), today);

  const change = async (mutate, undoText, back) => {
    await data.save(mutate);
    if (undoText) undoBar({ text: undoText, undo: () => data.save(back) });
  };
  // Umgestellt wird der Stand beim Speichern, nicht der beim Zeichnen: Sonst ginge verloren, was dazwischen geschah.
  const order = (arrange, text) => {
    let before = [];
    const at = (e) => { const i = before.indexOf(e.id); return i < 0 ? before.length : i; };
    const restore = (plan) => ({ ...plan, entries: [...plan.entries].sort((a, b) => at(a) - at(b)) });
    return change((plan) => { before = plan.entries.map((e) => e.id); return { ...plan, entries: arrange(plan.entries) }; }, text, restore);
  };

  const item = (entry, group) => {
    const skip = entry.enabled && skipReason(entry.show, data.catalog, playlists);
    const past = isPast(entry, today);
    const hit = hits.find((c) => c.loser.id === entry.id);
    const at = group.indexOf(entry);
    const on = switchField({ label: t('On'), value: entry.enabled, onChange: (value) => {
      const set = (v) => (plan) => ({ ...plan, entries: plan.entries.map((e) => (e.id === entry.id ? { ...e, enabled: v } : e)) });
      change(set(value), value ? t('“{name}” is on', { name: entry.name }) : t('“{name}” is off', { name: entry.name }), set(!value)).catch((error) => { on.value = !value; on.setError(error.message); });
    } });
    on.input.setAttribute('aria-label', t('{name} turned on', { name: entry.name }));
    const arrow = (dir, label) => {
      const b = button({ label, icon: dir < 0 ? 'arrow-up' : 'arrow-down', small: true, onClick: () => order((all) => move(all, entry.id, dir), dir < 0 ? t('“{name}” is now higher up', { name: entry.name }) : t('“{name}” is now lower down', { name: entry.name })) });
      b.setAttribute('aria-label', `${t('“{name}”', { name: entry.name })} ${lower(label)}`);
      return b;
    };
    return h('li', { class: `plan-eintrag${entry.enabled && !past ? '' : ' plan-eintrag--aus'}`, data: { id: entry.id } },
      h(edit ? 'a' : 'div', { class: 'plan-eintrag__kopf', href: edit ? `#plan/${encodeURIComponent(entry.id)}` : undefined }, showImage(entry.show, data, signal),
        h('span', null, h('strong', null, entry.name), h('span', null, whenText(entry.when)), h('small', null, t('Shows: {show}', { show: showText(entry.show, data.catalog, playlists) }))),
        edit && icon('chevron-right', { size: 20 })),
      !entry.enabled && h('p', { class: 'plan-hinweis' }, icon('eye-off', { size: 18 }), h('span', null, t('Off'))),
      past && h('p', { class: 'plan-hinweis' }, icon('history', { size: 18 }), h('span', null, edit ? t('This date has passed. You can delete it.') : t('This date has passed.'))),
      skip && h('p', { class: 'plan-hinweis plan-hinweis--warnung' }, icon('triangle-alert', { size: 18 }), h('span', null, t('Will be skipped. {skip}', { skip }))),
      hit && h('div', { class: 'plan-hinweis plan-hinweis--treffen' }, icon('info', { size: 18 }), h('span', null, conflictText(hit, today)),
        edit && button({ label: t('Let “{name}” win', { name: entry.name }), small: true, onClick: () => order((all) => moveBefore(all, entry.id, hit.winner.id), t('“{name}” now comes first', { name: entry.name })) })),
      edit && h('div', { class: 'plan-eintrag__tun' }, on, group.length > 1 && h('div', { class: 'knopfreihe' }, at > 0 && arrow(-1, t('Move up')), at < group.length - 1 && arrow(1, t('Move down')))));
  };
  const list = (group) => group.length > 0 && h('ol', { class: 'plan-liste' }, group.map((e) => item(e, group)));

  const occasions = data.plan.entries.filter(isOccasion);
  const weekly = data.plan.entries.filter((e) => !isOccasion(e));
  const standard = defaultShow(data);
  const standardHere = can('POST /api/designs/{id}/activate');
  const changeStandard = async () => {
    const picked = await pickDialog(data, { title: t('What should the frame show otherwise?'), current: standard, back: { slot: 'sonst', label: t('Use as default') } });
    if (picked) await useStandard(picked);
  };
  const useStandard = async (picked) => {
    await setDefault(data, picked.show, picked.playlist);
    if (standard) undoBar({ text: t('Default changed'), undo: () => setDefault(data, standard) });
  };
  let above = [];
  const listed = h('div', { class: 'plan-offen' });
  const drawListed = () => fill(listed, peopleHere() && fromList(data, today, above));
  const soonBox = edit && soon(data, today, signal, (keys) => { above = keys; drawListed(); });
  const made = way.take('sonst');
  if (made) useStandard(made).catch((error) => { root.prepend(problem(error)); });
  const unused = (p) => !data.plan.entries.some((e) => e.show.id === p.id) && data.plan.default?.id !== p.id;

  fill(root,
    nowCard(data, signal, view),
    section({ title: t('On special days'), text: t('Comes before everything else. Entries higher up win.'), children: [
      edit && soonBox,
      list(occasions) || h('p', { class: 'plan-leise' }, t('Nothing entered yet.')),
      edit && listed,
      edit && buttonRow(button({ label: t('Add your own day'), icon: 'plus', href: '#plan/neu?vorlage=tage' })), edit && suggestionRow(today),
      // Dieselbe Liste wie unter „Gerät“. Unterwegs gibt es sie nicht.
      edit && peopleHere() && h('div', { class: 'karte plan-geburtstage' }, peopleRow({ title: t('Birthdays and anniversaries'), known: data.people, signal, onChange: (list) => { data.people = list; soonBox?.redraw?.(); drawListed(); } }))] }),
    section({ title: t('Every week'), text: edit ? t('Applies on all other days at the times you choose.') : t('Applies on all other days.'), children: [
      list(weekly) || h('p', { class: 'plan-leise' }, t('Nothing entered yet.')),
      edit && buttonRow(button({ label: t('Plan a time in the week'), icon: 'plus', href: '#plan/neu?vorlage=woche' }))] }),
    section({ title: t('The rest of the time'), text: edit && !standardHere ? t('When nothing else is planned. You can only change this at home, on the frame’s Wi-Fi.') : t('When nothing else is planned.'), children:
      h('div', { class: 'plan-standard' }, showImage(standard, data, signal), h('p', null, h('strong', null, standard ? showText(standard, data.catalog, playlists) : t('Just the date')), standard && skipReason(standard, data.catalog, playlists) && h('small', null, skipReason(standard, data.catalog, playlists))),
        standardHere && button({ label: t('Change'), icon: 'pencil', onClick: changeStandard })) }),
    (edit || playlists.length > 0) && section({ title: t('Sequences'), text: t('Several pages and albums that take turns.'), children: [
      playlists.length > 0 && h('div', { class: 'zeilenliste plan-abfolgen' }, playlists.map((p) => row({ icon: showImage({ type: 'playlist', id: p.id }, data, signal), title: p.name, text: `${periodText(p.every_minutes)}, ${tn(p.items.length, '{n} part', '{n} parts')}${unused(p) ? t(', not scheduled yet') : ''}`, icon: 'repeat', href: edit ? `#plan/abfolge/${encodeURIComponent(p.id)}` : undefined }))),
      edit && buttonRow(button({ label: t('New sequence'), icon: 'plus', href: '#plan/abfolge/neu' }))] }),
    can('GET /api/plan/history') && h('div', { class: 'zeilenliste' }, row({ title: t('Earlier schedules'), text: t('View and restore'), icon: 'history', href: '#plan/verlauf' })));
  return root;
}
