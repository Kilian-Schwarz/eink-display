// Was es an Elementen gibt und was man daran einstellen kann. Reine Daten.
// def ist der Wert, den der Rahmen ohne Angabe nimmt. Er wird angezeigt, aber nie ungefragt gespeichert.
import { todayHere } from '../core/format.js';
import { quietText } from '../core/pickups.js';
import { t } from '../core/sprache.js';

const ALIASES = { 'i-text': 'text', textbox: 'text' };
export const kindOf = (el) => ALIASES[el.type] || el.type;

const LAYOUT = (def) => ({ key: 'layout', kind: 'layout', label: t('Display'), def });
const CUSTOM = { key: 'customTemplate', kind: 'template', label: t('Custom format'), def: '', when: (p) => p.layout === 'custom' };
/** Zählt das Element ab einem Tag aufwärts? */
export const countsUp = (p) => p?.target?.kind === 'since';
export const UNITS = [{ value: 'days', label: t('Days') }, { value: 'weeks', label: t('Weeks') }, { value: 'months', label: t('Months') }, { value: 'years', label: t('Years') }, { value: 'years_months', label: t('Years and months') }, { value: 'full', label: t('Years, months and days') }];
export const ROUND = { label: t('Celebrate round numbers'), hint: t('On such a day it says “1000 days!” – at 100, every 500 days and on each anniversary.'), text: t('Line for that day'), example: t('For example “Today there’s cake”') };
const COUNT = (key, label, def, max, unit) => ({ key, kind: 'number', label, def, min: 1, max, unit });
const PLACE = { kind: 'place' };
const HOUR = (key, label, def, from, to, hint) => ({ key, kind: 'select', number: true, label, def, hint, options: Array.from({ length: to - from + 1 }, (_, i) => ({ value: String(from + i), label: t('{hour}:00', { hour: from + i }) })) });
const CHECK = (label) => ({ kind: 'check', label });
const ZONE = { key: 'timezone', kind: 'zone', label: t('Time zone'), def: '', more: true };

/** Für alles mit Text. */
const filled = (p) => p.fontFill === true || p.fontFill === 'true';
const DATED = (p, type) => type === 'widget_clock' && ['digital_with_date', 'full', 'date_only'].includes(p.layout);
export const TEXT_LOOK = [
  { kind: 'arrange' },
  { key: 'fontFill', kind: 'switch', label: t('Text fills the box'), def: false, redraw: true, hint: t('As big as the box allows.') },
  { key: 'fontSize', kind: 'number', label: t('Font size'), min: 8, max: 200, unit: t('points'), when: (p) => !filled(p) },
  { key: 'dateFormat', kind: 'select', label: t('Write date as'), def: 'auto', options: [{ value: 'auto', label: t('Automatic') }, { value: 'long', label: t('Friday, 25 December') }, { value: 'long_year', label: t('Friday, 25 December 2026') }, { value: 'short', label: t('Fri, 25 Dec') }, { value: 'numeric', label: '25.12.2026' }, { value: 'day', label: '25.12.' }], when: DATED },
  { key: 'dateScale', kind: 'select', label: t('Date size'), def: 'auto', options: [{ value: 'auto', label: t('Automatic') }, { value: '30', label: t('Small (30% of the time)') }, { value: '45', label: t('Medium (45%)') }, { value: '70', label: t('Large (70%)') }, { value: '100', label: t('As big as the time') }], when: (p, type) => DATED(p, type) && p.layout !== 'date_only' },
  { key: 'fontFamily', kind: 'font', label: t('Font'), def: '' },
  { key: 'fontWeight', kind: 'flag', label: t('Bold'), on: 'bold', off: 'normal' },
  { key: 'fontStyle', kind: 'flag', label: t('Italic'), on: 'italic', off: 'normal' },
  { key: 'textAlign', kind: 'choice', label: t('Alignment'), def: 'left', options: [{ value: 'left', label: t('Left|align') }, { value: 'center', label: t('Center') }, { value: 'right', label: t('Right') }] },
  { key: 'verticalAlign', kind: 'choice', label: t('Position in the box'), def: 'top', options: [{ value: 'top', label: t('Top') }, { value: 'middle', label: t('Center') }, { value: 'bottom', label: t('Bottom') }] },
  { key: 'color', kind: 'color', label: t('Text color'), def: '#000000' },
  { key: 'fit', kind: 'select', label: t('If the text doesn’t fit'), def: 'shrink', options: [{ value: 'shrink', label: t('Shrink the text') }, { value: 'grow', label: t('Make the box taller') }, { value: 'ellipsis', label: t('Cut off with …') }], when: (p) => !filled(p) },
  { key: 'minFontSize', kind: 'number', label: t('Smallest font size'), def: 10, min: 6, max: 60, when: (p) => (p.fit || 'shrink') === 'shrink' },
];
const EMPTY = [
  { key: 'whenEmpty', kind: 'choice', label: t('If there is nothing to show'), def: 'hide', options: [{ value: 'hide', label: t('Hide|element') }, { value: 'text', label: t('Show text') }], more: true },
  { key: 'emptyText', kind: 'text', label: t('Text when there is nothing'), def: '', when: (p) => p.whenEmpty === 'text', more: true },
];
const AGE = (def) => ({ key: 'maxAgeHours', kind: 'number', label: t('Show old data for at most'), def, min: 1, max: 336, unit: t('hours'), more: true });

const TICK = [
  { key: 'tickMinutes', kind: 'tick', number: true, label: t('The clock keeps going'), def: 5, options: [{ value: '1', label: t('every minute') }, { value: '5', label: t('every 5 minutes') }, { value: '10', label: t('every 10 minutes') }, { value: '0', label: t('only when the picture changes anyway') }], when: (p, type) => showsTime(type, p) },
  { key: 'colorTickMinutes', kind: 'select', number: true, label: t('On a color display'), def: 0, options: [{ value: '0', label: t('Date instead of time') }, { value: '60', label: t('Time, new every hour') }, { value: '30', label: t('Time, new every 30 minutes') }, { value: '15', label: t('Time, new every 15 minutes') }], hint: t('A color display flickers for a good 20 seconds with every change and wears out a bit each time. Black and white displays don’t.'), when: (p, type) => showsTime(type, p), more: true },
  { key: 'whenQuiet', kind: 'choice', label: t('During quiet hours'), def: (type) => (type === 'widget_clock' ? 'date' : 'hide'), options: [{ value: 'date', label: t('Show date') }, { value: 'hide', label: t('Hide|element') }], when: (p, type) => showsTime(type, p), more: true },
];
/** Zeigt dieses Element eine laufende Uhrzeit? */
export function showsTime(type, p = {}) {
  if (type === 'widget_clock') return p.layout === 'custom' ? /%(HH|hh|MM|SS)%/.test(p.customTemplate || '%HH%:%MM%') : p.layout !== 'date_only';
  if (type === 'widget_timer') return countsUp(p) ? false : p.layout === 'custom' ? /%(hours|minutes|seconds|total_hours)%/.test(p.customTemplate || '') : p.layout !== 'days_only';
  return false;
}

export const STATES = { DE: t('All of Germany'), BW: 'Baden-Württemberg', BY: 'Bayern', BE: 'Berlin', BB: 'Brandenburg', HB: 'Bremen', HH: 'Hamburg', HE: 'Hessen', MV: 'Mecklenburg-Vorpommern', NI: 'Niedersachsen', NW: 'Nordrhein-Westfalen', RP: 'Rheinland-Pfalz', SL: 'Saarland', SN: 'Sachsen', ST: 'Sachsen-Anhalt', SH: 'Schleswig-Holstein', TH: 'Thüringen' };

/** group ordnet das Fenster "Hinzufügen", size ist die Startgröße, start sind die Einstellungen beim Anlegen. */
export const ELEMENTS = {
  text: { name: t('Text'), icon: 'type', group: t('Your own'), about: t('Heading, note or greeting'), size: [300, 60], font: 24, start: { text: t('Your text'), fontSize: 32, fontFamily: 'Arial', color: '#000000', textAlign: 'left', fit: 'shrink' }, fields: [{ kind: 'greeting', label: t('Text') }] },
  image: { name: t('Photo'), icon: 'image', group: t('Your own'), about: t('A picture that stays put'), size: [320, 240], start: { image: '', resizeMode: 'cover' }, look: 'image',
    fields: [{ kind: 'photo' }, { key: 'everyMinutes', kind: 'every', label: t('When does a new photo come?'), when: (p) => p.source?.kind === 'album' }, { key: 'order', kind: 'order', label: t('Order'), when: (p) => p.source?.kind === 'album' }] },
  shape: { name: t('Shape'), icon: 'square', group: t('Your own'), about: t('Box, bar or line'), size: [240, 120], start: { fill: 'transparent', stroke: '#000000', strokeWidth: 3, rx: 0, ry: 0 }, look: 'shape', fields: [] },
  widget_clock: { name: t('Clock and date'), icon: 'clock', group: t('Time|group'), about: t('Time, date or both'), size: [360, 120], font: 48, start: { layout: 'full', fontSize: 40, fit: 'shrink' }, fields: [LAYOUT('digital_large'), CUSTOM, ...TICK, ZONE] },
  widget_calendar: { name: t('Calendar'), icon: 'calendar-days', group: t('Time|group'), about: t('Events from Google, Apple or Outlook'), size: [380, 280], font: 13, start: { layout: 'agenda', icalUrl: '', maxEvents: 6, daysAhead: 14, showTime: true, title: t('Events'), fontSize: 20, fit: 'shrink', minFontSize: 14 },
    fields: [{ key: 'icalUrl', kind: 'calendar', label: t('Calendar') }, CHECK(t('Check events')), { key: 'title', kind: 'text', label: t('Heading'), def: '' }, LAYOUT('list'), CUSTOM, COUNT('maxEvents', t('Show at most this many events'), 5, 20), COUNT('daysAhead', t('How far ahead'), 7, 365, t('Days')), { key: 'showTime', kind: 'switch', label: t('Show time'), def: true }, ...EMPTY, AGE(72)] },
  widget_timer: { name: t('Countdown'), icon: 'timer', group: t('Time|group'), about: t('So many days until …'), size: [320, 140], font: 24, start: { layout: 'days_only', label: t('Christmas'), target: { kind: 'yearly', date: '12-24' }, fontSize: 40, textAlign: 'center', fit: 'shrink' },
    fields: [{ kind: 'target' }, { ...LAYOUT('countdown_large'), when: (p) => !countsUp(p) },
      { key: 'layout', kind: 'select', label: t('Display'), def: 'days_only', when: countsUp, options: [{ value: 'days_only', label: t('1204 days together') }, { value: 'since_line', label: t('Together for 1204 days') }, { value: 'label_above', label: t('Text on top, number below') }, { value: 'tally', label: t('Tally marks') }, { value: 'custom', label: t('Custom format') }] },
      { ...CUSTOM, placeholders: (p) => (countsUp(p) ? ['%since%', '%value%', '%days%', '%weeks%', '%months%', '%years%', '%months_left%', '%days_left%', '%start%', '%label%'] : null) },
      { key: 'milestones', kind: 'switch', label: ROUND.label, hint: ROUND.hint, def: false, redraw: true, when: countsUp }, { key: 'milestoneText', kind: 'text', label: ROUND.text, hint: ROUND.example, def: '', when: (p) => countsUp(p) && !!p.milestones },
      ...TICK, { key: 'afterEnd', kind: 'choice', label: t('After the event'), def: 'hide', options: [{ value: 'hide', label: t('Hide|element') }, { value: 'text', label: t('Show text') }], when: (p) => !['yearly', 'since'].includes(p.target?.kind), more: true }, { key: 'finishedText', kind: 'text', label: t('Text after the event'), def: '', when: (p) => p.afterEnd === 'text' && !['yearly', 'since'].includes(p.target?.kind), more: true }] },
  widget_holidays: { name: t('Holidays'), icon: 'star', group: t('Time|group'), about: t('The next public holiday in your state'), size: [380, 110], font: 13, start: { layout: 'next_countdown', state: 'DE', fontSize: 22, fit: 'shrink' }, fields: [{ key: 'state', kind: 'select', label: t('State'), def: 'DE', options: Object.entries(STATES).map(([value, label]) => ({ value, label })) }, LAYOUT('next_countdown'), CUSTOM, { ...COUNT('count', t('Number'), 3, 10), when: (p) => p.layout === 'list' }, ZONE] },
  widget_birthdays: { name: t('Birthdays'), icon: 'gift', group: t('Time|group'), about: t('Who has a birthday or anniversary next'), size: [380, 130], font: 13, start: { fontSize: 24, fit: 'shrink' },
    fields: [{ kind: 'people' }, COUNT('count', t('Show at most this many entries'), 3, 10), { key: 'daysAhead', kind: 'number', label: t('How far ahead'), def: 14, min: 0, max: 366, unit: t('Days'), hint: t('0 shows only who’s up today.') }, { key: 'showAge', kind: 'switch', label: t('Show age and years'), def: true, hint: t('Only for entries with a year.') }, ...EMPTY, ZONE] },
  widget_pickups: { name: t('Trash collection'), icon: 'trash-2', group: t('Time|group'), about: t('Which bin goes out tomorrow'), size: [460, 110], font: 24, start: { layout: 'notice', icalUrl: '', fontSize: 32, fit: 'shrink', verticalAlign: 'middle' },
    fields: [{ kind: 'pickups' }, { key: 'layout', kind: 'choice', label: t('What should it show?'), def: 'notice', options: [{ value: 'notice', label: t('Only when it’s time') }, { value: 'list', label: t('Next events') }] }, { ...COUNT('count', t('At most this many days'), 4, 10), when: (p) => p.layout === 'list' },
      { ...HOUR('fromHour', t('Day before, from'), 12, 0, 23, t('Then it says, for example, “Tomorrow: put out the trash”.')), when: (p) => p.layout !== 'list' }, HOUR('untilHour', t('On the day, until'), 12, 1, 24, t('After that the bin has been emptied and the event disappears.')), ...EMPTY, ZONE] },
  widget_progress: { name: t('Progress'), icon: 'battery', group: t('Time|group'), about: t('How much of the year has passed'), size: [360, 70], font: 18, start: { period: 'year', layout: 'bar_percent', fontSize: 24, fit: 'shrink' }, fields: [{ key: 'period', kind: 'choice', label: t('Period'), def: 'year', options: [{ value: 'year', label: t('Year') }, { value: 'month', label: t('Month') }, { value: 'week', label: t('Week') }, { value: 'day', label: t('Day') }] }, LAYOUT('bar_percent'), CUSTOM, { key: 'barWidth', kind: 'number', label: t('Length of the bar'), def: 20, min: 5, max: 60, more: true }, ZONE] },
  widget_weather: { name: t('Weather'), icon: 'cloud-sun', group: t('Outdoors'), about: t('Current temperature and weather'), size: [240, 90], font: 18, start: { layout: 'compact', fontSize: 32, fit: 'shrink' }, fields: [PLACE, CHECK(t('Check weather')), LAYOUT('compact'), CUSTOM, ...EMPTY, AGE(6)] },
  widget_forecast: { name: t('Weather forecast'), icon: 'sun', group: t('Outdoors'), about: t('The coming days'), size: [360, 160], font: 13, start: { layout: 'vertical', days: 4, fontSize: 20, fit: 'shrink' }, fields: [PLACE, CHECK(t('Check forecast')), COUNT('days', t('Days'), 3, 7), LAYOUT('vertical'), CUSTOM, ...EMPTY, AGE(6)] },
  widget_umbrella: { name: t('Umbrella note'), icon: 'umbrella', group: t('Outdoors'), about: t('Only appears when rain is expected today'), size: [460, 56], font: 18, start: { fromHour: 7, toHour: 20, fontSize: 24, fit: 'shrink', verticalAlign: 'middle' },
    fields: [PLACE, HOUR('fromHour', t('Watch for rain from'), 7, 0, 12), HOUR('toHour', t('Watch for rain until'), 20, 13, 24, t('The note only appears if rain is expected today during this time. Otherwise the box stays empty.'))] },
  widget_news: { name: t('News'), icon: 'newspaper', group: t('Outdoors'), about: t('Headlines from a news site'), size: [380, 220], font: 13, start: { layout: 'headlines', feedUrl: '', maxItems: 4, title: t('News'), fontSize: 18, fit: 'shrink', minFontSize: 14 },
    fields: [{ key: 'feedUrl', kind: 'url', label: t('Feed address'), def: '', hint: t('Many news sites offer one under “RSS”.') }, CHECK(t('Check news')), { key: 'title', kind: 'text', label: t('Heading'), def: '' }, LAYOUT('headlines'), CUSTOM, COUNT('maxItems', t('Show at most this many stories'), 3, 10), { key: 'showDescription', kind: 'switch', label: t('With short text'), def: false, when: (p) => (p.layout || 'headlines') === 'headlines' }, ...EMPTY, AGE(24)] },
  widget_hass: { name: t('Home Assistant'), icon: 'house', group: t('Tech'), about: t('Temperature, alarm or who’s home'), size: [280, 90], font: 18, start: { hassMode: 'temperature', entityId: '', label: '', fontSize: 24, fit: 'shrink' },
    fields: [{ key: 'hassMode', kind: 'choice', label: t('What should it show?'), def: 'temperature', options: [{ value: 'temperature', label: t('Reading') }, { value: 'alarm', label: t('Alarm') }, { value: 'presence', label: t('Presence') }] }, { key: 'entityId', kind: 'entity', label: t('Devices'), def: '' }, CHECK(t('Check values')), { key: 'label', kind: 'text', label: t('Label'), def: '' }, ...EMPTY, AGE(24)] },
  widget_custom: { name: t('Value from the internet'), icon: 'download', group: t('Tech'), about: t('A number or text from a web address'), size: [280, 70], font: 24, start: { url: '', jsonPath: '', prefix: '', suffix: '', fontSize: 28, fit: 'shrink' },
    fields: [{ key: 'url', kind: 'url', label: t('Address'), def: '' }, { key: 'jsonPath', kind: 'text', label: t('Path in the JSON'), def: '', hint: t('For example data.0.value. Leave empty to show the whole text.') }, CHECK(t('Check value')), { key: 'prefix', kind: 'text', label: t('Text before'), def: '' }, { key: 'suffix', kind: 'text', label: t('Text after'), def: '' }, ...EMPTY, AGE(24)] },
  widget_system: { name: t('Frame status'), icon: 'monitor', group: t('Tech'), about: t('Load, memory and temperature'), size: [300, 110], font: 12, start: { layout: 'vertical', showLabels: true, fontSize: 18, fit: 'shrink' }, fields: [LAYOUT('vertical'), CUSTOM, { key: 'showLabels', kind: 'switch', label: t('Show labels'), def: true }] },
};
/** Einträge unter "Hinzufügen", die eine vorhandene Art mit anderem Anfang anlegen. */
export const VARIANTS = { zaehler: { type: 'widget_timer', name: t('Counter since …'), icon: 'timer', group: t('Time|group'), about: t('So many days, months or years since …') }, gruss: { type: 'text', name: t('Greeting for the time of day'), icon: 'sun', group: t('Your own'), about: t('Good morning, good night and more, all by itself') }, diashow: { type: 'image', name: t('Slideshow'), icon: 'images', group: t('Your own'), about: t('Photos that change by themselves') } };
export const hasText = (type) => !['image', 'shape'].includes(type);
export const defaultFont = (type) => ELEMENTS[type]?.font ?? 24;
export const DATA_TYPES = ['widget_calendar', 'widget_weather', 'widget_forecast', 'widget_umbrella', 'widget_news', 'widget_hass', 'widget_custom'];

/** Farben beider Displayarten. Auf Schwarz-Weiß werden die bunten zu Grau oder Schwarz. */
export const COLORS = [
  { value: '#000000', label: t('Black') }, { value: '#555555', label: t('Dark gray') }, { value: '#AAAAAA', label: t('Light gray') }, { value: '#FFFFFF', label: t('White') },
  { value: '#FF0000', label: t('Red'), bright: true }, { value: '#FFFF00', label: t('Yellow'), bright: true }, { value: '#00AA00', label: t('Green'), bright: true }, { value: '#0000FF', label: t('Blue'), bright: true },
];
export const FONTS = [{ value: '', label: t('Default') }, { value: 'Arial', label: t('Sans serif (Arial)') }, { value: 'Times New Roman', label: t('Serif (Times)') }, { value: 'Courier New', label: t('Typewriter (Courier)') }];
export const FONT_ALIASES = { Verdana: 'Arial', Georgia: 'Times New Roman', monospace: 'Courier New' };
export const EVERY = [{ value: '15', label: t('every 15 minutes') }, { value: '30', label: t('every 30 minutes') }, { value: '60', label: t('every hour') }, { value: '180', label: t('every 3 hours') }, { value: '360', label: t('every 6 hours') }, { value: '720', label: t('twice a day') }, { value: '1440', label: t('every day') }, { value: '10080', label: t('every week') }];

/** Namen der Anordnungen (properties.arrange), dahinter die Skizze aus look.js, falls sie anders heißt. */
const LISTED = { one: [t('One column')], two: [t('Two columns')], three: [t('Three columns')], dense: [t('Compact')], two_dense: [t('Two columns, compact')] };
const ABOVE = { line: [t('In one line')], stacked: [t('Stacked'), 'above'] };
export const ARRANGE = {
  widget_clock: { stacked: [t('Stacked')], row: [t('Side by side')], beside: [t('Date on two lines beside it')], narrow: [t('Narrow, date on two lines')], line: [t('Running on')], two_lines: [t('Two lines')] },
  widget_weather: { line: [t('In one line'), 'weather_line'], beside: [t('Icon on the left'), 'weather_beside'], stacked: [t('Icon on top'), 'weather_stacked'], icon_only: [t('No text'), 'weather_bare'], wide: [t('Wide'), 'weather_wide'] },
  widget_forecast: { ...LISTED, one: [t('Rows')], cards: [t('Days side by side')], cards_text: [t('Side by side, with text')], short: [t('Rows without text')] },
  widget_umbrella: { line: [t('In one line'), 'weather_line'], beside: [t('Icon on the left'), 'weather_beside'], stacked: [t('Icon on top'), 'weather_stacked'], icon_only: [t('Short'), 'weather_bare'] },
  widget_timer: ABOVE,
  widget_hass: { ...LISTED, ...ABOVE },
  widget_holidays: { ...LISTED, stacked: [t('Stacked')], row: [t('Side by side')], narrow: [t('Narrow')] },
  widget_birthdays: { ...LISTED, stacked: [t('Stacked')], row: [t('Side by side')] },
  widget_pickups: { ...LISTED, line: [t('Running on')], stacked: [t('Stacked')] },
  widget_progress: { line: [t('Bar with number'), 'bar'], stacked: [t('Number above the bar'), 'bar_above'] },
  widget_calendar: LISTED, widget_news: LISTED, widget_system: LISTED,
};
/** Klartext zu den Zuständen, die der Rahmen je Element meldet. level: 'warning' erscheint auch unter dem Bild. */
export const STATE_TEXT = {
  shrunk: { level: 'info', text: (b, el) => (el?.properties?.fontSize > b.font_size ? t('To make everything fit, the text is {font_size} instead of {fontSize} points.', { font_size: b.font_size, fontSize: el.properties.fontSize }) : t('The text was shrunk to {font_size} points so that everything fits.', { font_size: b.font_size })) },
  grown: { level: 'info', text: () => t('The box grew downward so that everything fits.') },
  truncated: { level: 'warning', text: () => t('Not everything fits. Make the box bigger or the text smaller.') },
  hidden: { level: 'info', text: (b, el) => (el?.type === 'widget_pickups' ? quietText(el.properties, b, todayHere()) : el?.type === 'widget_birthdays' ? t('Your list is empty, or no one is coming up in the next few days. So the element is invisible.') : el?.type === 'widget_umbrella' ? (el.properties?.latitude === undefined ? t('There’s no place yet. Until then the element is invisible.') : t('No more rain is expected today in your time window. So the element is invisible.')) : t('There’s nothing to show right now, so the element is invisible.')) },
  stale: { level: 'warning', text: (b) => (b.font_size ? t('New data isn’t arriving right now. You’re seeing the latest we have.') : t('The data is too old. So the element is invisible.')) },
  failed: { level: 'warning', text: (b, el) => (b.font_size && el?.type === 'widget_calendar' ? t('One calendar can’t be loaded right now. You see the events from the others.') : t('The data can’t be loaded. Check the details under “Content”.')) },
  loading: { level: 'info', text: () => t('Loading the data.') },
  missing_image: { level: 'warning', text: () => t('A photo is still missing here.') },
};
