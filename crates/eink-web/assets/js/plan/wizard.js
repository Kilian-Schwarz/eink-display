// Neuer Eintrag: Was? Wann? Fertig. Der Stand liegt im Entwurf, Zurück geht Schritt für Schritt.
import { wallNow } from '../core/format.js';
import { h, fill, icon } from '../core/dom.js';
import { ApiError } from '../core/api.js';
import { selectField, textField } from '../core/fields.js';
import { ONLY_HOME, byDate, dayText, peopleDialog, peopleHere } from '../core/people.js';
import { button, buttonRow, notice } from '../core/ui.js';
import { SUGGESTIONS, personKey, conflicts, conflictText, entryProblems, insertEntry, showText, theShow, suggestion, weekName, whenText, isOccasion, moveBefore } from './model.js';
import * as way from '../core/way.js';
import { contentPicker } from './pick.js';
import { whenForm } from './when.js';
import { thumb } from './thumb.js';
import { newId, withPlaylist } from './store.js';
import { t } from '../core/sprache.js';

const STEPS = [['was', t('What?')], ['wann', t('When?')], ['fertig', t('Done')]];
const page = (show) => (show.type === 'design' ? { design: show.id } : show.type === 'photo' ? { photo: { name: show.name } } : null);

export function wizard(data, ctx) {
  const today = wallNow(data.zone).date;
  const preset = suggestion(ctx.route.query.vorlage, today);
  const { wer } = ctx.route.query;
  const known = wer && preset ? data.people.find((p) => personKey(p) === wer) : null;
  const here = preset && { vorlage: preset.kind, ...(known && { wer }) };
  const fresh = newId('e');
  // Feste Kennung im Entwurf, sonst käme er nach dem Neuladen nicht zurück.
  const empty = { id: 'e-neu', show: null, playlist: null, kind: preset?.kind || null, when: known ? { ...preset.when, dates: { from: known.day, to: known.day, yearly: true } } : preset?.when || null, name: null, person: known?.name || '', winner: null };
  const root = h('div', { class: 'plan-seite plan-neu' });
  const draft = ctx.draft({ key: `plan:neu:${preset?.kind || ''}${known ? `:${wer}` : ''}`, label: t('New schedule entry'), scope: 'plan/neu', value: empty, save: commit });
  const state = () => draft.value;
  const kept = {}; // Zeiten je Anlass, falls jemand zu einem zurückkehrt
  /** Auch eine halbe Uhrzeit oder ein fehlender Tag heißt: noch nicht fertig. */
  const complete = () => { const s = state(); if (!s.show || !s.when) return false; const p = entryProblems(entry(s)); return !p.dates && !p.time; };
  const go = (schritt, replace) => ctx.navigate(ctx.link('plan', 'neu', { ...here, schritt }), { replace });

  const autoName = (s) => {
    if (s.kind === 'jahrestag') return s.person.trim() || t('Anniversary');
    if (s.kind === 'geburtstag') return /geburtstag|birthday/i.test(s.person) ? s.person.trim() : s.person.trim() ? t('{x1}’s birthday', { x1: s.person.trim() }) : t('Birthday');
    if (s.kind === 'woche') return weekName(s.when);
    return suggestion(s.kind, today)?.name || t('New entry');
  };
  const entry = (s) => ({ id: s.id, name: (s.name ?? autoName(s)).trim(), enabled: true, show: s.show, when: s.when });
  const placed = (entries, s) => {
    const list = insertEntry(entries, entry(s), today);
    const hit = conflicts(list, today).find((c) => c.winner.id === s.id || c.loser.id === s.id);
    if (!hit || !s.winner) return list;
    const other = hit.winner.id === s.id ? hit.loser.id : hit.winner.id;
    return s.winner === 'new' ? moveBefore(list, s.id, other) : moveBefore(list, other, s.id);
  };
  async function commit() {
    if (!complete() || !entry(state()).name) throw new ApiError('invalid', t('First choose what should be shown and when.'));
    const s = { ...state(), id: fresh };
    // Kam beim ersten Versuch nur die Antwort nicht an, steht der Eintrag schon da: ersetzen.
    await data.save((plan) => ({ ...plan, playlists: withPlaylist(plan, s.playlist), entries: placed(plan.entries.filter((e) => e.id !== s.id), s) }));
    return state();
  }

  /** Wer in der Liste steht, wird ausgewählt; Name und Tag stehen dann in den Feldern darunter und lassen sich ändern. */
  const fromList = () => {
    if (!peopleHere()) return h('p', { class: 'feld__hinweis' }, t('{ONLY_HOME} Here you type the name and day yourself.', { ONLY_HOME }));
    const yearly = state().kind === 'jahrestag';
    const born = byDate(data.people.filter((p) => (p.kind === 'anniversary') === yearly), today); const s = state();
    const at = born.findIndex((p) => p.name === s.person && p.day === s.when.dates?.from);
    const again = (what) => { paint('wann'); root.querySelector(`[data-liste] ${what}`)?.focus({ preventScroll: true }); };
    const pick = selectField({ label: t('From your list'), value: at < 0 ? '' : String(at), options: [{ value: '', label: born.length ? t('Type it in yourself') : yearly ? t('No anniversary entered yet') : t('No birthday entered yet') }, ...born.map((p, i) => ({ value: String(i), label: `${p.name}, ${dayText(p.day)}` }))],
      onChange: (v) => { const p = born[v]; draft.set(p ? { person: p.name, name: null, when: { ...state().when, dates: { from: p.day, to: p.day, yearly: true } } } : { person: '', name: null }); again('select'); } });
    return h('div', { class: 'stapel', data: { liste: '' } }, pick, buttonRow(button({ label: t('Edit list'), icon: 'gift', small: true, onClick: async () => { const people = await peopleDialog({ signal: ctx.signal }); if (people) { data.people = people; again('button'); } } })));
  };

  const after = () => (state().kind && (suggestion(state().kind, today).ready || state().name !== null || (known && state().kind === preset.kind)) ? 'fertig' : 'wann');
  const chosen = (show, playlist) => { draft.set({ show, playlist: playlist || null }); go(after()); };

  const head = (step, question) => {
    const at = STEPS.findIndex(([k]) => k === step);
    return [
      h('ol', { class: 'plan-schritte', aria: { label: t('Step {step} of 3', { step: at + 1 }) } }, STEPS.map(([k, label], i) => h('li', { aria: { current: k === step ? 'step' : undefined }, class: i < at ? 'plan-schritte--da' : '' }, i < at ? icon('check', { size: 18 }) : `${i + 1}`, h('span', null, label)))),
      h('h2', { class: 'plan-frage', tabindex: '-1' }, question),
    ];
  };

  const steps = {
    was: () => [
      head('was', t('What should be shown?')),
      contentPicker(data, { current: state().show, back: { slot: 'neu', label: t('Use in schedule'), park: () => draft.park() }, onPick: chosen }),
    ],
    wann: () => {
      const { kind } = state();
      if (!kind) {
        return [head('wann', t('When?')), h('div', { class: 'plan-arten' }, SUGGESTIONS.map((k) => {
          const s = suggestion(k, today);
          const hint = { geburtstag: t('One day, every year'), jahrestag: t('Wedding, first meeting, moving in'), advent: t('1 to 24 December'), weihnachten: t('24 to 26 December'), ferien: t('From one day to another'), tage: t('Party, visitors, vacation'), woche: t('For example weekday mornings') }[k];
          return h('button', { class: 'plan-art', type: 'button', on: { click: () => { draft.set({ kind: k, when: kept[k] || s.when }); if (s.ready) go('fertig'); else paint('wann'); } } }, icon(s.icon), h('span', null, h('strong', null, s.label), h('small', null, hint)));
        }))];
      }
      const s = suggestion(kind, today);
      const form = whenForm(state().when, { onChange: (when) => draft.set({ when }), oneDay: ['geburtstag', 'jahrestag'].includes(kind), repeat: kind === 'tage' });
      const person = kind === 'geburtstag' ? textField({ label: t('Whose birthday is it?'), optional: true, value: state().person, onChange: (v) => draft.set({ person: v }) })
        : kind === 'jahrestag' ? textField({ label: t('What are you celebrating?'), optional: true, value: state().person, onChange: (v) => draft.set({ person: v }) })
          : kind === 'tage' && textField({ label: t('What’s special about this day?'), optional: true, value: state().name ?? '', onChange: (v) => draft.set({ name: v.trim() ? v : null }) });
      return [head('wann', kind === 'woche' ? t('On which days and at what time?') : t('{label}: when?', { label: s.label })), h('div', { class: 'karte' }, ['geburtstag', 'jahrestag'].includes(kind) && fromList(), person, form),
        buttonRow(button({ label: t('Next'), kind: 'main', onClick: () => { if (!form.check()) go('fertig'); } }), button({ label: t('Choose a different occasion'), kind: 'quiet', onClick: () => { kept[kind] = state().when; draft.set({ kind: null, when: null }); paint('wann'); } }))];
    },
    fertig: () => {
      const s = state();
      const summary = h('p', { class: 'plan-satz' });
      const clash = h('div', { class: 'stapel' });
      const say = () => {
        const e = entry(state());
        fill(summary, t('{when}: the frame shows {theShow}.', { when: whenText(e.when), theShow: theShow(showText(e.show, data.catalog, [...data.plan.playlists, ...(state().playlist ? [state().playlist] : [])])) }));
        const list = placed(data.plan.entries, state());
        const hit = conflicts(list, today).find((c) => c.winner.id === e.id || c.loser.id === e.id);
        const wins = hit?.winner.id === e.id;
        fill(clash,
          hit && notice({ kind: 'info', title: t('Two entries overlap'), text: conflictText(hit, today), actions: button({ label: wins ? t('Let “{name}” win instead', { name: hit.loser.name }) : t('Let “{name}” win', { name: e.name }), small: true, onClick: () => { draft.set({ winner: wins ? 'old' : 'new' }); say(); } }) }),
          isOccasion(e) && data.plan.entries.some((x) => x.enabled && !isOccasion(x)) && h('p', { class: 'plan-leise' }, t('On these days this comes before everything under “Every week”.')));
      };
      const name = textField({ label: t('Name'), value: s.name ?? autoName(s), onChange: (v) => { draft.set({ name: v }); name.setError(null); say(); } });
      say();
      const image = page(s.show) && thumb(page(s.show), { alt: t('Preview'), signal: ctx.signal });
      return [head('fertig', t('Does this look right?')),
        h('div', { class: 'karte' }, image, summary,
          buttonRow(button({ label: t('Change what'), small: true, onClick: () => go('was') }), button({ label: t('Change when'), small: true, onClick: () => go('wann') })),
          name, clash),
        h('div', { class: 'plan-abschluss' }, button({ label: t('Done'), icon: 'check', kind: 'main', busy: t('Saving'), onClick: async () => {
          if (!name.value.trim()) { name.setError(t('Give the entry a name.')); name.input.focus(); return; }
          // Nach dem Speichern geht es weg: Was währenddessen getippt würde, ginge unter.
          root.inert = true;
          try { if (!(await draft.save())) throw draft.error; } finally { root.inert = false; }
          draft.forget();
          ctx.navigate('#plan');
        } }))];
    },
  };

  let painted;
  const paint = (step) => {
    fill(root, steps[step]());
    if (painted) { scrollTo(0, 0); root.querySelector('.plan-frage')?.focus({ preventScroll: true }); }
    painted = step;
    ctx.setHeader({ title: t('New entry'), back: step === 'was' ? { label: t('Schedule'), href: '#plan' } : { label: step === 'wann' ? t('What?') : t('When?'), href: ctx.link('plan', 'neu', { ...here, schritt: step === 'wann' ? 'was' : 'wann' }) } });
  };
  const show = (route) => {
    let step = STEPS.some(([k]) => k === route.query.schritt) ? route.query.schritt : 'was';
    if (step !== 'was' && !state().show) step = 'was';
    else if (step === 'fertig' && !complete()) step = 'wann';
    paint(step);
  };
  // Zurück aus „Neue Seite“ oder aus einer frisch angelegten Diashow: gleich weiter mit „Wann?“.
  const made = way.take('neu');
  if (made) { draft.set({ show: made.show, playlist: made.playlist || null }); history.replaceState(history.state, '', ctx.link('plan', 'neu', { ...here, schritt: after() })); paint(after()); } else show(ctx.route);
  return { el: root, show };
}
