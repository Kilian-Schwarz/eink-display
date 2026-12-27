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

const missing = (title) => emptyState({ icon: 'search', title, text: 'Vielleicht wurde das an einem anderen Gerät gelöscht.', action: button({ label: 'Zum Plan', kind: 'main', href: '#plan' }) });

export function entryEditor(data, ctx, id) {
  const entry = data.plan.entries.find((e) => e.id === id);
  ctx.setHeader({ title: entry ? 'Eintrag ändern' : 'Nicht gefunden', back: { label: 'Plan', href: '#plan' } });
  if (!entry) return missing('Diesen Eintrag gibt es nicht');
  const today = wallNow(data.zone).date;
  let before = entry;
  const playlists = () => [...data.plan.playlists, ...(draft.value.playlist ? [draft.value.playlist] : [])];
  const draft = ctx.draft({
    key: `plan:${id}`, label: `Eintrag „${entry.name}“`, value: { entry, playlist: null },
    save: async ({ entry: next, playlist }) => {
      const problems = Object.values(entryProblems(next));
      if (problems.length) throw new ApiError('invalid', problems.join(' '));
      await data.save((plan) => ({ ...plan, playlists: withPlaylist(plan, playlist), entries: replaceIn(plan.entries, before, next) }));
      before = next;
      return { entry: next, playlist: null };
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
    const name = textField({ label: 'Name', value: e.name, onChange: (v) => { set({ name: v }); describe(); } });
    const what = h('div', { class: 'plan-was' });
    const paintWhat = () => {
      const shown = draft.value.entry.show;
      const list = shown.type === 'playlist' && playlists().find((p) => p.id === shown.id);
      fill(what, h('p', { class: 'feld__name' }, 'Was?'), h('p', null, showText(shown, data.catalog, playlists())),
        buttonRow(button({ label: 'Anderes wählen', icon: 'pencil', onClick: async () => {
          const picked = await pickDialog(data, { title: 'Was soll zu sehen sein?', current: shown, back: { slot: `eintrag:${id}`, label: 'In den Plan übernehmen', park: () => draft.park() } });
          if (!picked) return;
          put(picked);
          paintWhat();
          describe();
        } }), list && list.items.length > 1 && button({ label: 'Abfolge ändern', kind: 'quiet', href: `#plan/abfolge/${encodeURIComponent(list.id)}` })));
    };
    const kind = choiceField({ label: 'Wann?', value: isOccasion(e) ? 'tage' : 'woche', options: [{ value: 'tage', label: 'Besondere Tage' }, { value: 'woche', label: 'Jede Woche' }], onChange: (v) => {
      set({ when: suggestion(v, today).when });
      paintWhen();
      describe();
    } });
    const when = h('div');
    const paintWhen = () => fill(when, whenForm(draft.value.entry.when, { onChange: (v) => { set({ when: v }); describe(); } }));
    const enabled = switchField({ label: 'Eingeschaltet', value: e.enabled, onChange: (v) => { set({ enabled: v }); describe(); } });
    const describe = () => {
      const now = draft.value.entry;
      summary.textContent = `${whenText(now.when)} zeigt der Rahmen ${theShow(showText(now.show, data.catalog, playlists()))}.`;
      const others = data.plan.entries.filter((x) => x.id !== id);
      const at = data.plan.entries.findIndex((x) => x.id === id);
      const all = isOccasion(now) === isOccasion(before) ? data.plan.entries.with(at, now) : insertEntry(others, now, today);
      const hits = conflicts(all.filter((x) => x.id === id || !skipReason(x.show, data.catalog, playlists())), today).filter((c) => c.winner.id === id || c.loser.id === id);
      const skip = skipReason(now.show, data.catalog, playlists());
      fill(notes,
        skip && notice({ kind: 'warning', title: 'Wird übersprungen', text: skip }),
        hits.map((c) => notice({ kind: 'info', text: `${conflictText(c, today)} Die Reihenfolge änderst du auf der Seite „Mein Plan“.` })));
    };
    /** Die Kopie ist ausgeschaltet, sonst träfe sie sofort auf ihr Vorbild. */
    const copy = async () => {
      const made = { ...structuredClone(draft.value.entry), id: newId('e'), name: `Kopie von ${draft.value.entry.name}`.slice(0, 60), enabled: false };
      await data.save((plan) => ({ ...plan, playlists: withPlaylist(plan, draft.value.playlist), entries: plan.entries.toSpliced(plan.entries.findIndex((x) => x.id === id) + 1, 0, made) }));
      ctx.navigate(ctx.link('plan', made.id));
      undoBar({ text: 'Kopie angelegt, noch ausgeschaltet', undo: async () => { await data.save((plan) => ({ ...plan, entries: plan.entries.filter((x) => x.id !== made.id) })); ctx.navigate('#plan'); } });
    };
    paintWhat();
    paintWhen();
    describe();
    fill(root, h('div', { class: 'karte' }, summary, name, what, kind, when, enabled, notes), saveBar(draft), h('div', { class: 'plan-loeschen knopfreihe' }, button({ label: 'Eintrag kopieren', icon: 'copy', busy: 'Wird kopiert', onClick: copy }), button({ label: 'Eintrag löschen', kind: 'danger', busy: 'Wird gelöscht', onClick: async () => {
      const old = before;
      const at = data.plan.entries.findIndex((x) => x.id === id);
      await data.save((plan) => ({ ...plan, entries: plan.entries.filter((x) => x.id !== id) }));
      draft.discard();
      draft.forget();
      ctx.navigate('#plan');
      undoBar({ text: `„${old.name}“ gelöscht`, undo: () => data.save((plan) => ({ ...plan, entries: plan.entries.toSpliced(at, 0, old) })) });
    } })));
  };
  draft.onReset(build);
  build();
  return root;
}

export function playlistEditor(data, ctx, id) {
  const fresh = id === 'neu';
  const found = fresh ? { id: 'p-neu', name: '', every_minutes: 60, order: 'listed', items: [] } : data.plan.playlists.find((p) => p.id === id);
  ctx.setHeader({ title: fresh ? 'Neue Abfolge' : found ? 'Abfolge ändern' : 'Nicht gefunden', back: { label: 'Plan', href: '#plan' } });
  if (!found) return missing('Diese Abfolge gibt es nicht');
  let before = found;
  const check = (p) => (!p.name.trim() ? 'Gib der Abfolge einen Namen.' : !p.items.length ? 'Füge mindestens eine Seite, ein Album oder ein Foto hinzu.' : null);
  const draft = ctx.draft({
    key: `abfolge:${id}`, label: fresh ? 'Neue Abfolge' : `Abfolge „${found.name}“`, value: found,
    save: async (next) => {
      const text = check(next);
      if (text) throw new ApiError('invalid', text);
      await data.save((plan) => ({ ...plan, playlists: fresh ? withPlaylist(plan, { ...next, id: newId('p') }) : replaceIn(plan.playlists, before, next) }));
      before = next;
      return next;
    },
  });
  const made = way.take(`abfolge:${id}`);
  if (made) draft.set({ items: [...draft.value.items, made.show] });
  const root = h('div', { class: 'plan-seite' });

  const build = () => {
    const p = draft.value;
    const name = textField({ label: 'Name', value: p.name, onChange: (v) => { draft.set({ name: v }); name.setError(null); } });
    const items = h('div', { class: 'plan-teile' });
    const paint = (focus) => {
      const list = draft.value.items;
      const swap = (a, b) => { const next = [...list]; [next[a], next[b]] = [next[b], next[a]]; draft.set({ items: next }); paint([b, b < a ? 'auf' : 'ab']); };
      const act = (label, symbol, key, onClick) => { const b = button({ label, icon: symbol, small: true, onClick }); b.dataset.tat = key; return b; };
      fill(items, h('p', { class: 'feld__name' }, 'Was wechselt sich ab?'),
        list.length ? h('ol', { class: 'plan-liste' }, list.map((item, i) => h('li', { class: 'plan-teil' }, h('div', { class: 'plan-teil__kopf' }, showImage(item, data, ctx.signal), h('strong', null, `${i + 1}. ${showText(item, data.catalog)}`)),
          skipReason(item, data.catalog) && h('small', null, skipReason(item, data.catalog)),
          h('div', { class: 'knopfreihe' },
            i > 0 && act('Nach oben', 'arrow-up', 'auf', () => swap(i, i - 1)),
            i < list.length - 1 && act('Nach unten', 'arrow-down', 'ab', () => swap(i, i + 1)),
            act('Entfernen', 'x', 'weg', () => { draft.set({ items: list.toSpliced(i, 1) }); paint(); undoBar({ text: 'Aus der Abfolge genommen', undo: () => { draft.set({ items: list }); paint(); } }); }))))) : h('p', { class: 'plan-leise' }, 'Noch leer.'),
        buttonRow(button({ label: 'Hinzufügen', icon: 'plus', onClick: async () => {
          const picked = await pickDialog(data, { title: 'Was kommt dazu?', ask: false, playlists: false, back: { slot: `abfolge:${id}`, label: 'In die Abfolge übernehmen', park: () => draft.park() } });
          if (picked) { draft.set({ items: [...draft.value.items, picked.show] }); paint(); }
        } })));
      if (focus) { const li = items.querySelectorAll('.plan-teil')[focus[0]]; (li?.querySelector(`[data-tat="${focus[1]}"]`) || li?.querySelector('button'))?.focus(); }
    };
    paint();
    const fast = h('p', { class: 'feld__hinweis' }, 'Bei so häufigem Wechsel flackert der Rahmen oft und das Display altert schneller.');
    fast.hidden = p.every_minutes >= 30;
    const every = selectField({ label: 'Wie oft wechseln?', options: PERIODS.map(([value, label]) => ({ value: String(value), label })), value: String(p.every_minutes), onChange: (v) => { draft.set({ every_minutes: Number(v) }); fast.hidden = Number(v) >= 30; } });
    const order = choiceField({ label: 'In welcher Reihenfolge?', layout: 'liste', options: ORDERS.map(([value, label]) => ({ value, label })), value: p.order, onChange: (v) => draft.set({ order: v }) });
    const copy = async () => {
      const text = check(draft.value); if (text) throw new ApiError('invalid', text);
      const made = { ...structuredClone(draft.value), id: newId('p'), name: `Kopie von ${draft.value.name}`.slice(0, 60) };
      await data.save((plan) => ({ ...plan, playlists: [...plan.playlists, made] }));
      ctx.navigate(ctx.link('plan', 'abfolge', made.id));
      undoBar({ text: 'Kopie angelegt', undo: async () => { await data.save((plan) => ({ ...plan, playlists: plan.playlists.filter((x) => x.id !== made.id) })); ctx.navigate('#plan'); } });
    };
    const remove = !fresh && h('div', { class: 'plan-loeschen knopfreihe' }, button({ label: 'Abfolge kopieren', icon: 'copy', busy: 'Wird kopiert', onClick: copy }), button({ label: 'Abfolge löschen', kind: 'danger', busy: 'Wird gelöscht', onClick: async () => {
      const old = before;
      const used = data.plan.entries.filter((e) => e.show.type === 'playlist' && e.show.id === id);
      const standard = data.plan.default?.type === 'playlist' && data.plan.default.id === id;
      const drop = (plan) => ({ ...plan, playlists: plan.playlists.filter((x) => x.id !== id), entries: plan.entries.filter((e) => !(e.show.type === 'playlist' && e.show.id === id)), default: plan.default?.id === id ? null : plan.default });
      if (used.length || standard) {
        const names = used.map((e) => `„${e.name}“`).join(', ');
        const ok = await confirmDialog({ title: `Abfolge „${old.name}“ löschen?`, text: `${used.length ? `Damit verschwinden auch diese Einträge aus dem Plan: ${names}. ` : ''}${standard ? 'Sonst zeigt der Rahmen dann wieder deine Standardseite.' : ''}`, confirm: 'Abfolge löschen', cancel: 'Behalten', danger: true, busy: 'Wird gelöscht', onConfirm: () => data.save(drop) });
        if (!ok) return;
      } else {
        const at = data.plan.playlists.findIndex((x) => x.id === id);
        await data.save(drop);
        undoBar({ text: `Abfolge „${old.name}“ gelöscht`, undo: () => data.save((plan) => ({ ...plan, playlists: plan.playlists.toSpliced(at, 0, old) })) });
      }
      draft.discard();
      draft.forget();
      ctx.navigate('#plan');
    } }));
    const bar = fresh
      ? h('div', { class: 'plan-abschluss' }, button({ label: 'Abfolge anlegen', icon: 'check', kind: 'main', busy: 'Wird angelegt', onClick: async () => {
        const text = check(draft.value);
        if (text && !draft.value.name.trim()) { name.setError(text); name.input.focus(); return; }
        if (!(await draft.save())) throw draft.error;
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
