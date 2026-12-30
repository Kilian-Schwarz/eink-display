// „Bald“: Was in den nächsten Wochen kommt und noch nicht im Plan steht, mit fertiger Seite. Ein Tipp legt Seite und Eintrag an.
import { nextDate } from '../core/people.js';
import { inDates, isPast, personKey, suggestion, unplanned } from './model.js';
import { t, tDisplay, tn } from '../core/sprache.js';

const AHEAD = 45;
const MOST = 3;
/** Anlass -> Wörter, an denen ein vorhandener Eintrag oder eine eigene Seite zu erkennen ist. */
const WORDS = {
  advent: ['advent'], weihnachten: ['weihnacht', 'christmas', 'xmas'], silvester: ['silvester', 'new year'], halloween: ['halloween'], ostern: ['ostern', 'oster', 'easter'],
};
/** Die Beispielsätze der Vorlagen erzählen von fremden Leuten. Was hier steht, stimmt bei jedem; leer heißt: weglassen. */
const SAYS = { weihnachten: { von: '' }, silvester: { satz: '' }, halloween: { satz: '' }, ostern: { satz: '' }, advent: { satz: '' } };
const has = (text, words) => words.some((w) => text.toLowerCase().includes(w));
const utc = (iso) => Date.parse(`${iso}T00:00:00Z`);
const daysTo = (from, to) => Math.round((utc(to) - utc(from)) / 864e5);
/** „Oma Geburtstag“ in der Liste heißt auf der Seite Oma. */
export const givenName = (name) => name.replace(/(['’]s)?\s*[-–,:]?\s*(geburtstag|birthday)\s*/gi, ' ').replace(/\s+/g, ' ').trim() || name.trim();

/** Der erste Tag ab heute, an dem es so weit ist; läuft der Anlass schon, ist das heute. */
function nextStart(dates, today) {
  if (inDates(dates, today)) return today;
  if (!dates.yearly) return dates.from >= today ? dates.from : null;
  const year = Number(today.slice(0, 4)); const here = `${year}-${dates.from}`;
  return here >= today ? here : `${year + 1}-${dates.from}`;
}

/** Höchstens drei, das Nächste zuerst: { key, kind, name, days, when, person?, design?, template? } */
export function comingUp({ plan, catalog, people }, today, templates = []) {
  const list = [];
  const entries = plan.entries.filter((e) => e.when.dates && !isPast(e, today));
  for (const [kind, words] of Object.entries(WORDS)) {
    const s = suggestion(kind, today); const start = nextStart(s.when.dates, today);
    if (!start || daysTo(today, start) > AHEAD) continue;
    if (entries.some((e) => has(e.name, words) || (e.when.dates.from === s.when.dates.from && e.when.dates.to === s.when.dates.to))) continue;
    const design = catalog.designs.find((d) => has(d.name, words)); const template = templates.find((x) => x.plan === kind);
    if (design || template) list.push({ key: kind, kind, name: s.name, days: daysTo(today, start), when: s.when, ...(design ? { design } : { template }) });
  }
  for (const person of unplanned(people, plan.entries)) {
    const days = daysTo(today, nextDate(person, today));
    if (days > AHEAD) continue;
    const birthday = person.kind !== 'anniversary'; const kind = birthday ? 'geburtstag' : 'jahrestag'; const given = givenName(person.name);
    const template = birthday && templates.find((x) => x.plan === 'geburtstag');
    list.push({ key: personKey(person), kind, person, days, when: { ...suggestion(kind, today).when, dates: { from: person.day, to: person.day, yearly: true } }, name: birthday ? t('{x1}’s birthday', { x1: given }) : person.name, ...(template && { template }) });
  }
  return list.sort((a, b) => a.days - b.days).slice(0, MOST);
}
export const inDays = (n) => (n === 0 ? t('Today') : n === 1 ? t('Tomorrow') : tn(n, 'In {n} day', 'In {n} days'));

/** Antworten auf die Fragen einer Vorlage, je Feld. */
export const wordsFor = (item) => (item.person ? { name: `${givenName(item.person.name)}!`, satz: tDisplay('So glad you’re here.') } : SAYS[item.kind] || {});
/** Setzt die Antworten ein. Felder ohne Antwort behalten den Text der Vorlage. */
export function filled(elements, words) {
  return elements.map((el) => (el.type === 'text' && el.properties.ask && el.properties.slot in words ? { ...el, properties: { ...el.properties, text: words[el.properties.slot] } } : el));
}
