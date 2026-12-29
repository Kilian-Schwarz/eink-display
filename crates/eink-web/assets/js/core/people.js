// Geburtstage und Jahrestage: eine Liste je Haushalt (prefs.people), gepflegt in einem Dialog.
// Eintrag: { name, day: 'MM-TT', year?, kind: 'birthday' | 'anniversary' }. Regeln wie in eink-core/src/people.rs.
import { api, ApiError, errorText, isAborted } from './api.js';
import { can } from './basis.js';
import { announce, fill, h } from './dom.js';
import { todayHere } from './format.js';
import { choiceField, form, selectField, textField } from './fields.js';
import { MONTHS } from './pickups.js';
import { locale, t, tn } from './sprache.js';
import { button, confirmDialog, emptyState, iconButton, notice, openDialog, row } from './ui.js';

const LENGTH = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const MOST = 200;
/** Die Liste gibt es nur zu Hause; unterwegs steht dieser Satz. */
export const peopleHere = () => can('PATCH /api/prefs');
export const ONLY_HOME = t('Update the frame, then you will also see your birthdays here.');

const two = (n) => String(n).padStart(2, '0');
const leap = (y) => (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
/** "3. Mai", "3 May" */
const dateText = (day, month) => t('{day} {month}', { day, month: MONTHS[month - 1] });
export const dayText = (day) => dateText(Number(day.slice(3)), Number(day.slice(0, 2)));
/** Nächster Tag ab heute (JJJJ-MM-TT), heute eingeschlossen. Der 29. Februar ist sonst der 28. */
export function nextDate(person, today) {
  const on = (y) => `${y}-${person.day === '02-29' && !leap(y) ? '02-28' : person.day}`;
  const year = Number(today.slice(0, 4));
  return on(year) >= today ? on(year) : on(year + 1);
}
export const byDate = (people, today) => [...people].sort((a, b) => nextDate(a, today).localeCompare(nextDate(b, today)) || a.name.localeCompare(b.name, locale));
export const aboutText = (p) => {
  const date = `${dayText(p.day)}${p.year ? ` ${p.year}` : ''}`;
  return p.kind === 'anniversary' ? t('Anniversary on {date}', { date }) : t('Birthday on {date}', { date });
};
/** Was an den Angaben nicht stimmt: { field, text } oder null. */
export function wrong({ name, day, month, year }) {
  if (!name.trim()) return { field: 'name', text: t('Enter a name.') };
  if (!day) return { field: 'day', text: t('Choose the day.') };
  if (!month) return { field: 'month', text: t('Choose the month.') };
  if (Number(day) > LENGTH[month - 1]) return { field: 'month', text: t('There is no {date}.', { date: dateText(Number(day), Number(month)) }) };
  if (!year.trim()) return null;
  if (!/^\d{4}$/.test(year.trim()) || Number(year) < 1800 || Number(year) > 2200) return { field: 'year', text: t('Enter the year with four digits, for example 1950.') };
  if (Number(month) === 2 && Number(day) === 29 && !leap(Number(year))) return { field: 'year', text: t('There was no 29 February in {year}.', { year: year.trim() }) };
  return null;
}
export const personOf = ({ name, day, month, year, kind }) => ({ name: name.trim(), day: `${two(month)}-${two(day)}`, ...(year.trim() && { year: Number(year) }), kind });
export const same = (a, b) => a.name === b.name && a.day === b.day && (a.year ?? null) === (b.year ?? null) && a.kind === b.kind;
/** Tauscht einen Eintrag: ohne before kommt after dazu, ohne after fällt before weg. Rückgängig ist derselbe Tausch andersherum. */
export function swap(people, before, after) {
  const at = before ? people.findIndex((p) => same(p, before)) : people.length;
  if (at < 0) throw new ApiError('conflict', t('This entry has been changed on another device in the meantime. Close the list and open it again.'));
  if (after && people.some((p, i) => i !== at && same(p, after))) throw new ApiError('rejected', t('{name} is already in the list with this day.', { name: after.name }));
  return people.toSpliced(at, before ? 1 : 0, ...(after ? [after] : []));
}

export const loadPeople = async (signal) => (await api.get('/api/prefs', { signal })).people || [];
/** Immer auf dem neuesten Stand ändern: Vielleicht pflegt gerade noch jemand die Liste. Nacheinander, sonst überschreibt das zweite Speichern das erste. */
let queue = Promise.resolve();
function store(before, after) {
  const next = queue.catch(() => {}).then(async () => { const people = swap(await loadPeople(), before, after); await api.patch('/api/prefs', { people }); return people; });
  queue = next;
  return next;
}

/** Öffnet die Liste. Liefert nach dem Schließen den letzten Stand, oder null, wenn nichts geändert wurde. */
export async function peopleDialog({ signal } = {}) {
  let people = await loadPeople(signal);
  let changed = false; let leaveForm = null;
  const said = h('div', { role: 'status' }); const view = h('div', { class: 'stapel' }); const today = todayHere();
  const apply = async (before, after, text) => {
    people = await store(before, after); changed = true;
    fill(said, text && notice({ kind: 'success', text, actions: button({ label: t('Undo'), icon: 'undo-2', small: true, busy: t('Restoring'), onClick: async () => { await apply(after, before, null); relist(); announce(t('Undone')); } }) }));
  };
  const foot = (on) => { const el = dialog?.el.querySelector('.dialog__fuss'); if (el) el.hidden = !on; };
  /** Nach einer Antwort: Ein inzwischen geöffnetes Formular bleibt, wie es ist. */
  const relist = () => { if (!leaveForm) list(); };
  const list = () => {
    leaveForm = null; foot(true);
    const add = button({ label: t('Add'), icon: 'plus', onClick: () => edit(null) });
    fill(view,
      people.length ? h('div', { class: 'zeilenliste' }, byDate(people, today).map((p) => row({ title: p.name, text: aboutText(p), end: h('span', { class: 'knopfreihe' },
        iconButton({ label: t('Edit {name}', { name: p.name }), icon: 'pencil', onClick: () => edit(p) }),
        iconButton({ label: t('Remove {name}', { name: p.name }), icon: 'trash-2', onClick: async () => {
          try { await apply(p, null, t('{name} has been removed.', { name: p.name })); relist(); } catch (error) { if (!isAborted(error)) fill(said, notice({ kind: 'error', text: errorText(error) })); }
        } })) })))
        : emptyState({ icon: 'gift', title: t('Nobody in the list yet'), text: t('Add the people the frame should remember.') }),
      people.length < MOST ? h('div', { class: 'knopfreihe' }, add) : h('p', { class: 'feld__hinweis' }, t('The list holds no more than {MOST} entries.', { MOST })));
    if (dialog) (add.isConnected ? add : dialog.el.querySelector('.dialog__fuss .knopf')).focus({ preventScroll: true });
  };
  const edit = (old) => {
    fill(said); foot(false);
    const v = { name: old?.name || '', day: old ? String(Number(old.day.slice(3))) : '', month: old ? String(Number(old.day.slice(0, 2))) : '', year: old?.year ? String(old.year) : '', kind: old?.kind || 'birthday' };
    const first = JSON.stringify(v); const put = (key) => (value) => { v[key] = value; fields[key]?.setError?.(null); };
    const pick = (label, names) => [{ value: '', label }, ...names.map((name, i) => ({ value: String(i + 1), label: name }))];
    const fields = {
      kind: choiceField({ label: t('What is it?'), value: v.kind, options: [{ value: 'birthday', label: t('Birthday') }, { value: 'anniversary', label: t('Anniversary') }], onChange: put('kind') }),
      name: textField({ label: t('Name'), value: v.name, maxlength: 60, hint: t('For example “Grandma Rose” or “Wedding”.'), onChange: put('name') }),
      day: selectField({ label: t('Day'), value: v.day, options: pick(t('Choose|date'), Array.from({ length: 31 }, (_, i) => t('{day}|of the month', { day: i + 1 }))), onChange: put('day') }),
      month: selectField({ label: t('Month'), value: v.month, options: pick(t('Choose|date'), MONTHS), onChange: put('month') }),
      year: textField({ label: t('Year'), optional: true, value: v.year, inputmode: 'numeric', maxlength: 4, width: 'kurz', hint: t('With the year, the frame also shows the age or the number of years.'), onChange: put('year') }),
    };
    leaveForm = async () => JSON.stringify(v) === first || confirmDialog({ title: t('Discard entries?'), text: t('This entry is not saved yet.'), confirm: t('Discard'), cancel: t('Keep editing') });
    fill(view, h('h3', null, old ? t('Edit {name}', { name: old.name }) : t('New entry')), form({
      fields: [fields.name, h('div', { class: 'people-tag' }, fields.day, fields.month), fields.year, fields.kind],
      submit: t('Save'), busy: t('Saving'),
      check: () => { for (const f of Object.values(fields)) f.setError?.(null); const w = wrong(v); return w ? [[fields[w.field], w.text]] : []; },
      onSubmit: async () => {
        const p = personOf(v); const mine = leaveForm;
        if (!old || !same(old, p)) await apply(old, p, t('{name} has been saved.', { name: p.name }));
        if (leaveForm === mine) list(); // sonst ist schon das nächste offen
      },
      footer: button({ label: t('Cancel'), onClick: list }),
    }));
    fields.name.input.focus();
  };
  let dialog = null; list();
  dialog = openDialog({
    title: t('Birthdays and anniversaries'), text: t('Enter once, use everywhere: in the “Birthdays” element, in the greeting and in the schedule.'),
    body: h('div', { class: 'stapel' }, view, said), actions: (d) => [button({ label: t('Done'), kind: 'main', onClick: () => d.close() })],
    mayClose: async () => { if (!leaveForm) return true; if (await leaveForm()) list(); return false; },
  });
  if (!people.length) view.querySelector('.knopf')?.focus();
  await dialog.result;
  return changed ? people : null;
}

export function peopleText(people, today = todayHere()) {
  const [one] = byDate(people, today);
  return one ? tn(people.length, '{n} entry. Next: {name} on {date}', '{n} entries. Next: {name} on {date}', { name: one.name, date: dayText(one.day) }) : t('Nobody added yet');
}
/** Zeile „Deine Liste“ mit Knopf. known: schon geladene Liste. onList(people) läuft nach dem Laden, onChange(people) nach einer Änderung. Unterwegs steht dort ein Satz. */
export function peopleRow({ signal, known, title = t('Your list'), onList, onChange } = {}) {
  if (!peopleHere()) return h('p', { class: 'feld__hinweis' }, ONLY_HOME);
  const box = h('div', { class: 'zeilenliste' });
  const draw = (text) => {
    const go = button({ label: t('Open list'), small: true, onClick: async () => { const people = await peopleDialog({ signal }); if (people) { show(people); onChange?.(people); box.querySelector('button')?.focus({ preventScroll: true }); } } });
    fill(box, row({ title, icon: 'gift', text, end: go }));
  };
  const show = (people) => {
    onList?.(people);
    draw(peopleText(people));
  };
  if (known) { show(known); return box; }
  draw(t('Loading'));
  loadPeople(signal).then(show, (error) => { if (!isAborted(error)) draw(errorText(error)); });
  return box;
}
