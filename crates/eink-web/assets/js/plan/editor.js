// Eintrag und Abfolge bearbeiten.
import { wallNow } from '../core/format.js';
import { h, fill } from '../core/dom.js';
import { textField, switchField, selectField, choiceField } from '../core/fields.js';
import { button, buttonRow, card, confirmDialog, emptyState, notice, saveBar, undoBar } from '../core/ui.js';
import { PERIODS, ORDERS, conflicts, conflictText, entryProblems, insertEntry, isOccasion, showText, theShow, skipReason, whenText, suggestion } from './model.js';
import { showImage } from './thumb.js';
import { pickDialog } from './pick.js';
import * as way from '../core/way.js';
import { whenForm } from './when.js';
import { newId, replaceIn, withPlaylist } from './store.js';
import { ApiError } from '../core/api.js';
import { t } from '../core/sprache.js';

const missing = (title) => emptyState({ icon: 'search', title, text: t('It may have been deleted on another device.'), action: button({ label: t('Go to schedule'), kind: 'main', href: '#plan' }) });

export function entryEditor(data, ctx, id) {
  const entry = data.plan.entries.find((e) => e.id === id);
  ctx.setHeader({ title: entry ? t('Change entry') : t('Not found'), back: { label: t('Schedule'), href: '#plan' } });
  if (!entry) return missing(t('This entry doesn’t exist'));
  const today = wallNow(data.zone).date;
  let before = entry;
  let form;
  // Die Kennung einer Kopie bleibt, bis sie bestätigt ist: Ein zweiter Versuch ersetzt, statt doppelt anzulegen.
  let copyId;
  const playlists = () => [...data.plan.playlists, ...(draft.value.playlist ? [draft.value.playlist] : [])];
  const draft = ctx.draft({
    key: `plan:${id}`, label: t('Entry “{name}”', { name: entry.name }), value: { entry, playlist: null },
    save: async ({ entry: next, playlist }) => {
      const problems = Object.values(entryProblems(next));
      if (problems.length) throw new ApiError('invalid', problems.join(' '));
      // Die Felder prüfen mehr als der Eintrag: "kein Wochentag" hieße im Plan "jeden Tag".
      const wrong = form?.check();
      if (wrong) throw new ApiError('invalid', wrong);
      await data.save((plan) => ({ ...plan, playlists: withPlaylist(plan, playlist), entries: replaceIn(plan.entries, draft.saved.entry, next) }));
      // So merken, wie der Rahmen ihn abgelegt hat (er darf kürzen), sonst gilt das nächste Speichern als fremd geändert.
      before = data.plan.entries.find((e) => e.id === id) || next;
      return { entry: before, playlist: null };
    },
  });
  const set = (change) => draft.set({ entry: { ...draft.value.entry, ...change } });
  const put = ({ show, playlist }) => draft.set({ entry: { ...draft.value.entry, show }, playlist: playlist || null });
  const made = way.take(`eintrag:${id}`);
  if (made) put(made);
  const root = h('div', { class: 'plan-seite' });

  const build = () => {
    const e = draft.value.entry;
    const summary = h('p', { class: 'plan-satz' });
    const notes = h('div', { class: 'stapel' });
    const name = textField({ label: t('Name'), value: e.name, onChange: (v) => { set({ name: v }); describe(); } });
    const what = h('div', { class: 'plan-was' });
    const paintWhat = () => {
      const shown = draft.value.entry.show;
      const list = shown.type === 'playlist' && playlists().find((p) => p.id === shown.id);
      fill(what, h('p', { class: 'feld__name' }, t('What?')), h('p', null, showText(shown, data.catalog, playlists())),
        buttonRow(button({ label: t('Choose something else'), icon: 'pencil', onClick: async () => {
          const picked = await pickDialog(data, { title: t('What should be shown?'), current: shown, back: { slot: `eintrag:${id}`, label: t('Use in schedule'), park: () => draft.park() } });
          if (!picked) return;
          put(picked);
          paintWhat();
          describe();
        } }), list && list.items.length > 1 && button({ label: t('Change sequence'), kind: 'quiet', href: `#plan/abfolge/${encodeURIComponent(list.id)}` })));
    };
    const kept = {}; // Umschalten und zurück bringt das Eingegebene wieder
    const kindOf = (x) => (isOccasion(x) ? 'tage' : 'woche');
    const kind = choiceField({ label: t('When?'), value: kindOf(e), options: [{ value: 'tage', label: t('Special days') }, { value: 'woche', label: t('Every week') }], onChange: (v) => {
      kept[kindOf(draft.value.entry)] = draft.value.entry.when;
      set({ when: kept[v] || suggestion(v, today).when });
      paintWhen();
      describe();
    } });
    const when = h('div');
    const paintWhen = () => fill(when, form = whenForm(draft.value.entry.when, { onChange: (v) => { set({ when: v }); describe(); } }));
    const enabled = switchField({ label: t('On'), value: e.enabled, onChange: (v) => { set({ enabled: v }); describe(); } });
    const describe = () => {
      const now = draft.value.entry;
      summary.textContent = t('{when}: the frame shows {theShow}.', { when: whenText(now.when), theShow: theShow(showText(now.show, data.catalog, playlists())) });
      const others = data.plan.entries.filter((x) => x.id !== id);
      const at = data.plan.entries.findIndex((x) => x.id === id);
      if (at < 0) return; // just deleted, this view closes in a moment
      const all = isOccasion(now) === isOccasion(before) ? data.plan.entries.with(at, now) : insertEntry(others, now, today);
      const hits = conflicts(all.filter((x) => x.id === id || !skipReason(x.show, data.catalog, playlists())), today).filter((c) => c.winner.id === id || c.loser.id === id);
      const skip = skipReason(now.show, data.catalog, playlists());
      fill(notes,
        skip && notice({ kind: 'warning', title: t('Will be skipped'), text: skip }),
        hits.map((c) => notice({ kind: 'info', text: t('{c} You can change the order on the “My schedule” page.', { c: conflictText(c, today) }) })));
    };
    /** Die Kopie ist ausgeschaltet, sonst träfe sie sofort auf ihr Vorbild. */
    const copy = async () => {
      copyId ||= newId('e');
      const made = { ...structuredClone(draft.value.entry), id: copyId, name: t('Copy of {name}', { name: draft.value.entry.name }).slice(0, 60), enabled: false };
      await data.save((plan) => {
        const entries = plan.entries.filter((x) => x.id !== made.id);
        return { ...plan, playlists: withPlaylist(plan, draft.value.playlist), entries: entries.toSpliced(entries.findIndex((x) => x.id === id) + 1, 0, made) };
      });
      copyId = undefined;
      ctx.navigate(ctx.link('plan', made.id));
      undoBar({ text: t('Copy created, still turned off'), undo: async () => { await data.save((plan) => ({ ...plan, entries: plan.entries.filter((x) => x.id !== made.id) })); ctx.navigate('#plan'); } });
    };
    paintWhat();
    paintWhen();
    describe();
    fill(root, h('div', { class: 'karte' }, summary, name, what, kind, when, enabled, notes), saveBar(draft), h('div', { class: 'plan-loeschen knopfreihe' }, button({ label: t('Copy entry'), icon: 'copy', busy: t('Copying'), onClick: copy }), button({ label: t('Delete entry'), kind: 'danger', busy: t('Deleting'), onClick: async () => {
      const old = before;
      const at = data.plan.entries.findIndex((x) => x.id === id);
      await data.save((plan) => ({ ...plan, entries: plan.entries.filter((x) => x.id !== id) }));
      draft.discard();
      draft.forget();
      ctx.navigate('#plan');
      undoBar({ text: t('“{name}” deleted', { name: old.name }), undo: () => data.save((plan) => ({ ...plan, entries: plan.entries.toSpliced(at, 0, old) })) });
    } })));
  };
  draft.onReset(build);
  build();
  return root;
}

export function playlistEditor(data, ctx, id) {
  const fresh = id === 'neu';
  const found = fresh ? { id: 'p-neu', name: '', every_minutes: 60, order: 'listed', items: [] } : data.plan.playlists.find((p) => p.id === id);
  ctx.setHeader({ title: fresh ? t('New sequence') : found ? t('Change sequence') : t('Not found'), back: { label: t('Schedule'), href: '#plan' } });
  if (!found) return missing(t('This sequence doesn’t exist'));
  let before = found;
  // Eine Kennung je Seite: Ein zweiter Versuch (Antwort verloren) ersetzt, statt doppelt anzulegen.
  const freshId = fresh ? newId('p') : null;
  let copyId;
  const check = (p) => (!p.name.trim() ? t('Give the sequence a name.') : !p.items.length ? t('Add at least one page, album or photo.') : null);
  const draft = ctx.draft({
    key: `abfolge:${id}`, label: fresh ? t('New sequence') : t('Sequence “{name}”', { name: found.name }), value: found,
    save: async (next) => {
      const text = check(next);
      if (text) throw new ApiError('invalid', text);
      const made = fresh && { ...next, id: freshId };
      await data.save((plan) => ({ ...plan, playlists: !made ? replaceIn(plan.playlists, draft.saved, next)
        : plan.playlists.some((p) => p.id === freshId) ? plan.playlists.map((p) => (p.id === freshId ? made : p)) : [...plan.playlists, made] }));
      if (!fresh) before = data.plan.playlists.find((p) => p.id === id) || next;
      return next;
    },
  });
  const made = way.take(`abfolge:${id}`);
  if (made) draft.set({ items: [...draft.value.items, made.show] });
  const root = h('div', { class: 'plan-seite' });

  const build = () => {
    const p = draft.value;
    const name = textField({ label: t('Name'), value: p.name, onChange: (v) => { draft.set({ name: v }); name.setError(null); } });
    const items = h('div', { class: 'plan-teile' });
    const paint = (focus) => {
      const list = draft.value.items;
      const swap = (a, b) => { const next = [...list]; [next[a], next[b]] = [next[b], next[a]]; draft.set({ items: next }); paint([b, b < a ? 'auf' : 'ab']); };
      const act = (label, symbol, key, onClick) => { const b = button({ label, icon: symbol, small: true, onClick }); b.dataset.tat = key; return b; };
      fill(items, h('p', { class: 'feld__name' }, t('What takes turns?')),
        list.length ? h('ol', { class: 'plan-liste' }, list.map((item, i) => h('li', { class: 'plan-teil' }, h('div', { class: 'plan-teil__kopf' }, showImage(item, data, ctx.signal), h('strong', null, `${i + 1}. ${showText(item, data.catalog)}`)),
          skipReason(item, data.catalog) && h('small', null, skipReason(item, data.catalog)),
          h('div', { class: 'knopfreihe' },
            i > 0 && act(t('Move up'), 'arrow-up', 'auf', () => swap(i, i - 1)),
            i < list.length - 1 && act(t('Move down'), 'arrow-down', 'ab', () => swap(i, i + 1)),
            act(t('Remove'), 'x', 'weg', () => { draft.set({ items: list.toSpliced(i, 1) }); paint(); undoBar({ text: t('Removed from the sequence'), undo: () => { draft.set({ items: list }); paint(); } }); }))))) : h('p', { class: 'plan-leise' }, t('Nothing here yet.')),
        buttonRow(button({ label: t('Add'), icon: 'plus', onClick: async () => {
          const picked = await pickDialog(data, { title: t('What else should be in it?'), ask: false, playlists: false, back: { slot: `abfolge:${id}`, label: t('Use in sequence'), park: () => draft.park() } });
          if (picked) { draft.set({ items: [...draft.value.items, picked.show] }); paint(); }
        } })));
      if (focus) { const li = items.querySelectorAll('.plan-teil')[focus[0]]; (li?.querySelector(`[data-tat="${focus[1]}"]`) || li?.querySelector('button'))?.focus(); }
    };
    paint();
    const fast = h('p', { class: 'feld__hinweis' }, t('Changing this often makes the frame flicker a lot and the display wears out faster.'));
    fast.hidden = p.every_minutes >= 30;
    const every = selectField({ label: t('How often should it change?'), options: PERIODS.map(([value, label]) => ({ value: String(value), label })), value: String(p.every_minutes), onChange: (v) => { draft.set({ every_minutes: Number(v) }); fast.hidden = Number(v) >= 30; } });
    const order = choiceField({ label: t('In what order?'), layout: 'liste', options: ORDERS.map(([value, label]) => ({ value, label })), value: p.order, onChange: (v) => draft.set({ order: v }) });
    const copy = async () => {
      const text = check(draft.value); if (text) throw new ApiError('invalid', text);
      copyId ||= newId('p');
      const made = { ...structuredClone(draft.value), id: copyId, name: t('Copy of {name}', { name: draft.value.name }).slice(0, 60) };
      await data.save((plan) => ({ ...plan, playlists: [...plan.playlists.filter((x) => x.id !== made.id), made] }));
      copyId = undefined;
      ctx.navigate(ctx.link('plan', 'abfolge', made.id));
      undoBar({ text: t('Copy created'), undo: async () => { await data.save((plan) => ({ ...plan, playlists: plan.playlists.filter((x) => x.id !== made.id) })); ctx.navigate('#plan'); } });
    };
    const remove = !fresh && h('div', { class: 'plan-loeschen knopfreihe' }, button({ label: t('Copy sequence'), icon: 'copy', busy: t('Copying'), onClick: copy }), button({ label: t('Delete sequence'), kind: 'danger', busy: t('Deleting'), onClick: async () => {
      const old = before;
      const used = data.plan.entries.filter((e) => e.show.type === 'playlist' && e.show.id === id);
      const standard = data.plan.default?.type === 'playlist' && data.plan.default.id === id;
      const drop = (plan) => ({ ...plan, playlists: plan.playlists.filter((x) => x.id !== id), entries: plan.entries.filter((e) => !(e.show.type === 'playlist' && e.show.id === id)), default: plan.default?.id === id ? null : plan.default });
      if (used.length || standard) {
        const names = used.map((e) => t('“{name}”', { name: e.name })).join(', ');
        const ok = await confirmDialog({ title: t('Delete sequence “{name}”?', { name: old.name }), text: `${used.length ? t('This also removes these entries from the schedule: {names}. ', { names }) : ''}${standard ? t('Otherwise the frame will show your default page again.') : ''}`, confirm: t('Delete sequence'), cancel: t('Keep'), danger: true, busy: t('Deleting'), onConfirm: () => data.save(drop) });
        if (!ok) return;
      } else {
        const at = data.plan.playlists.findIndex((x) => x.id === id);
        await data.save(drop);
        undoBar({ text: t('Sequence “{name}” deleted', { name: old.name }), undo: () => data.save((plan) => ({ ...plan, playlists: plan.playlists.toSpliced(at, 0, old) })) });
      }
      draft.discard();
      draft.forget();
      ctx.navigate('#plan');
    } }));
    const bar = fresh
      ? h('div', { class: 'plan-abschluss' }, button({ label: t('Create sequence'), icon: 'check', kind: 'main', busy: t('Creating'), onClick: async () => {
        const text = check(draft.value);
        if (text && !draft.value.name.trim()) { name.setError(text); name.input.focus(); return; }
        // Nach dem Anlegen wird die Seite verlassen: Was währenddessen getippt würde, ginge unter.
        root.inert = true;
        try { if (!(await draft.save())) throw draft.error; } finally { root.inert = false; }
        draft.forget();
        ctx.navigate('#plan');
      } }))
      : saveBar(draft);
    fill(root, card(name, items, every, fast, order), bar, remove);
  };
  draft.onReset(build);
  build();
  return root;
}
