// Feste Uhrzeiten <-> Cron-Ausdruck (`refresh_cron`). Reine Funktionen, Tests in dev/times.test.mjs.
// Wochentage wie im Vertrag: mo..su, leer heißt jeden Tag. Mehrere Ausdrücke trennt ";".
import { WEEKDAYS, listed } from '../core/format.js';
import { t, tn } from '../core/sprache.js';

export const MAX_TIMES = 8;
const DAYS = ['su', 'mo', 'tu', 'we', 'th', 'fr', 'sa'];
const WEEK = ['mo', 'tu', 'we', 'th', 'fr', 'sa', 'su'];
const NAMES = Object.fromEntries(WEEKDAYS.map(([id, , name]) => [id, name]));
const two = (n) => String(n).padStart(2, '0');

const numbers = (text, max) => {
  if (!/^\d+(,\d+)*$/.test(text)) return null;
  const list = text.split(',').map(Number);
  return list.every((n) => n <= max) ? list : null;
};

/** "*", "1,3" oder "1-5" als Tagesliste; 7 ist wie 0 der Sonntag. */
const weekdaysOf = (text) => {
  if (text === '*') return [];
  const set = new Set();
  for (const part of text.split(',')) {
    const m = /^([0-7])(?:-([0-7]))?$/.exec(part);
    if (!m || (m[2] !== undefined && Number(m[2]) < Number(m[1]))) return null;
    for (let d = Number(m[1]); d <= Number(m[2] ?? m[1]); d++) set.add(DAYS[d % 7]);
  }
  return set.size === 7 ? [] : WEEK.filter((d) => set.has(d));
};

/** Cron -> { times: ['06:00'], days: [] } oder null, wenn die Auswahl ihn nicht genau abbilden kann. */
export function fromCron(spec) {
  const times = new Set();
  let days = null;
  for (const part of String(spec || '').split(';')) {
    const f = part.trim().split(/\s+/);
    if (f.length !== 5 || f[2] !== '*' || f[3] !== '*') return null;
    const minutes = numbers(f[0], 59);
    const hours = numbers(f[1], 23);
    const own = weekdaysOf(f[4]);
    if (!minutes || !hours || !own || (days && days.join() !== own.join())) return null;
    days = own;
    for (const h of hours) for (const m of minutes) times.add(`${two(h)}:${two(m)}`);
    if (times.size > MAX_TIMES) return null;
  }
  return { times: [...times].sort(), days };
}

/** Uhrzeiten "HH:MM" und Tage -> Cron. Leer, wenn keine Uhrzeit dabei ist. */
export function toCron(times, days = []) {
  const dow = !days.length || days.length === 7 ? '*' : WEEK.filter((d) => days.includes(d)).map((d) => DAYS.indexOf(d)).join(',');
  const byMinute = new Map();
  for (const at of [...new Set(times.filter(Boolean))].sort()) {
    const [h, m] = at.split(':').map(Number);
    byMinute.set(m, [...(byMinute.get(m) || []), h]);
  }
  return [...byMinute].map(([m, hours]) => `${m} ${hours.join(',')} * * ${dow}`).join(';');
}

/** "A and B", for a sentence about each of them */
export const joined = (items) => items.reduce((a, b) => t('{a} and {b}', { a, b }));

export function daysText(days) {
  if (!days.length || days.length === 7) return t('every day');
  if (days.join() === 'mo,tu,we,th,fr') return t('Monday to Friday');
  if (days.join() === 'sa,su') return t('on weekends');
  return listed(days.map((d) => NAMES[d]));
}

export const timesText = (times, days) => t('{days} at {times}', { days: daysText(days), times: listed([...new Set(times.filter(Boolean))].sort()) });

/** Ein Ausdruck, den die Auswahl nicht kennt, so gut es geht in Worten. */
export function describeCron(spec) {
  const known = fromCron(spec);
  if (known) return timesText(known.times, known.days);
  const f = String(spec).trim().split(/\s+/);
  if (f.length === 5 && !spec.includes(';') && f[2] === '*' && f[3] === '*') {
    const [minute, hour] = f;
    const days = weekdaysOf(f[4]);
    const when = (rhythm) => (days.length ? `${rhythm}, ${daysText(days)}` : rhythm);
    const step = /^\*\/(\d+)$/.exec(minute);
    const every = /^\*\/(\d+)$/.exec(hour);
    const span = /^(\d+)-(\d+)$/.exec(hour);
    if (days && hour === '*' && step) return when(tn(Number(step[1]), 'every {n} minute', 'every {n} minutes'));
    if (days && hour === '*' && minute === '*') return when(t('every minute'));
    if (days && /^\d+$/.test(minute)) {
      if (hour === '*') return when(t('every hour'));
      if (every) return when(tn(Number(every[1]), 'every {n} hour', 'every {n} hours'));
      if (span) return when(t('every hour from {from}:00 to {to}:00', { from: span[1], to: span[2] }));
    }
  }
  return t('at special times');
}

/** Liegt "HH:MM" in der Nachtruhe { from, to }? Über Mitternacht erlaubt. */
export const inQuiet = (time, quiet) => !!quiet?.from && !!quiet?.to && (quiet.from < quiet.to ? time >= quiet.from && time < quiet.to : time >= quiet.from || time < quiet.to);
