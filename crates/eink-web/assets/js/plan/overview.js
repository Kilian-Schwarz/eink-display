// "Mein Plan": drei Gruppen in der Reihenfolge, in der sie gelten.
import { wallNow } from '../core/format.js';
import { can } from '../core/basis.js';
import { peopleHere, peopleRow } from '../core/people.js';
import { h, fill, icon } from '../core/dom.js';
import { switchField } from '../core/fields.js';
import { button, buttonRow, problem, row, section, undoBar } from '../core/ui.js';
import { conflicts, conflictText, isOccasion, isPast, move, moveBefore, periodText, showText, skipReason, suggestion, whenText, lower } from './model.js';
import * as way from '../core/way.js';
import { pickDialog } from './pick.js';
import { defaultShow, setDefault } from './store.js';
import { nowCard } from './now.js';
import { showImage } from './thumb.js';
import { t, tn } from '../core/sprache.js';

export const tabs = (current) => h('nav', { class: 'plan-reiter', aria: { label: t('View') } },
  [['', t('My schedule'), 'sliders-horizontal'], ['kalender', t('What runs when'), 'calendar-days']].map(([path, label, symbol]) => h('a', { href: path ? `#plan/${path}` : '#plan', aria: { current: current === path ? 'page' : undefined } }, icon(symbol, { size: 20 }), label)));

export function suggestionRow(today, kinds = ['geburtstag', 'advent', 'weihnachten', 'ferien']) {
  return h('div', { class: 'plan-vorschlaege' }, h('p', null, t('Suggestions')), h('div', { class: 'knopfreihe' },
    kinds.map((k) => { const s = suggestion(k, today); return button({ label: s.label, icon: s.icon, href: `#plan/neu?vorlage=${k}` }); })));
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
  const made = way.take('sonst');
  if (made) useStandard(made).catch((error) => { root.prepend(problem(error)); });
  const unused = (p) => !data.plan.entries.some((e) => e.show.id === p.id) && data.plan.default?.id !== p.id;

  fill(root,
    nowCard(data, signal, view),
    section({ title: t('On special days'), text: t('Comes before everything else. Entries higher up win.'), children: [
      list(occasions) || h('p', { class: 'plan-leise' }, t('Nothing entered yet.')), edit && suggestionRow(today),
      // Dieselbe Liste wie unter „Gerät“. Unterwegs gibt es sie nicht.
      edit && peopleHere() && h('div', { class: 'karte plan-geburtstage' }, peopleRow({ title: t('Birthdays and anniversaries'), known: data.people, signal, onChange: (list) => { data.people = list; } }))] }),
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
