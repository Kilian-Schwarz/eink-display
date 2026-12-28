// Klartext für Werte vom Rahmen. Reine Funktionen.
import { t, tn } from '../core/sprache.js';
import { number, dayTime } from '../core/format.js';

export const PANELS = {
  waveshare_7in5_v2: { name: t('Black and white, 7.5 inch'), takes: t('about 5 seconds'), kind: 'mono' },
  waveshare_7in3_e: { name: t('Color, 7.3 inch'), takes: t('about 30 seconds'), kind: 'color' },
};
export const panelName = (type) => PANELS[type]?.name || type || t('unknown');

export const signal = (value) => (value === null || value === undefined ? null : value >= 65 ? t('good signal') : value >= 40 ? t('fair signal') : t('weak signal'));

/** Name, wie ihn das Netz erlaubt: "Küche oben" -> "Kueche-oben" */
export const netName = (text) => text.trim().replace(/[äöüÄÖÜß]/g, (c) => ({ ä: 'ae', ö: 'oe', ü: 'ue', Ä: 'Ae', Ö: 'Oe', Ü: 'Ue', ß: 'ss' }[c]))
  .replace(/[^A-Za-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 63);

export function sourceProblem(source) {
  const said = { source: source.key_label, time: source.failing_since && dayTime(source.failing_since) };
  const since = !!source.failing_since;
  const code = source.error?.http;
  if (code === 401 || code === 403) return since ? t('{source}: Access has been denied since {time}. Check the link or the key.', said) : t('{source}: Access was denied. Check the link or the key.', said);
  if (code === 404) return since ? t('{source}: Nothing has been found at this address since {time}. Check the link.', said) : t('{source}: There is nothing at this address anymore. Check the link.', said);
  return since ? t('{source}: not reachable since {time}. Check the internet connection. Until then the frame shows the last data.', said) : t('{source}: not reachable. Check the internet connection. Until then the frame shows the last data.', said);
}

const share = (percent) => (percent < 1 ? t('less than 1%') : t('{n}%', { n: number(percent) }));
const years = (n) => (n < 1 ? t('less than a year') : n < 1.5 ? t('about a year') : t('about {n} years', { n: number(n) }));

/** Sätze zur Beanspruchung. Nur aus gemeldeten Werten, nie geschätzte Zahlen dazu. */
export function wearText(wear) {
  const f = wear.forecast;
  const perDay = f.per_day_full + f.per_day_partial;
  const rows = [
    [t('Full pictures so far'), wear.at_least ? t('at least {n}', { n: number(wear.full) }) : number(wear.full)],
    [t('Small areas so far, such as a clock'), number(wear.partial)],
    [t('Average per day'), perDay === 0 ? t('no full day counted yet') : perDay < 1 ? t('less than one') : number(perDay)],
  ];
  if (f.used_percent !== null) rows.push([t('Rated refreshes used'), share(f.used_percent)]);
  if (f.age_percent !== null) rows.push([t('Rated years passed'), share(f.age_percent)]);
  let outlook;
  if (f.level === 'reached') outlook = '';
  else if (perDay === 0) outlook = t('Once a full day has been counted, you will see an estimate here.');
  else if (f.years_left === null) outlook = t('The manufacturer gives no figure for this display that would allow an estimate. That is why we only show the counters.');
  else if (f.limited_by === 'age') outlook = t('The years rated by the manufacturer end in {years_left}. At the current pace, the number of refreshes lasts longer than that. Displays usually keep working afterwards.', { years_left: years(f.years_left) });
  else outlook = t('At the current pace, the rated number of refreshes is reached in {years_left}. Displays usually keep working afterwards.', { years_left: years(f.years_left) });
  const level = {
    pace: { kind: 'warning', title: t('The pace is high'), text: t('The frame refreshes so often that the rated refreshes run out before the rated years. Set a clock to every 5 minutes or less often, or change photos less often.') },
    near: { kind: 'warning', title: t('80% reached'), text: t('You do not need to do anything. Change the picture less often if you want the display to last longer.') },
    reached: { kind: 'warning', title: t('The rated number has been reached'), text: t('The display can keep running. If the picture gets worse, replace the display.') },
  }[f.level];
  return { rows, outlook, level };
}

export const freeSpace = (mb) => (mb >= 1024 ? `${number(mb / 1024, 1)} GB` : `${number(mb)} MB`);
export function uptime(s) {
  if (s < 3600) return tn(Math.max(1, Math.round(s / 60)), '{n} minute', '{n} minutes');
  if (s < 172800) return tn(Math.round(s / 3600), '{n} hour', '{n} hours');
  return tn(Math.round(s / 86400), '{n} day', '{n} days');
}
