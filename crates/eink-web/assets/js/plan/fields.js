// Tag und Monat ohne Jahr, für alles, was jedes Jahr wiederkommt.
import { t } from '../core/sprache.js';
import { h } from '../core/dom.js';
import { selectField } from '../core/fields.js';
import { MONTHS } from './model.js';

const pad = (n) => String(n).padStart(2, '0');
const DAYS = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/** value "MM-TT" */
export function dayMonthField({ label, value, onChange }) {
  const day = selectField({ label: t('Day'), options: Array.from({ length: 31 }, (_, i) => ({ value: pad(i + 1), label: t('{day}|ordinal', { day: i + 1 }) })), onChange: () => emit() });
  const month = selectField({ label: t('Month'), options: MONTHS.map((name, i) => ({ value: pad(i + 1), label: name })), onChange: () => emit() });
  const el = h('fieldset', { class: 'plan-tagmonat' }, h('legend', { class: 'feld__name' }, label), h('div', { class: 'feld-paar' }, day, month));
  const emit = () => {
    const max = DAYS[Number(month.value) - 1];
    if (Number(day.value) > max) day.value = pad(max);
    onChange?.(`${month.value}-${day.value}`);
  };
  Object.defineProperty(el, 'value', { get: () => `${month.value}-${day.value}`, set: (v) => { month.value = v.slice(0, 2); day.value = v.slice(3); } });
  el.value = value;
  el.input = day.input;
  return el;
}
