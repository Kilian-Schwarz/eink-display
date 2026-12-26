// Klartext für Werte vom Rahmen. Reine Funktionen.
import { number, plural, dayTime } from '../core/format.js';

export const PANELS = {
  waveshare_7in5_v2: { name: 'Schwarz-Weiß, 7,5 Zoll', takes: 'etwa 5 Sekunden', kind: 'mono' },
  waveshare_7in3_e: { name: 'Farbe, 7,3 Zoll', takes: 'etwa 30 Sekunden', kind: 'color' },
};
export const panelName = (type) => PANELS[type]?.name || type || 'unbekannt';

export const signal = (value) => (value === null || value === undefined ? null : value >= 65 ? 'guter Empfang' : value >= 40 ? 'mittlerer Empfang' : 'schwacher Empfang');

/** Name, wie ihn das Netz erlaubt: "Küche oben" -> "Kueche-oben" */
export const netName = (text) => text.trim().replace(/[äöüÄÖÜß]/g, (c) => ({ ä: 'ae', ö: 'oe', ü: 'ue', Ä: 'Ae', Ö: 'Oe', Ü: 'Ue', ß: 'ss' }[c]))
  .replace(/[^A-Za-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 63);

export function sourceProblem(source) {
  const since = source.failing_since ? ` seit ${dayTime(source.failing_since)}` : '';
  const e = source.error;
  if (e?.http === 401 || e?.http === 403) return `${source.key_label}: Der Zugang wurde abgelehnt${since}. Prüfe den Link oder den Schlüssel.`;
  if (e?.http === 404) return `${source.key_label}: Unter der Adresse gibt es${since} nichts mehr. Prüfe den Link.`;
  return `${source.key_label}: nicht erreichbar${since}. Prüfe das Internet. Der Rahmen zeigt solange den letzten Stand.`;
}

const share = (percent) => (percent < 1 ? 'weniger als 1 %' : `${number(percent)} %`);
const years = (n) => (n < 1 ? 'weniger als einem Jahr' : n < 1.5 ? 'etwa einem Jahr' : `etwa ${number(n)} Jahren`);

/** Sätze zur Beanspruchung. Nur aus gemeldeten Werten, nie geschätzte Zahlen dazu. */
export function wearText(wear) {
  const f = wear.forecast;
  const perDay = f.per_day_full + f.per_day_partial;
  const rows = [
    ['Ganze Bilder bisher', `${wear.at_least ? 'mindestens ' : ''}${number(wear.full)}`],
    ['Kleine Ausschnitte bisher, z. B. eine Uhr', number(wear.partial)],
    ['Im Schnitt pro Tag', perDay === 0 ? 'noch kein ganzer Tag gezählt' : perDay < 1 ? 'weniger als eins' : number(perDay)],
  ];
  if (f.used_percent !== null) rows.push(['Vom Nennwert der Aktualisierungen verbraucht', share(f.used_percent)]);
  if (f.age_percent !== null) rows.push(['Von den Nennjahren vergangen', share(f.age_percent)]);
  let outlook;
  if (f.level === 'reached') outlook = '';
  else if (perDay === 0) outlook = 'Sobald ein ganzer Tag gezählt ist, steht hier eine Schätzung.';
  else if (f.years_left === null) outlook = 'Für dieses Display gibt es keine Herstellerangabe, aus der sich eine Dauer schätzen lässt. Darum zeigen wir nur die Zähler.';
  else if (f.limited_by === 'age') outlook = `Die vom Hersteller genannten Jahre enden in ${years(f.years_left)}. Die Zahl der Aktualisierungen reicht beim jetzigen Tempo länger. Danach läuft das Display meist weiter.`;
  else outlook = `Beim jetzigen Tempo ist der Nennwert der Aktualisierungen in ${years(f.years_left)} erreicht. Danach läuft das Display meist weiter.`;
  const level = {
    pace: { kind: 'warning', title: 'Das Tempo ist hoch', text: 'Der Rahmen aktualisiert so oft, dass die Aktualisierungen vor den Jahren aufgebraucht sind. Stelle eine Uhr auf 5 Minuten oder seltener, oder wechsle Fotos seltener.' },
    near: { kind: 'warning', title: '80 % sind erreicht', text: 'Du musst nichts tun. Stelle seltener um, wenn das Display länger halten soll.' },
    reached: { kind: 'warning', title: 'Der Nennwert ist erreicht', text: 'Das Display darf weiterlaufen. Lässt das Bild nach, tausche das Display.' },
  }[f.level];
  return { rows, outlook, level };
}

export const freeSpace = (mb) => (mb >= 1024 ? `${number(mb / 1024, 1)} GB` : `${number(mb)} MB`);
export function uptime(s) {
  if (s < 3600) return plural(Math.max(1, Math.round(s / 60)), 'Minute', 'Minuten');
  if (s < 172800) return plural(Math.round(s / 3600), 'Stunde', 'Stunden');
  return plural(Math.round(s / 86400), 'Tag', 'Tage');
}
