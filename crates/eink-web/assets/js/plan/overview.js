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

export const tabs = (current) => h('nav', { class: 'plan-reiter', aria: { label: 'Ansicht' } },
  [['', 'Mein Plan', 'sliders-horizontal'], ['kalender', 'Was läuft wann', 'calendar-days']].map(([path, label, symbol]) => h('a', { href: path ? `#plan/${path}` : '#plan', aria: { current: current === path ? 'page' : undefined } }, icon(symbol, { size: 20 }), label)));

export function suggestionRow(today, kinds = ['geburtstag', 'advent', 'weihnachten', 'ferien']) {
  return h('div', { class: 'plan-vorschlaege' }, h('p', null, 'Vorschläge'), h('div', { class: 'knopfreihe' },
    kinds.map((k) => { const s = suggestion(k, today); return button({ label: s.label, icon: s.icon, href: `#plan/neu?vorlage=${k}` }); })));
}

export function overview(data, { signal }) {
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
  const order = (entries, text) => {
    const before = data.plan.entries.map((e) => e.id);
    const restore = (plan) => ({ ...plan, entries: [...plan.entries].sort((a, b) => before.indexOf(a.id) - before.indexOf(b.id)) });
    return change((plan) => ({ ...plan, entries }), text, restore);
  };

  const item = (entry, group) => {
    const skip = entry.enabled && skipReason(entry.show, data.catalog, playlists);
    const past = isPast(entry, today);
    const hit = hits.find((c) => c.loser.id === entry.id);
    const at = group.indexOf(entry);
    const on = switchField({ label: 'Eingeschaltet', value: entry.enabled, onChange: (value) => {
      const set = (v) => (plan) => ({ ...plan, entries: plan.entries.map((e) => (e.id === entry.id ? { ...e, enabled: v } : e)) });
      change(set(value), value ? `„${entry.name}“ ist eingeschaltet` : `„${entry.name}“ ist ausgeschaltet`, set(!value)).catch((error) => { on.value = !value; on.setError(error.message); });
    } });
    on.input.setAttribute('aria-label', `${entry.name} eingeschaltet`);
    const arrow = (dir, label) => {
      const b = button({ label, icon: dir < 0 ? 'arrow-up' : 'arrow-down', small: true, onClick: () => order(move(data.plan.entries, entry.id, dir), `„${entry.name}“ steht jetzt ${dir < 0 ? 'weiter oben' : 'weiter unten'}`) });
      b.setAttribute('aria-label', `„${entry.name}“ ${lower(label)}`);
      return b;
    };
    return h('li', { class: `plan-eintrag${entry.enabled && !past ? '' : ' plan-eintrag--aus'}`, data: { id: entry.id } },
      h(edit ? 'a' : 'div', { class: 'plan-eintrag__kopf', href: edit ? `#plan/${encodeURIComponent(entry.id)}` : undefined }, showImage(entry.show, data, signal),
        h('span', null, h('strong', null, entry.name), h('span', null, whenText(entry.when)), h('small', null, `Zeigt: ${showText(entry.show, data.catalog, playlists)}`)),
        edit && icon('chevron-right', { size: 20 })),
      !entry.enabled && h('p', { class: 'plan-hinweis' }, icon('eye-off', { size: 18 }), h('span', null, 'Ausgeschaltet')),
      past && h('p', { class: 'plan-hinweis' }, icon('history', { size: 18 }), h('span', null, 'Dieser Termin ist vorbei.' + (edit ? ' Du kannst ihn löschen.' : ''))),
      skip && h('p', { class: 'plan-hinweis plan-hinweis--warnung' }, icon('triangle-alert', { size: 18 }), h('span', null, `Wird übersprungen. ${skip}`)),
      hit && h('div', { class: 'plan-hinweis plan-hinweis--treffen' }, icon('info', { size: 18 }), h('span', null, conflictText(hit, today)),
        edit && button({ label: `„${entry.name}“ soll gewinnen`, small: true, onClick: () => order(moveBefore(data.plan.entries, entry.id, hit.winner.id), `„${entry.name}“ geht jetzt vor`) })),
      edit && h('div', { class: 'plan-eintrag__tun' }, on, group.length > 1 && h('div', { class: 'knopfreihe' }, at > 0 && arrow(-1, 'Nach oben'), at < group.length - 1 && arrow(1, 'Nach unten'))));
  };
  const list = (group) => group.length > 0 && h('ol', { class: 'plan-liste' }, group.map((e) => item(e, group)));

  const occasions = data.plan.entries.filter(isOccasion);
  const weekly = data.plan.entries.filter((e) => !isOccasion(e));
  const standard = defaultShow(data);
  const standardHere = can('POST /api/designs/{id}/activate');
  const changeStandard = async () => {
    const picked = await pickDialog(data, { title: 'Was zeigt der Rahmen sonst?', current: standard, back: { slot: 'sonst', label: 'Als Standard übernehmen' } });
    if (picked) await useStandard(picked);
  };
  const useStandard = async (picked) => {
    await setDefault(data, picked.show, picked.playlist);
    if (standard) undoBar({ text: 'Standard geändert', undo: () => setDefault(data, standard) });
  };
  const made = way.take('sonst');
  if (made) useStandard(made).catch((error) => { root.prepend(problem(error)); });
  const unused = (p) => !data.plan.entries.some((e) => e.show.id === p.id) && data.plan.default?.id !== p.id;

  fill(root,
    nowCard(data, signal),
    section({ title: 'An besonderen Tagen', text: 'Geht allem anderen vor. Was weiter oben steht, gewinnt.', children: [
      list(occasions) || h('p', { class: 'plan-leise' }, 'Noch nichts eingetragen.'), edit && suggestionRow(today),
      // Dieselbe Liste wie unter „Gerät“. Unterwegs gibt es sie nicht.
      edit && peopleHere() && h('div', { class: 'karte plan-geburtstage' }, peopleRow({ title: 'Geburtstage und Jahrestage', known: data.people, signal, onChange: (list) => { data.people = list; } }))] }),
    section({ title: 'Jede Woche', text: edit ? 'Gilt an allen anderen Tagen zu den Zeiten, die du festlegst.' : 'Gilt an allen anderen Tagen.', children: [
      list(weekly) || h('p', { class: 'plan-leise' }, 'Noch nichts eingetragen.'),
      edit && buttonRow(button({ label: 'Zeit in der Woche planen', icon: 'plus', href: '#plan/neu?vorlage=woche' }))] }),
    section({ title: 'Sonst immer', text: `Wenn gerade nichts anderes geplant ist.${edit && !standardHere ? ' Ändern kannst du das nur zu Hause, im WLAN des Rahmens.' : ''}`, children:
      h('div', { class: 'plan-standard' }, showImage(standard, data, signal), h('p', null, h('strong', null, standard ? showText(standard, data.catalog, playlists) : 'Nur das Datum'), standard && skipReason(standard, data.catalog, playlists) && h('small', null, skipReason(standard, data.catalog, playlists))),
        standardHere && button({ label: 'Ändern', icon: 'pencil', onClick: changeStandard })) }),
    (edit || playlists.length > 0) && section({ title: 'Abfolgen', text: 'Mehrere Seiten und Alben, die sich abwechseln.', children: [
      playlists.length > 0 && h('div', { class: 'zeilenliste plan-abfolgen' }, playlists.map((p) => row({ icon: showImage({ type: 'playlist', id: p.id }, data, signal), title: p.name, text: `${periodText(p.every_minutes)}, ${p.items.length === 1 ? '1 Teil' : `${p.items.length} Teile`}${unused(p) ? ', noch nicht eingeplant' : ''}`, icon: 'repeat', href: edit ? `#plan/abfolge/${encodeURIComponent(p.id)}` : undefined }))),
      edit && buttonRow(button({ label: 'Neue Abfolge', icon: 'plus', href: '#plan/abfolge/neu' }))] }),
    can('GET /api/plan/history') && h('div', { class: 'zeilenliste' }, row({ title: 'Frühere Pläne', text: 'Ansehen und zurückholen', icon: 'history', href: '#plan/verlauf' })));
  return root;
}
