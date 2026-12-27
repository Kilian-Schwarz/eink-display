// Geburtstage und Jahrestage: eine Liste je Haushalt (prefs.people), gepflegt in einem Dialog.
// Eintrag: { name, day: 'MM-TT', year?, kind: 'birthday' | 'anniversary' }. Regeln wie in eink-core/src/people.rs.
import { api, ApiError, errorText, isAborted } from './api.js';
import { can } from './basis.js';
import { announce, fill, h } from './dom.js';
import { todayHere } from './format.js';
import { choiceField, form, selectField, textField } from './fields.js';
import { button, confirmDialog, emptyState, iconButton, notice, openDialog, row } from './ui.js';

const MONTHS = ['Januar', 'Februar', 'März', 'April', 'Mai', 'Juni', 'Juli', 'August', 'September', 'Oktober', 'November', 'Dezember'];
const LENGTH = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
const MOST = 200;
/** Die Liste gibt es nur zu Hause; unterwegs steht dieser Satz. */
export const peopleHere = () => can('GET /api/prefs');
export const ONLY_HOME = 'Deine Liste mit Geburtstagen gibt es nur zu Hause, im WLAN des Rahmens.';

const two = (n) => String(n).padStart(2, '0');
const leap = (y) => (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
export const dayText = (day) => `${Number(day.slice(3))}. ${MONTHS[Number(day.slice(0, 2)) - 1]}`;
/** Nächster Tag ab heute (JJJJ-MM-TT), heute eingeschlossen. Der 29. Februar ist sonst der 28. */
export function nextDate(person, today) {
  const on = (y) => `${y}-${person.day === '02-29' && !leap(y) ? '02-28' : person.day}`;
  const year = Number(today.slice(0, 4));
  return on(year) >= today ? on(year) : on(year + 1);
}
export const byDate = (people, today) => [...people].sort((a, b) => nextDate(a, today).localeCompare(nextDate(b, today)) || a.name.localeCompare(b.name, 'de'));
export const aboutText = (p) => `${p.kind === 'anniversary' ? 'Jahrestag' : 'Geburtstag'} am ${dayText(p.day)}${p.year ? ` ${p.year}` : ''}`;
/** Was an den Angaben nicht stimmt: { field, text } oder null. */
export function wrong({ name, day, month, year }) {
  if (!name.trim()) return { field: 'name', text: 'Gib einen Namen ein.' };
  if (!day) return { field: 'day', text: 'Wähle den Tag.' };
  if (!month) return { field: 'month', text: 'Wähle den Monat.' };
  if (Number(day) > LENGTH[month - 1]) return { field: 'month', text: `Den ${Number(day)}. ${MONTHS[month - 1]} gibt es nicht.` };
  if (!year.trim()) return null;
  if (!/^\d{4}$/.test(year.trim()) || Number(year) < 1800 || Number(year) > 2200) return { field: 'year', text: 'Gib das Jahr mit vier Ziffern ein, zum Beispiel 1950.' };
  if (Number(month) === 2 && Number(day) === 29 && !leap(Number(year))) return { field: 'year', text: `${year.trim()} hatte keinen 29. Februar.` };
  return null;
}
export const personOf = ({ name, day, month, year, kind }) => ({ name: name.trim(), day: `${two(month)}-${two(day)}`, ...(year.trim() && { year: Number(year) }), kind });
export const same = (a, b) => a.name === b.name && a.day === b.day && (a.year ?? null) === (b.year ?? null) && a.kind === b.kind;
/** Tauscht einen Eintrag: ohne before kommt after dazu, ohne after fällt before weg. Rückgängig ist derselbe Tausch andersherum. */
export function swap(people, before, after) {
  const at = before ? people.findIndex((p) => same(p, before)) : people.length;
  if (at < 0) throw new ApiError('conflict', 'Der Eintrag wurde inzwischen an einem anderen Gerät geändert. Schließ die Liste und öffne sie neu.');
  if (after && people.some((p, i) => i !== at && same(p, after))) throw new ApiError('rejected', `${after.name} steht mit diesem Tag schon in der Liste.`);
  return people.toSpliced(at, before ? 1 : 0, ...(after ? [after] : []));
}

export const loadPeople = async (signal) => (await api.get('/api/prefs', { signal })).people || [];
/** Immer auf dem neuesten Stand ändern: Vielleicht pflegt gerade noch jemand die Liste. */
async function store(before, after) { const people = swap(await loadPeople(), before, after); await api.patch('/api/prefs', { people }); return people; }

/** Öffnet die Liste. Liefert nach dem Schließen den letzten Stand, oder null, wenn nichts geändert wurde. */
export async function peopleDialog({ signal } = {}) {
  let people = await loadPeople(signal);
  let changed = false; let leaveForm = null;
  const said = h('div', { role: 'status' }); const view = h('div', { class: 'stapel' }); const today = todayHere();
  const apply = async (before, after, text) => {
    people = await store(before, after); changed = true;
    fill(said, text && notice({ kind: 'success', text, actions: button({ label: 'Rückgängig', icon: 'undo-2', small: true, busy: 'Wird zurückgeholt', onClick: async () => { await apply(after, before, null); list(); announce('Rückgängig gemacht'); } }) }));
  };
  const foot = (on) => { const el = dialog?.el.querySelector('.dialog__fuss'); if (el) el.hidden = !on; };
  const list = () => {
    leaveForm = null; foot(true);
    const add = button({ label: 'Hinzufügen', icon: 'plus', onClick: () => edit(null) });
    fill(view,
      people.length ? h('div', { class: 'zeilenliste' }, byDate(people, today).map((p) => row({ title: p.name, text: aboutText(p), end: h('span', { class: 'knopfreihe' },
        iconButton({ label: `${p.name} ändern`, icon: 'pencil', onClick: () => edit(p) }),
        iconButton({ label: `${p.name} entfernen`, icon: 'trash-2', onClick: async () => { await apply(p, null, `${p.name} ist entfernt.`); list(); } })) })))
        : emptyState({ icon: 'gift', title: 'Noch niemand in der Liste', text: 'Trag ein, an wen der Rahmen denken soll.' }),
      people.length < MOST ? h('div', { class: 'knopfreihe' }, add) : h('p', { class: 'feld__hinweis' }, `Mehr als ${MOST} Einträge passen nicht in die Liste.`));
    if (dialog) (add.isConnected ? add : dialog.el.querySelector('.dialog__fuss .knopf')).focus({ preventScroll: true });
  };
  const edit = (old) => {
    fill(said); foot(false);
    const v = { name: old?.name || '', day: old ? String(Number(old.day.slice(3))) : '', month: old ? String(Number(old.day.slice(0, 2))) : '', year: old?.year ? String(old.year) : '', kind: old?.kind || 'birthday' };
    const first = JSON.stringify(v); const put = (key) => (value) => { v[key] = value; fields[key]?.setError?.(null); };
    const pick = (label, names) => [{ value: '', label }, ...names.map((name, i) => ({ value: String(i + 1), label: name }))];
    const fields = {
      kind: choiceField({ label: 'Was ist es?', value: v.kind, options: [{ value: 'birthday', label: 'Geburtstag' }, { value: 'anniversary', label: 'Jahrestag' }], onChange: put('kind') }),
      name: textField({ label: 'Name', value: v.name, maxlength: 60, hint: 'Zum Beispiel „Oma Erna“ oder „Hochzeit“.', onChange: put('name') }),
      day: selectField({ label: 'Tag', value: v.day, options: pick('Wählen', Array.from({ length: 31 }, (_, i) => `${i + 1}.`)), onChange: put('day') }),
      month: selectField({ label: 'Monat', value: v.month, options: pick('Wählen', MONTHS), onChange: put('month') }),
      year: textField({ label: 'Jahr', optional: true, value: v.year, inputmode: 'numeric', maxlength: 4, width: 'kurz', hint: 'Mit Jahr zeigt der Rahmen auch das Alter oder die Jahre.', onChange: put('year') }),
    };
    leaveForm = async () => JSON.stringify(v) === first || confirmDialog({ title: 'Eingaben verwerfen?', text: 'Der Eintrag ist noch nicht gespeichert.', confirm: 'Verwerfen', cancel: 'Weiter eingeben' });
    fill(view, h('h3', null, old ? `${old.name} ändern` : 'Neuer Eintrag'), form({
      fields: [fields.name, h('div', { class: 'people-tag' }, fields.day, fields.month), fields.year, fields.kind],
      submit: 'Speichern', busy: 'Wird gespeichert',
      check: () => { for (const f of Object.values(fields)) f.setError?.(null); const w = wrong(v); return w ? [[fields[w.field], w.text]] : []; },
      onSubmit: async () => { const p = personOf(v); if (!old || !same(old, p)) await apply(old, p, `${p.name} ist gespeichert.`); list(); },
      footer: button({ label: 'Abbrechen', onClick: list }),
    }));
    fields.name.input.focus();
  };
  let dialog = null; list();
  dialog = openDialog({
    title: 'Geburtstage und Jahrestage', text: 'Einmal eintragen, überall nutzen: im Element „Geburtstage“, im Gruß und im Plan.',
    body: h('div', { class: 'stapel' }, view, said), actions: (d) => [button({ label: 'Fertig', kind: 'main', onClick: () => d.close() })],
    mayClose: async () => { if (!leaveForm) return true; if (await leaveForm()) list(); return false; },
  });
  if (!people.length) view.querySelector('.knopf')?.focus();
  await dialog.result;
  return changed ? people : null;
}

export function peopleText(people, today = todayHere()) {
  const [one] = byDate(people, today);
  return one ? `${people.length} ${people.length === 1 ? 'Eintrag' : 'Einträge'}. Als Nächstes: ${one.name} am ${dayText(one.day)}` : 'Noch niemand eingetragen';
}
/** Zeile „Deine Liste“ mit Knopf. known: schon geladene Liste. onList(people) läuft nach dem Laden, onChange(people) nach einer Änderung. Unterwegs steht dort ein Satz. */
export function peopleRow({ signal, known, title = 'Deine Liste', onList, onChange } = {}) {
  if (!peopleHere()) return h('p', { class: 'feld__hinweis' }, ONLY_HOME);
  const box = h('div', { class: 'zeilenliste' });
  const draw = (text) => {
    const go = button({ label: 'Liste öffnen', small: true, onClick: async () => { const people = await peopleDialog({ signal }); if (people) { show(people); onChange?.(people); box.querySelector('button')?.focus({ preventScroll: true }); } } });
    fill(box, row({ title, icon: 'gift', text, end: go }));
  };
  const show = (people) => {
    onList?.(people);
    draw(peopleText(people));
  };
  if (known) { show(known); return box; }
  draw('Wird geladen');
  loadPeople(signal).then(show, (error) => { if (!isAborted(error)) draw(errorText(error)); });
  return box;
}
