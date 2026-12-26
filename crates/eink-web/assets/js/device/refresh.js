// "Aktualisieren": in Abständen oder zu festen Zeiten (gespeichert als refresh_cron).
// Ein Zeitplan, den die Auswahl nicht kennt, bleibt stehen, bis hier bewusst etwas anderes gewählt wird.
import { h, fill } from '../core/dom.js';
import { ApiError } from '../core/api.js';
import { choiceField, selectField, timeField, weekdayField } from '../core/fields.js';
import { button, iconButton, notice } from '../core/ui.js';
import { MAX_TIMES, describeCron, fromCron, inQuiet, timesText, toCron } from './times.js';

const INTERVALS = [[900, 'Alle 15 Minuten'], [1800, 'Alle 30 Minuten'], [3600, 'Jede Stunde'], [10800, 'Alle 3 Stunden'], [21600, 'Alle 6 Stunden'], [43200, 'Alle 12 Stunden'], [86400, 'Alle 24 Stunden']];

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
  if (!next.days) throw new ApiError('rejected', 'Aktualisieren: Wähle mindestens einen Tag.');
  if (next.times.some((t) => !t)) throw new ApiError('rejected', 'Aktualisieren: Bei einer Uhrzeit fehlt die Angabe.');
  next.cron = toCron(next.times, next.days);
  if (!next.cron) throw new ApiError('rejected', 'Aktualisieren: Gib mindestens eine Uhrzeit an.');
  return { refresh_cron: next.cron };
}

export function refreshFields(draft) {
  const host = h('div', { class: 'stapel' });
  const draw = () => {
    const v = draft.value;
    const stored = draft.saved.cron;
    const foreign = !!stored && !fromCron(stored);
    const mode = choiceField({
      label: 'Wann soll der Rahmen Neues holen?', layout: 'liste', value: v.mode,
      hint: 'Wetter, Termine und Nachrichten. Fotos und Plan wechseln unabhängig davon.',
      options: [
        { value: 'every', label: 'In gleichen Abständen' },
        { value: 'at', label: 'Zu festen Zeiten' },
        ...(foreign ? [{ value: 'own', label: 'Eigener Zeitplan', text: `Bisher eingestellt: ${describeCron(stored)}` }] : []),
      ],
      onChange: (value) => { draft.set({ mode: value }); draw(); host.querySelector('input:checked')?.focus(); },
    });
    const parts = [mode];
    if (v.mode === 'own') {
      parts.push(notice({ kind: 'info', title: 'Dieser Zeitplan bleibt, wie er ist', text: `Er wurde von Hand eingetragen (${stored}) und lässt sich hier nicht bearbeiten. Erst wenn du oben etwas anderes wählst und speicherst, wird er ersetzt.` }));
    } else if (foreign) {
      parts.push(notice({ kind: 'warning', text: `Beim Speichern wird dein bisheriger Zeitplan (${describeCron(stored)}: ${stored}) ersetzt.` }));
    }
    if (v.mode === 'every') {
      const options = INTERVALS.some(([s]) => s === v.interval) ? INTERVALS : [...INTERVALS, [v.interval, `Alle ${Math.round(v.interval / 60)} Minuten`]];
      parts.push(selectField({ label: 'Abstand', options: options.map(([value, label]) => ({ value: String(value), label })), value: String(v.interval), onChange: (value) => draft.set({ interval: Number(value) }) }));
    }
    if (v.mode === 'at') parts.push(...fixed(v));
    fill(host, parts);
  };

  const summary = h('p', { class: 'feld__hinweis', role: 'status' });
  const tell = () => {
    const { times, days, mode } = draft.value;
    const set = times.filter(Boolean);
    const asleep = set.filter((t) => inQuiet(t, draft.value.sleep));
    summary.textContent = mode !== 'at' || !set.length || !days ? '' : `Holt Neues ${timesText(set, days)}.${asleep.length ? ` ${asleep.join(' und ')} Uhr liegt in der Nachtruhe: Dann holt der Rahmen die Daten erst um ${draft.value.sleep.to} Uhr.` : ''}`;
  };

  const fixed = (v) => {
    const set = (times) => { draft.set({ times }); tell(); };
    const rows = v.times.map((value, i) => h('div', { class: 'device-zeit' },
      timeField({ label: v.times.length > 1 ? `Uhrzeit ${i + 1}` : 'Uhrzeit', value, onChange: (t) => set(draft.value.times.map((x, n) => (n === i ? t : x))) }),
      v.times.length > 1 && iconButton({ label: `Uhrzeit ${value || i + 1} entfernen`, icon: 'trash-2', onClick: () => { set(draft.value.times.filter((_, n) => n !== i)); draw(); host.querySelector('.device-mehr')?.focus(); } })));
    const more = v.times.length < MAX_TIMES && button({ label: 'Weitere Uhrzeit', icon: 'plus', small: true, onClick: () => { set([...draft.value.times, '18:00']); draw(); [...host.querySelectorAll('input[type=time]')].at(-1)?.focus(); } });
    if (more) more.classList.add('device-mehr');
    const days = weekdayField({ label: 'An diesen Tagen', value: v.days || [], onChange: (d) => { draft.set({ days: days.isValid() ? d : null }); tell(); } });
    if (!v.days) for (const box of days.querySelectorAll('input')) box.checked = false;
    tell();
    return [...rows, more && h('div', { class: 'knopfreihe' }, more), days, summary];
  };

  draw();
  draft.onChange(tell);
  draft.onReset(draw);
  return host;
}
