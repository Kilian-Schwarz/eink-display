// Felder für "Wann?": besondere Tage oder jede Woche.
import { h, fill } from '../core/dom.js';
import { dateField, switchField, weekdayField, timeRangeField } from '../core/fields.js';
import { disclosure } from '../core/ui.js';
import { dayMonthField } from './fields.js';
import { t } from '../core/sprache.js';

const clone = (v) => JSON.parse(JSON.stringify(v));

/** whenForm(when, { onChange(when), oneDay, repeat }) -> Element mit .check() (Text oder null) */
export function whenForm(start, { onChange, oneDay = false, repeat = true }) {
  let when = clone(start);
  const el = h('div', { class: 'felder' });
  const problem = h('p', { class: 'feld__fehler', role: 'alert', hidden: true });
  const set = (change) => { when = { ...when, ...change }; problem.hidden = true; onChange(clone(when)); };
  let days;
  let range;
  let full; // die Daten mit Jahr, bevor "jedes Jahr" es abschnitt

  const build = () => {
    if (!when.dates) {
      days = weekdayField({ value: when.weekdays, onChange: (v) => set({ weekdays: v }) });
      range = timeRangeField({ value: when.time, onChange: (v) => set({ time: v }) });
      fill(el, days, range, problem);
      return;
    }
    const { yearly } = when.dates;
    const make = (label, key) => {
      const change = (v) => set({ dates: oneDay ? { ...when.dates, from: v, to: v } : { ...when.dates, [key]: v } });
      return yearly ? dayMonthField({ label, value: when.dates[key], onChange: change }) : dateField({ label, value: when.dates[key], onChange: change });
    };
    const again = repeat && switchField({ label: t('Repeat every year'), value: yearly, onChange: (on) => {
      const year = new Date().getFullYear();
      if (on) full = when.dates;
      const convert = (key) => { const v = when.dates[key]; return on ? v.slice(5) : full?.[key].slice(5) === v ? full[key] : `${year}-${v}`; };
      set({ dates: { from: convert('from'), to: convert('to'), yearly: on } });
      build();
    } });
    days = weekdayField({ label: t('Only on these weekdays'), value: when.weekdays, onChange: (v) => set({ weekdays: v }) });
    range = timeRangeField({ value: when.time, onChange: (v) => set({ time: v }) });
    const limited = !!(when.time || when.weekdays.length);
    const more = disclosure({ title: t('Only at certain times'), summary: t('Otherwise the day counts from morning to night'), children: [days, range] });
    more.open = limited;
    fill(el, oneDay ? make(t('Which day?'), 'from') : h('div', { class: 'plan-zeitraum' }, make(t('First day'), 'from'), make(t('Last day'), 'to')), again, more, problem);
  };
  build();
  el.check = () => {
    const d = when.dates;
    let text = days?.problem() || range?.problem() || null;
    if (d && (!d.from || !d.to)) text = t('Please enter both days.');
    else if (d && !d.yearly && d.to < d.from) text = t('The end is before the start.');
    problem.textContent = text || '';
    problem.hidden = !text;
    return text;
  };
  return el;
}
