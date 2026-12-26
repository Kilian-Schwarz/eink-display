// Felder für "Wann?": besondere Tage oder jede Woche.
import { h, fill } from '../core/dom.js';
import { dateField, switchField, weekdayField, timeRangeField } from '../core/fields.js';
import { disclosure } from '../core/ui.js';
import { dayMonthField } from './fields.js';

const clone = (v) => JSON.parse(JSON.stringify(v));

/** whenForm(when, { onChange(when), oneDay, repeat }) -> Element mit .check() (Text oder null) */
export function whenForm(start, { onChange, oneDay = false, repeat = true }) {
  let when = clone(start);
  const el = h('div', { class: 'felder' });
  const problem = h('p', { class: 'feld__fehler', role: 'alert', hidden: true });
  const set = (change) => { when = { ...when, ...change }; problem.hidden = true; onChange(clone(when)); };
  let days;
  let range;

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
    const again = repeat && switchField({ label: 'Jedes Jahr wiederholen', value: yearly, onChange: (on) => {
      const year = new Date().getFullYear();
      const convert = (v) => (on ? v.slice(5) : `${year}-${v}`);
      set({ dates: { from: convert(when.dates.from), to: convert(when.dates.to), yearly: on } });
      build();
    } });
    days = weekdayField({ label: 'Nur an diesen Wochentagen', value: when.weekdays, onChange: (v) => set({ weekdays: v }) });
    range = timeRangeField({ value: when.time, onChange: (v) => set({ time: v }) });
    const limited = !!(when.time || when.weekdays.length);
    const more = disclosure({ title: 'Nur zu bestimmten Zeiten', summary: 'Sonst gilt der Tag von früh bis spät', children: [days, range] });
    more.open = limited;
    fill(el, oneDay ? make('Welcher Tag?', 'from') : h('div', { class: 'plan-zeitraum' }, make('Erster Tag', 'from'), make('Letzter Tag', 'to')), again, more, problem);
  };
  build();
  el.check = () => {
    const d = when.dates;
    let text = days?.problem() || range?.problem() || null;
    if (d && (!d.from || !d.to)) text = 'Bitte beide Tage angeben.';
    else if (d && !d.yearly && d.to < d.from) text = 'Das Ende liegt vor dem Anfang.';
    problem.textContent = text || '';
    problem.hidden = !text;
    return text;
  };
  return el;
}
