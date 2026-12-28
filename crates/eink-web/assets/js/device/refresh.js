// "Aktualisieren": in Abständen oder zu festen Zeiten (gespeichert als refresh_cron).
// Ein Zeitplan, den die Auswahl nicht kennt, bleibt stehen, bis hier bewusst etwas anderes gewählt wird.
import { t } from '../core/sprache.js';
import { h, fill } from '../core/dom.js';
import { ApiError } from '../core/api.js';
import { choiceField, selectField, timeField, weekdayField } from '../core/fields.js';
import { button, iconButton, notice } from '../core/ui.js';
import { MAX_TIMES, describeCron, fromCron, inQuiet, joined, timesText, toCron } from './times.js';

const INTERVALS = [[900, t('Every 15 minutes')], [1800, t('Every 30 minutes')], [3600, t('Every hour')], [10800, t('Every 3 hours')], [21600, t('Every 6 hours')], [43200, t('Every 12 hours')], [86400, t('Every 24 hours')]];

export function refreshValue(settings) {
  const cron = (settings.refresh_cron || '').trim();
  const known = cron ? fromCron(cron) : null;
  return {
    mode: cron ? (known ? 'at' : 'own') : 'every',
    interval: settings.refresh_interval || 3600,
    times: known?.times || ['06:00'],
    days: known?.days || [],
    cron,
  };
}

/** Was an /update_settings geht; leer, wenn sich nichts geändert hat. Ändert next.cron. */
export function refreshPatch(next, old) {
  const same = ['mode', 'interval', 'times', 'days'].every((k) => JSON.stringify(next[k]) === JSON.stringify(old[k]));
  if (same || next.mode === 'own') return {};
  // Der Abstand löscht auf dem Rahmen den Zeitplan, darum nur mit ausdrücklicher Wahl.
  if (next.mode === 'every') { next.cron = ''; return { refresh_interval: next.interval }; }
  if (!next.days) throw new ApiError('rejected', t('Refresh: Choose at least one day.'));
  if (next.times.some((at) => !at)) throw new ApiError('rejected', t('Refresh: One of the times is empty.'));
  next.cron = toCron(next.times, next.days);
  if (!next.cron) throw new ApiError('rejected', t('Refresh: Enter at least one time.'));
  return { refresh_cron: next.cron };
}

export function refreshFields(draft) {
  const host = h('div', { class: 'stapel' });
  const draw = () => {
    const v = draft.value;
    const stored = draft.saved.cron;
    const foreign = !!stored && !fromCron(stored);
    const mode = choiceField({
      label: t('When should the frame get new content?'), layout: 'liste', value: v.mode,
      hint: t('Weather, events and news. Photos and schedule change independently of this.'),
      options: [
        { value: 'every', label: t('At regular intervals') },
        { value: 'at', label: t('At set times') },
        ...(foreign ? [{ value: 'own', label: t('Custom schedule'), text: t('Current setting: {words}', { words: describeCron(stored) }) }] : []),
      ],
      onChange: (value) => { draft.set({ mode: value }); draw(); host.querySelector('input:checked')?.focus(); },
    });
    const parts = [mode];
    if (v.mode === 'own') {
      parts.push(notice({ kind: 'info', title: t('This schedule stays as it is'), text: t('It was entered by hand ({stored}) and cannot be edited here. It is only replaced when you choose something else above and save.', { stored }) }));
    } else if (foreign) {
      parts.push(notice({ kind: 'warning', text: t('Saving replaces your current schedule ({words}: {stored}).', { words: describeCron(stored), stored }) }));
    }
    if (v.mode === 'every') {
      const options = INTERVALS.some(([s]) => s === v.interval) ? INTERVALS : [...INTERVALS, [v.interval, t('Every {n} minutes', { n: Math.round(v.interval / 60) })]];
      parts.push(selectField({ label: t('Interval'), options: options.map(([value, label]) => ({ value: String(value), label })), value: String(v.interval), onChange: (value) => draft.set({ interval: Number(value) }) }));
    }
    if (v.mode === 'at') parts.push(...fixed(v));
    fill(host, parts);
  };

  const summary = h('p', { class: 'feld__hinweis', role: 'status' });
  const tell = () => {
    const { times, days, mode } = draft.value;
    const set = times.filter(Boolean);
    const asleep = set.filter((at) => inQuiet(at, draft.value.sleep));
    summary.textContent = mode !== 'at' || !set.length || !days ? '' : [t('Gets new content {when}.', { when: timesText(set, days) }), asleep.length && t('The frame rests at night: Instead of {times}, it gets the data at {to}.', { times: joined(asleep), to: draft.value.sleep.to })].filter(Boolean).join(' ');
  };

  const fixed = (v) => {
    const set = (times) => { draft.set({ times }); tell(); };
    const rows = v.times.map((value, i) => h('div', { class: 'device-zeit' },
      timeField({ label: v.times.length > 1 ? t('Time {n}', { n: i + 1 }) : t('Time'), value, onChange: (at) => set(draft.value.times.map((x, n) => (n === i ? at : x))) }),
      v.times.length > 1 && iconButton({ label: t('Remove time {time}', { time: value || i + 1 }), icon: 'trash-2', onClick: () => { set(draft.value.times.filter((_, n) => n !== i)); draw(); host.querySelector('.device-mehr')?.focus(); } })));
    const more = v.times.length < MAX_TIMES && button({ label: t('Add a time'), icon: 'plus', small: true, onClick: () => { set([...draft.value.times, '18:00']); draw(); [...host.querySelectorAll('input[type=time]')].at(-1)?.focus(); } });
    if (more) more.classList.add('device-mehr');
    const days = weekdayField({ label: t('On these days'), value: v.days || [], onChange: (d) => { draft.set({ days: days.isValid() ? d : null }); tell(); } });
    if (!v.days) for (const box of days.querySelectorAll('input')) box.checked = false;
    tell();
    return [...rows, more && h('div', { class: 'knopfreihe' }, more), days, summary];
  };

  draw();
  draft.onChange(tell);
  draft.onReset(draw);
  return host;
}
