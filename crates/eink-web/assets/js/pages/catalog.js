// Was es an Elementen gibt und was man daran einstellen kann. Reine Daten.
// def ist der Wert, den der Rahmen ohne Angabe nimmt. Er wird angezeigt, aber nie ungefragt gespeichert.
import { todayHere } from '../core/format.js';
import { quietText } from '../core/pickups.js';

const ALIASES = { 'i-text': 'text', textbox: 'text' };
export const kindOf = (el) => ALIASES[el.type] || el.type;

const LAYOUT = (def) => ({ key: 'layout', kind: 'layout', label: 'Darstellung', def });
const CUSTOM = { key: 'customTemplate', kind: 'template', label: 'Eigenes Format', def: '', when: (p) => p.layout === 'custom' };
/** Zählt das Element ab einem Tag aufwärts? */
export const countsUp = (p) => p?.target?.kind === 'since';
export const UNITS = [{ value: 'days', label: 'Tage' }, { value: 'weeks', label: 'Wochen' }, { value: 'months', label: 'Monate' }, { value: 'years', label: 'Jahre' }, { value: 'years_months', label: 'Jahre und Monate' }, { value: 'full', label: 'Jahre, Monate und Tage' }];
export const ROUND = { label: 'Runde Zahlen feiern', hint: 'Für einen Tag steht dort „1000 Tage!“. Bei 100 und allen 500 Tagen und an jedem Jahrestag.', text: 'Satz an diesem Tag', example: 'Zum Beispiel „Heute gibt es Kuchen“' };
const COUNT = (key, label, def, max, unit) => ({ key, kind: 'number', label, def, min: 1, max, unit });
const PLACE = { kind: 'place' };
const HOUR = (key, label, def, from, to, hint) => ({ key, kind: 'select', number: true, label, def, hint, options: Array.from({ length: to - from + 1 }, (_, i) => ({ value: String(from + i), label: `${from + i} Uhr` })) });
const CHECK = (label) => ({ kind: 'check', label });
const ZONE = { key: 'timezone', kind: 'zone', label: 'Zeitzone', def: '', more: true };

/** Für alles mit Text. */
const filled = (p) => p.fontFill === true || p.fontFill === 'true';
const DATED = (p, type) => type === 'widget_clock' && ['digital_with_date', 'full', 'date_only'].includes(p.layout);
export const TEXT_LOOK = [
  { kind: 'arrange' },
  { key: 'fontFill', kind: 'switch', label: 'Schrift füllt das Feld', def: false, redraw: true, hint: 'So groß, wie das Feld es zulässt.' },
  { key: 'fontSize', kind: 'number', label: 'Schriftgröße', min: 8, max: 200, unit: 'Punkte', when: (p) => !filled(p) },
  { key: 'dateFormat', kind: 'select', label: 'Datum schreiben als', def: 'auto', options: [{ value: 'auto', label: 'Automatisch' }, { value: 'long', label: 'Freitag, 25. Dezember' }, { value: 'long_year', label: 'Freitag, 25. Dezember 2026' }, { value: 'short', label: 'Fr, 25. Dez.' }, { value: 'numeric', label: '25.12.2026' }, { value: 'day', label: '25.12.' }], when: DATED },
  { key: 'dateScale', kind: 'select', label: 'Größe des Datums', def: 'auto', options: [{ value: 'auto', label: 'Automatisch' }, { value: '30', label: 'Klein (30 % der Uhrzeit)' }, { value: '45', label: 'Mittel (45 %)' }, { value: '70', label: 'Groß (70 %)' }, { value: '100', label: 'So groß wie die Uhrzeit' }], when: (p, type) => DATED(p, type) && p.layout !== 'date_only' },
  { key: 'fontFamily', kind: 'font', label: 'Schriftart', def: '' },
  { key: 'fontWeight', kind: 'flag', label: 'Fett', on: 'bold', off: 'normal' },
  { key: 'fontStyle', kind: 'flag', label: 'Kursiv', on: 'italic', off: 'normal' },
  { key: 'textAlign', kind: 'choice', label: 'Ausrichtung', def: 'left', options: [{ value: 'left', label: 'Links' }, { value: 'center', label: 'Mitte' }, { value: 'right', label: 'Rechts' }] },
  { key: 'verticalAlign', kind: 'choice', label: 'Höhe im Feld', def: 'top', options: [{ value: 'top', label: 'Oben' }, { value: 'middle', label: 'Mitte' }, { value: 'bottom', label: 'Unten' }] },
  { key: 'color', kind: 'color', label: 'Schriftfarbe', def: '#000000' },
  { key: 'fit', kind: 'select', label: 'Wenn der Text nicht passt', def: 'shrink', options: [{ value: 'shrink', label: 'Schrift verkleinern' }, { value: 'grow', label: 'Feld nach unten vergrößern' }, { value: 'ellipsis', label: 'Mit … abkürzen' }], when: (p) => !filled(p) },
  { key: 'minFontSize', kind: 'number', label: 'Kleinste Schriftgröße', def: 10, min: 6, max: 60, when: (p) => (p.fit || 'shrink') === 'shrink' },
];
const EMPTY = [
  { key: 'whenEmpty', kind: 'choice', label: 'Wenn es nichts zu zeigen gibt', def: 'hide', options: [{ value: 'hide', label: 'Ausblenden' }, { value: 'text', label: 'Text zeigen' }], more: true },
  { key: 'emptyText', kind: 'text', label: 'Text, wenn es nichts gibt', def: '', when: (p) => p.whenEmpty === 'text', more: true },
];
const AGE = (def) => ({ key: 'maxAgeHours', kind: 'number', label: 'Alte Daten höchstens so lange zeigen', def, min: 1, max: 336, unit: 'Stunden', more: true });

const TICK = [
  { key: 'tickMinutes', kind: 'tick', number: true, label: 'Die Uhr geht weiter', def: 5, options: [{ value: '1', label: 'jede Minute' }, { value: '5', label: 'alle 5 Minuten' }, { value: '10', label: 'alle 10 Minuten' }, { value: '0', label: 'nur, wenn sich das Bild ohnehin ändert' }], when: (p, type) => showsTime(type, p) },
  { key: 'colorTickMinutes', kind: 'select', number: true, label: 'Auf einem Farbdisplay', def: 0, options: [{ value: '0', label: 'Datum statt Uhrzeit' }, { value: '60', label: 'Uhrzeit, jede Stunde neu' }, { value: '30', label: 'Uhrzeit, alle 30 Minuten neu' }, { value: '15', label: 'Uhrzeit, alle 15 Minuten neu' }], hint: 'Ein Farbdisplay flackert bei jedem Wechsel gut 20 Sekunden und nutzt sich dabei ab. Schwarz-Weiß ist davon nicht betroffen.', when: (p, type) => showsTime(type, p), more: true },
  { key: 'whenQuiet', kind: 'choice', label: 'In der Ruhezeit', def: (type) => (type === 'widget_clock' ? 'date' : 'hide'), options: [{ value: 'date', label: 'Datum zeigen' }, { value: 'hide', label: 'Ausblenden' }], when: (p, type) => showsTime(type, p), more: true },
];
/** Zeigt dieses Element eine laufende Uhrzeit? */
export function showsTime(type, p = {}) {
  if (type === 'widget_clock') return p.layout === 'custom' ? /%(HH|hh|MM|SS)%/.test(p.customTemplate || '%HH%:%MM%') : p.layout !== 'date_only';
  if (type === 'widget_timer') return countsUp(p) ? false : p.layout === 'custom' ? /%(hours|minutes|seconds|total_hours)%/.test(p.customTemplate || '') : p.layout !== 'days_only';
  return false;
}

export const STATES = { DE: 'Ganz Deutschland', BW: 'Baden-Württemberg', BY: 'Bayern', BE: 'Berlin', BB: 'Brandenburg', HB: 'Bremen', HH: 'Hamburg', HE: 'Hessen', MV: 'Mecklenburg-Vorpommern', NI: 'Niedersachsen', NW: 'Nordrhein-Westfalen', RP: 'Rheinland-Pfalz', SL: 'Saarland', SN: 'Sachsen', ST: 'Sachsen-Anhalt', SH: 'Schleswig-Holstein', TH: 'Thüringen' };

/** group ordnet das Fenster "Hinzufügen", size ist die Startgröße, start sind die Einstellungen beim Anlegen. */
export const ELEMENTS = {
  text: { name: 'Text', icon: 'type', group: 'Eigenes', about: 'Überschrift, Notiz oder Gruß', size: [300, 60], font: 24, start: { text: 'Dein Text', fontSize: 32, fontFamily: 'Arial', color: '#000000', textAlign: 'left', fit: 'shrink' }, fields: [{ kind: 'greeting', label: 'Text' }] },
  image: { name: 'Foto', icon: 'image', group: 'Eigenes', about: 'Ein Bild, das stehen bleibt', size: [320, 240], start: { image: '', resizeMode: 'cover' }, look: 'image',
    fields: [{ kind: 'photo' }, { key: 'everyMinutes', kind: 'every', label: 'Wann kommt ein neues Foto?', when: (p) => p.source?.kind === 'album' }, { key: 'order', kind: 'order', label: 'Reihenfolge', when: (p) => p.source?.kind === 'album' }] },
  shape: { name: 'Fläche', icon: 'square', group: 'Eigenes', about: 'Kasten, Balken oder Linie', size: [240, 120], start: { fill: 'transparent', stroke: '#000000', strokeWidth: 3, rx: 0, ry: 0 }, look: 'shape', fields: [] },
  widget_clock: { name: 'Uhr und Datum', icon: 'clock', group: 'Zeit', about: 'Uhrzeit, Datum oder beides', size: [360, 120], font: 48, start: { layout: 'full', fontSize: 40, fit: 'shrink' }, fields: [LAYOUT('digital_large'), CUSTOM, ...TICK, ZONE] },
  widget_calendar: { name: 'Kalender', icon: 'calendar-days', group: 'Zeit', about: 'Termine aus Google, Apple oder Outlook', size: [380, 280], font: 13, start: { layout: 'agenda', icalUrl: '', maxEvents: 6, daysAhead: 14, showTime: true, title: 'Termine', fontSize: 20, fit: 'shrink', minFontSize: 14 },
    fields: [{ key: 'icalUrl', kind: 'calendar', label: 'Kalender' }, CHECK('Termine prüfen'), { key: 'title', kind: 'text', label: 'Überschrift', def: '' }, LAYOUT('list'), CUSTOM, COUNT('maxEvents', 'Höchstens so viele Termine', 5, 20), COUNT('daysAhead', 'So weit voraus', 7, 365, 'Tage'), { key: 'showTime', kind: 'switch', label: 'Uhrzeit anzeigen', def: true }, ...EMPTY, AGE(72)] },
  widget_timer: { name: 'Countdown', icon: 'timer', group: 'Zeit', about: 'Noch so viele Tage bis …', size: [320, 140], font: 24, start: { layout: 'days_only', label: 'Weihnachten', target: { kind: 'yearly', date: '12-24' }, fontSize: 40, textAlign: 'center', fit: 'shrink' },
    fields: [{ kind: 'target' }, { ...LAYOUT('countdown_large'), when: (p) => !countsUp(p) },
      { key: 'layout', kind: 'select', label: 'Darstellung', def: 'days_only', when: countsUp, options: [{ value: 'days_only', label: '1204 Tage zusammen' }, { value: 'since_line', label: 'Seit 1204 Tagen zusammen' }, { value: 'label_above', label: 'Text oben, Zahl darunter' }, { value: 'tally', label: 'Strichliste' }, { value: 'custom', label: 'Eigenes Format' }] },
      { ...CUSTOM, placeholders: (p) => (countsUp(p) ? ['%since%', '%value%', '%days%', '%weeks%', '%months%', '%years%', '%months_left%', '%days_left%', '%start%', '%label%'] : null) },
      { key: 'milestones', kind: 'switch', label: ROUND.label, hint: ROUND.hint, def: false, redraw: true, when: countsUp }, { key: 'milestoneText', kind: 'text', label: ROUND.text, hint: ROUND.example, def: '', when: (p) => countsUp(p) && !!p.milestones },
      ...TICK, { key: 'afterEnd', kind: 'choice', label: 'Nach dem Termin', def: 'hide', options: [{ value: 'hide', label: 'Ausblenden' }, { value: 'text', label: 'Text zeigen' }], when: (p) => !['yearly', 'since'].includes(p.target?.kind), more: true }, { key: 'finishedText', kind: 'text', label: 'Text nach dem Termin', def: '', when: (p) => p.afterEnd === 'text' && !['yearly', 'since'].includes(p.target?.kind), more: true }] },
  widget_holidays: { name: 'Feiertage', icon: 'star', group: 'Zeit', about: 'Der nächste Feiertag in deinem Bundesland', size: [380, 110], font: 13, start: { layout: 'next_countdown', state: 'DE', fontSize: 22, fit: 'shrink' }, fields: [{ key: 'state', kind: 'select', label: 'Bundesland', def: 'DE', options: Object.entries(STATES).map(([value, label]) => ({ value, label })) }, LAYOUT('next_countdown'), CUSTOM, { ...COUNT('count', 'Anzahl', 3, 10), when: (p) => p.layout === 'list' }, ZONE] },
  widget_birthdays: { name: 'Geburtstage', icon: 'gift', group: 'Zeit', about: 'Wer als Nächstes Geburtstag oder Jahrestag hat', size: [380, 130], font: 13, start: { fontSize: 24, fit: 'shrink' },
    fields: [{ kind: 'people' }, COUNT('count', 'Höchstens so viele Einträge', 3, 10), { key: 'daysAhead', kind: 'number', label: 'So weit voraus', def: 14, min: 0, max: 366, unit: 'Tage', hint: '0 zeigt nur, wer heute dran ist.' }, { key: 'showAge', kind: 'switch', label: 'Alter und Jahre zeigen', def: true, hint: 'Nur bei Einträgen mit Jahr.' }, ...EMPTY, ZONE] },
  widget_pickups: { name: 'Müllabfuhr', icon: 'trash-2', group: 'Zeit', about: 'Welche Tonne morgen raus muss', size: [460, 110], font: 24, start: { layout: 'notice', icalUrl: '', fontSize: 32, fit: 'shrink', verticalAlign: 'middle' },
    fields: [{ kind: 'pickups' }, { key: 'layout', kind: 'choice', label: 'Was zeigen?', def: 'notice', options: [{ value: 'notice', label: 'Nur wenn es so weit ist' }, { value: 'list', label: 'Nächste Termine' }] }, { ...COUNT('count', 'Höchstens so viele Tage', 4, 10), when: (p) => p.layout === 'list' },
      { ...HOUR('fromHour', 'Am Vortag ab', 12, 0, 23, 'Dann steht dort zum Beispiel „Morgen: Restmüll rausstellen“.'), when: (p) => p.layout !== 'list' }, HOUR('untilHour', 'Am Tag selbst bis', 12, 1, 24, 'Danach ist die Tonne geleert und der Termin verschwindet.'), ...EMPTY, ZONE] },
  widget_progress: { name: 'Fortschritt', icon: 'battery', group: 'Zeit', about: 'Wie viel vom Jahr schon vorbei ist', size: [360, 70], font: 18, start: { period: 'year', layout: 'bar_percent', fontSize: 24, fit: 'shrink' }, fields: [{ key: 'period', kind: 'choice', label: 'Zeitraum', def: 'year', options: [{ value: 'year', label: 'Jahr' }, { value: 'month', label: 'Monat' }, { value: 'week', label: 'Woche' }, { value: 'day', label: 'Tag' }] }, LAYOUT('bar_percent'), CUSTOM, { key: 'barWidth', kind: 'number', label: 'Länge des Balkens', def: 20, min: 5, max: 60, more: true }, ZONE] },
  widget_weather: { name: 'Wetter', icon: 'cloud-sun', group: 'Von draußen', about: 'Temperatur und Wetterlage jetzt', size: [240, 90], font: 18, start: { layout: 'compact', fontSize: 32, fit: 'shrink' }, fields: [PLACE, CHECK('Wetter prüfen'), LAYOUT('compact'), CUSTOM, ...EMPTY, AGE(6)] },
  widget_forecast: { name: 'Wettervorhersage', icon: 'sun', group: 'Von draußen', about: 'Die nächsten Tage', size: [360, 160], font: 13, start: { layout: 'vertical', days: 4, fontSize: 20, fit: 'shrink' }, fields: [PLACE, CHECK('Vorhersage prüfen'), COUNT('days', 'Tage', 3, 7), LAYOUT('vertical'), CUSTOM, ...EMPTY, AGE(6)] },
  widget_umbrella: { name: 'Schirm-Hinweis', icon: 'umbrella', group: 'Von draußen', about: 'Erscheint nur, wenn heute Regen erwartet wird', size: [460, 56], font: 18, start: { fromHour: 7, toHour: 20, fontSize: 24, fit: 'shrink', verticalAlign: 'middle' },
    fields: [PLACE, HOUR('fromHour', 'Regen beachten ab', 7, 0, 12), HOUR('toHour', 'Regen beachten bis', 20, 13, 24, 'Der Hinweis erscheint nur, wenn heute in dieser Zeit Regen erwartet wird. Sonst bleibt das Feld leer.')] },
  widget_news: { name: 'Nachrichten', icon: 'newspaper', group: 'Von draußen', about: 'Schlagzeilen einer Nachrichtenseite', size: [380, 220], font: 13, start: { layout: 'headlines', feedUrl: '', maxItems: 4, title: 'Nachrichten', fontSize: 18, fit: 'shrink', minFontSize: 14 },
    fields: [{ key: 'feedUrl', kind: 'url', label: 'Adresse des Feeds', def: '', hint: 'Viele Nachrichtenseiten bieten sie unter „RSS“ an.' }, CHECK('Nachrichten prüfen'), { key: 'title', kind: 'text', label: 'Überschrift', def: '' }, LAYOUT('headlines'), CUSTOM, COUNT('maxItems', 'Höchstens so viele Meldungen', 3, 10), { key: 'showDescription', kind: 'switch', label: 'Mit kurzem Text', def: false, when: (p) => (p.layout || 'headlines') === 'headlines' }, ...EMPTY, AGE(24)] },
  widget_hass: { name: 'Home Assistant', icon: 'house', group: 'Technik', about: 'Temperatur, Alarm oder Anwesenheit', size: [280, 90], font: 18, start: { hassMode: 'temperature', entityId: '', label: '', fontSize: 24, fit: 'shrink' },
    fields: [{ key: 'hassMode', kind: 'choice', label: 'Was zeigen?', def: 'temperature', options: [{ value: 'temperature', label: 'Messwert' }, { value: 'alarm', label: 'Alarm' }, { value: 'presence', label: 'Anwesenheit' }] }, { key: 'entityId', kind: 'entity', label: 'Geräte', def: '' }, CHECK('Werte prüfen'), { key: 'label', kind: 'text', label: 'Beschriftung', def: '' }, ...EMPTY, AGE(24)] },
  widget_custom: { name: 'Wert aus dem Internet', icon: 'download', group: 'Technik', about: 'Eine Zahl oder ein Text von einer Adresse', size: [280, 70], font: 24, start: { url: '', jsonPath: '', prefix: '', suffix: '', fontSize: 28, fit: 'shrink' },
    fields: [{ key: 'url', kind: 'url', label: 'Adresse', def: '' }, { key: 'jsonPath', kind: 'text', label: 'Pfad im JSON', def: '', hint: 'Zum Beispiel daten.0.wert. Leer zeigt den ganzen Text.' }, CHECK('Wert prüfen'), { key: 'prefix', kind: 'text', label: 'Text davor', def: '' }, { key: 'suffix', kind: 'text', label: 'Text dahinter', def: '' }, ...EMPTY, AGE(24)] },
  widget_system: { name: 'Zustand des Rahmens', icon: 'monitor', group: 'Technik', about: 'Auslastung, Speicher und Temperatur', size: [300, 110], font: 12, start: { layout: 'vertical', showLabels: true, fontSize: 18, fit: 'shrink' }, fields: [LAYOUT('vertical'), CUSTOM, { key: 'showLabels', kind: 'switch', label: 'Beschriftungen anzeigen', def: true }] },
};
/** Einträge unter "Hinzufügen", die eine vorhandene Art mit anderem Anfang anlegen. */
export const VARIANTS = { zaehler: { type: 'widget_timer', name: 'Zähler seit …', icon: 'timer', group: 'Zeit', about: 'So viele Tage, Monate oder Jahre seit …' }, gruss: { type: 'text', name: 'Gruß zur Tageszeit', icon: 'sun', group: 'Eigenes', about: 'Guten Morgen, gute Nacht und mehr, von selbst' }, diashow: { type: 'image', name: 'Diashow', icon: 'images', group: 'Eigenes', about: 'Fotos, die von selbst wechseln' } };
export const hasText = (type) => !['image', 'shape'].includes(type);
export const defaultFont = (type) => ELEMENTS[type]?.font ?? 24;
export const DATA_TYPES = ['widget_calendar', 'widget_weather', 'widget_forecast', 'widget_umbrella', 'widget_news', 'widget_hass', 'widget_custom'];

/** Farben beider Displayarten. Auf Schwarz-Weiß werden die bunten zu Grau oder Schwarz. */
export const COLORS = [
  { value: '#000000', label: 'Schwarz' }, { value: '#555555', label: 'Dunkelgrau' }, { value: '#AAAAAA', label: 'Hellgrau' }, { value: '#FFFFFF', label: 'Weiß' },
  { value: '#FF0000', label: 'Rot', bright: true }, { value: '#FFFF00', label: 'Gelb', bright: true }, { value: '#00AA00', label: 'Grün', bright: true }, { value: '#0000FF', label: 'Blau', bright: true },
];
export const FONTS = [{ value: '', label: 'Standard' }, { value: 'Arial', label: 'Ohne Serifen (Arial)' }, { value: 'Times New Roman', label: 'Mit Serifen (Times)' }, { value: 'Courier New', label: 'Schreibmaschine (Courier)' }];
export const FONT_ALIASES = { Verdana: 'Arial', Georgia: 'Times New Roman', monospace: 'Courier New' };
export const EVERY = [{ value: '15', label: 'alle 15 Minuten' }, { value: '30', label: 'alle 30 Minuten' }, { value: '60', label: 'jede Stunde' }, { value: '180', label: 'alle 3 Stunden' }, { value: '360', label: 'alle 6 Stunden' }, { value: '720', label: 'zweimal am Tag' }, { value: '1440', label: 'jeden Tag' }, { value: '10080', label: 'jede Woche' }];

/** Namen der Anordnungen (properties.arrange), dahinter die Skizze aus look.js, falls sie anders heißt. */
const LISTED = { one: ['Eine Spalte'], two: ['Zwei Spalten'], three: ['Drei Spalten'], dense: ['Eng'], two_dense: ['Zwei Spalten, eng'] };
const ABOVE = { line: ['In einer Zeile'], stacked: ['Untereinander', 'above'] };
export const ARRANGE = {
  widget_clock: { stacked: ['Untereinander'], row: ['Nebeneinander'], beside: ['Datum zweizeilig daneben'], narrow: ['Schmal, Datum zweizeilig'], line: ['Fortlaufend'], two_lines: ['Zwei Zeilen'] },
  widget_weather: { line: ['In einer Zeile', 'weather_line'], beside: ['Symbol links', 'weather_beside'], stacked: ['Symbol oben', 'weather_stacked'], icon_only: ['Ohne Text', 'weather_bare'], wide: ['Breit', 'weather_wide'] },
  widget_forecast: { ...LISTED, one: ['Zeilen'], cards: ['Tage nebeneinander'], cards_text: ['Nebeneinander, mit Text'], short: ['Zeilen ohne Text'] },
  widget_umbrella: { line: ['In einer Zeile', 'weather_line'], beside: ['Symbol links', 'weather_beside'], stacked: ['Symbol oben', 'weather_stacked'], icon_only: ['Kurz', 'weather_bare'] },
  widget_timer: ABOVE,
  widget_hass: { ...LISTED, ...ABOVE },
  widget_holidays: { ...LISTED, stacked: ['Untereinander'], row: ['Nebeneinander'], narrow: ['Schmal'] },
  widget_birthdays: { ...LISTED, stacked: ['Untereinander'], row: ['Nebeneinander'] },
  widget_pickups: { ...LISTED, line: ['Fortlaufend'], stacked: ['Untereinander'] },
  widget_progress: { line: ['Balken mit Zahl', 'bar'], stacked: ['Zahl über dem Balken', 'bar_above'] },
  widget_calendar: LISTED, widget_news: LISTED, widget_system: LISTED,
};
/** Klartext zu den Zuständen, die der Rahmen je Element meldet. level: 'warning' erscheint auch unter dem Bild. */
export const STATE_TEXT = {
  shrunk: { level: 'info', text: (b, el) => (el?.properties?.fontSize > b.font_size ? `Damit alles passt, ist die Schrift ${b.font_size} statt ${el.properties.fontSize} Punkte groß.` : `Die Schrift ist auf ${b.font_size} Punkte verkleinert, damit alles passt.`) },
  grown: { level: 'info', text: () => 'Das Feld ist nach unten gewachsen, damit alles passt.' },
  truncated: { level: 'warning', text: () => 'Nicht alles passt hinein. Mach das Feld größer oder die Schrift kleiner.' },
  hidden: { level: 'info', text: (b, el) => (el?.type === 'widget_pickups' ? quietText(el.properties, b, todayHere()) : el?.type === 'widget_birthdays' ? 'Deine Liste ist leer, oder in den nächsten Tagen ist niemand dran. Deshalb ist das Element unsichtbar.' : el?.type === 'widget_umbrella' ? (el.properties?.latitude === undefined ? 'Es fehlt noch ein Ort. Bis dahin ist das Element unsichtbar.' : 'Heute wird in deinem Zeitfenster kein Regen mehr erwartet. Deshalb ist das Element unsichtbar.') : 'Gerade gibt es nichts zu zeigen, deshalb ist das Element unsichtbar.') },
  stale: { level: 'warning', text: (b) => (b.font_size ? 'Neue Daten kommen gerade nicht an. Du siehst den letzten Stand.' : 'Die Daten sind zu alt. Deshalb ist das Element unsichtbar.') },
  failed: { level: 'warning', text: (b, el) => (b.font_size && el?.type === 'widget_calendar' ? 'Ein Kalender lässt sich gerade nicht laden. Die Termine der anderen siehst du.' : 'Die Daten lassen sich nicht laden. Prüfe die Angaben unter „Inhalt“.') },
  loading: { level: 'info', text: () => 'Die Daten werden gerade geladen.' },
  missing_image: { level: 'warning', text: () => 'Hier fehlt noch ein Foto.' },
};
