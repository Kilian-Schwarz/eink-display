// Vorschläge für "Was soll zu sehen sein?". Nur, was es gibt und was nicht leer wäre. Ohne Dokument und Netz.
import { nextDate } from '../core/people.js';
import { ALL_PHOTOS, addDays, albumPhotos, easter, fullDate, inDates } from './model.js';
import { t } from '../core/sprache.js';

const AHEAD = 45;
const FIXED = [['01-01', t('New Year’s Day'), ['neujahr', 'silvester', 'new year']], ['05-01', t('May Day'), ['mai', 'may day']], ['10-03', t('German Unity Day'), ['einheit', 'unity']], ['12-24', t('Christmas'), ['weihnacht', 'advent', 'christmas']], ['12-31', t('New Year’s Eve'), ['silvester', 'neujahr', 'new year']]];

/** Der nächste Feiertag oder Geburtstag in den nächsten Wochen, aus dem Plan oder der Liste des Rahmens: { date, name, words, says? } oder null. */
export function nextOccasion(entries, today, people = []) {
  const birthdays = entries.filter((e) => e.enabled && e.when.dates?.yearly && /geburtstag|birthday/i.test(e.name));
  for (let i = 0; i <= AHEAD; i++) {
    const date = addDays(today, i);
    const birthday = birthdays.find((e) => inDates(e.when.dates, date));
    if (birthday) return { date, name: birthday.name, words: ['geburtstag', 'birthday'] };
    const person = people.find((p) => nextDate(p, today) === date);
    if (person) return person.kind === 'anniversary' ? { date, name: person.name, words: ['jahrestag', 'hochzeitstag', 'anniversary', 'wedding'], says: (when) => t('{when} is an anniversary: {name}', { when, name: person.name }) } : { date, name: t('{name}’s birthday', { name: person.name }), words: ['geburtstag', 'birthday'], says: (when) => t('{when} is {name}’s birthday', { when, name: person.name }) };
    const fixed = FIXED.find(([md]) => md === date.slice(5));
    if (fixed) return { date, name: fixed[1], words: fixed[2] };
    if (date === easter(Number(date.slice(0, 4)))) return { date, name: t('Easter'), words: ['ostern', 'oster', 'easter'] };
  }
  return null;
}
const about = (text, words) => words.some((w) => text.toLowerCase().includes(w));

/**
 * Höchstens vier Vorschläge: { key, title, why, show } oder { key, title, why, template }  (Eintrag aus index.json) oder { key, …, slides: true }.
 *   shownId: Seite auf dem Rahmen; now: es geht um "jetzt zeigen", dann hilft die gezeigte Seite nicht;
 *   templates: [{ id, name, about }]; current: schon ausgewählt
 */
export function ideas({ catalog, plan, people }, { today, shownId = null, current = null, templates = [], now = false } = {}) {
  const list = [];
  const used = new Set([current?.type === 'design' && current.id]);
  const page = (key, d, why) => { if (d && !used.has(d.id)) { used.add(d.id); list.push({ key, title: d.name, why, show: { type: 'design', id: d.id } }); } };
  if (now && shownId) used.add(shownId);
  if (albumPhotos(catalog, ALL_PHOTOS).length > 1) list.push({ key: 'fotos', title: now ? t('All photos in turn') : t('All photos, a different one each day'), why: t('New photos are included automatically'), slides: true });
  const day = nextOccasion(plan.entries, today, people);
  if (day) {
    const when = day.date === today ? t('Today') : day.date === addDays(today, 1) ? t('Tomorrow') : t('{x1}|date as subject', { x1: fullDate(day.date).replace(/ \d{4}$/, '') });
    const why = day.says?.(when) || t('{when} is {name}', { when, name: day.name });
    const ready = catalog.designs.find((d) => about(d.name, day.words));
    const template = templates.find((t) => about(`${t.id} ${t.name}`, day.words)) || templates.find((t) => about(`${t.id} ${t.about || ''}`, day.words));
    if (ready) page('anlass', ready, why);
    else if (template) list.push({ key: 'anlass', title: t('New: {name}', { name: template.name }), why, template });
  }
  if (!now) page('gezeigt', catalog.designs.find((d) => d.id === shownId), t('On the frame right now|idea'));
  page('zuletzt', catalog.designs.filter((d) => !used.has(d.id) && d.updated_at).sort((a, b) => Date.parse(b.updated_at) - Date.parse(a.updated_at))[0], t('Last edited'));
  return list;
}
