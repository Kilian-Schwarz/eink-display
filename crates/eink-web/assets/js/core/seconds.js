// Uhr jede Minute oder mit Sekunden: Rückfrage mit Zahlen für dieses Display, und der Hinweis, solange sie läuft.
// Sekunden sind ein Zustand des Rahmens (POST /api/clock/seconds), "jede Minute" gehört zur Uhr auf der Seite.
import { api, url } from './api.js';
import { remote } from './basis.js';
import { announce, fill, h } from './dom.js';
import { choiceField, selectField } from './fields.js';
import { clock as clockText, dayOffset, dayTime, number } from './format.js';
import { t } from './sprache.js';
import { frame, refreshStatus, setStatus } from './status.js';
import { button, confirmDialog, disclosure, notice, openDialog } from './ui.js';

const STEPS = { 1: t('Every second'), 5: t('Every 5 seconds'), 10: t('Every 10 seconds'), 30: t('Every 30 seconds') };
/** 1, 5, 60 … als „jede Sekunde“, „alle 5 Sekunden“, „jede Minute“. */
const every = (s) => (s === 1 ? t('every second') : s === 60 ? t('every minute') : s < 60 ? t('every {n} seconds', { n: s }) : t('every {n} minutes', { n: number(s / 60) }));
const about = (n) => number(n < 100 ? n : n < 10000 ? Math.round(n / 10) * 10 : Math.round(n / 1000) * 1000);
/** Grobe Dauer: Der Nennwert gibt keine genaue Zahl her. */
export function span(days) {
  if (days < 2) return t('about one day');
  if (days < 60) return t('about {n} days', { n: number(days) });
  if (days < 730) return t('about {n} months', { n: number(Math.round(days / 30.4)) });
  return t('about {n} years', { n: number(Math.round(days / 365)) });
}
const option = (clock, step) => clock.options?.find((o) => o.step === step);
const until = (value) => (dayOffset(value) === 0 ? clockText(value) : dayTime(value));

/** Nennwert des Herstellers, Rest dieses Displays und was das heißt. */
function wearLines(clock) {
  if (!clock.rated) return [t('The manufacturer does not say how many refreshes this display can take.')];
  const rest = clock.left === 0 ? t('It has already passed that.') : clock.left / clock.rated > 0.99 ? t('Hardly any of that has been used so far.') : t('About {left} of them are left.', { left: about(clock.left) });
  return [t('The manufacturer rates this display for {rated} refreshes. {rest} It usually keeps working after that, but may get paler.', { rated: number(clock.rated), rest })];
}
const power = (o) => (o.extra_wh_day < 0.1 ? t('The extra power hardly matters.') : t('It also uses more power, an estimated {extra_wh_day} watt-hours a day if it always runs.', { extra_wh_day: number(o.extra_wh_day, 1) }));

/** Rückfrage vor "jede Minute". Liefert true oder false. */
export async function askMinute() {
  const clock = await latest();
  const o = clock && option(clock, 60);
  const lines = o ? [
    t('That is about {per_day} refreshes a day. Every 15 minutes the picture flickers briefly.', { per_day: about(o.per_day) }),
    o.days_left !== null && clock.left > 0 && t('If the clock always ran like this, it would reach the manufacturer’s rating in {days_left}.', { days_left: span(o.days_left) }),
    ...wearLines(clock), power(o)].filter(Boolean)
    : [];
  return (await openDialog({
    title: t('Update the clock every minute?'),
    body: h('div', { class: 'stapel' }, h('p', null, t('Your display wears out faster this way.')), lines.length > 0 && disclosure({ title: t('Details'), children: lines.map((line) => h('p', null, line)) })),
    actions: (d) => [button({ label: t('Cancel'), onClick: () => d.close() }), button({ label: t('Use every minute'), kind: 'main', onClick: () => d.close(true) })],
  }).result) === true;
}

async function latest() {
  try { return (await refreshStatus()).clock; } catch { return frame.status?.clock; }
}

const LENGTHS = { '10m': t('For 10 minutes'), '1h': t('For one hour|clock'), evening: t('Until this evening'), forever: t('Permanently') };
/** Von unterwegs höchstens eine Stunde, länger nimmt der Rahmen es nicht an. */
export const lengths = (away = remote) => Object.entries(LENGTHS).filter(([value]) => !away || SECONDS[value]);
const SECONDS = { '10m': 600, '1h': 3600 };
const TURN_ON = { '10m': t('Turn on for 10 minutes'), '1h': t('Turn on for one hour'), evening: t('Turn on until this evening'), forever: t('Turn on permanently…') };
const REFRESHES = { '10m': (n) => t('In 10 minutes, that is about {n} refreshes.', { n }), '1h': (n) => t('In one hour, that is about {n} refreshes.', { n }) };

const ELSEWHERE = t('Show this page on the frame first. Then you can turn on seconds here.');

/** Sekunden einschalten, mit Warnung. design: Seite, an der gerade gearbeitet wird. Liefert den neuen Stand oder undefined. */
export async function secondsDialog({ design, dirty = false } = {}) {
  const clock = await latest();
  let why = null;
  if (!clock) why = t('The frame is not answering right now. Try again in a minute.');
  else if (dirty) why = t('Save your changes first so that the frame knows this clock.');
  else if (clock.options.length && design && clock.design !== design) why = ELSEWHERE;
  else if (!clock.possible) why = clock.why;
  if (why) {
    await openDialog({ title: t('Seconds are not available right now'), text: why, actions: (d) => [button({ label: t('Got it'), kind: 'main', onClick: () => d.close() })] }).result;
    return undefined;
  }
  let step = 1;
  let length = '10m';
  const facts = h('div', { class: 'stapel' });
  const more = h('div', { class: 'stapel' });
  const draw = () => {
    const o = option(clock, step);
    const real = step === 1 ? clock.fastest_s : step;
    const n = about(Math.round((SECONDS[length] || 3600) / real));
    fill(facts, notice({ kind: 'warning', title: t('Seconds put heavy wear on your display'), text: `${REFRESHES[length]?.(n) || t('That is about {n} refreshes every hour.', { n })} ${power(o)}` }));
    fill(more, [
      clock.plain && t('While it runs, the picture is pure black and white.'),
      t('Every 10 minutes the picture flickers briefly. Seconds stop during quiet hours and after a restart.'),
      o.days_left !== null && clock.left > 0 && t('If the clock always ran like this, it would reach the manufacturer’s rating in {days_left}.', { days_left: span(o.days_left) }),
      ...wearLines(clock)].filter(Boolean).map((line) => h('p', null, line)));
    go?.setLabel(TURN_ON[length]);
  };
  let go;
  const dialog = openDialog({
    title: t('Clock with seconds'),
    body: h('div', { class: 'felder' },
      facts,
      selectField({ label: t('How often does the clock move?'), value: String(step), options: Object.entries(STEPS).map(([value, label]) => ({ value, label: value === '1' && clock.fastest_s > 1 ? t('As often as possible, {fastest_s}', { fastest_s: every(clock.fastest_s) }) : label })), onChange: (v) => { step = Number(v); draw(); } }),
      choiceField({ label: t('For how long?'), layout: 'liste', value: length, hint: remote ? t('Longer is only possible at home.') : undefined, options: lengths().map(([value, label]) => ({ value, label, text: value === 'evening' ? t('Until quiet hours, otherwise until 22:00') : undefined })), onChange: (v) => { length = v; draw(); } }),
      disclosure({ title: t('Details'), children: more })),
    actions: (d) => [button({ label: t('Cancel'), onClick: () => d.close() }), go = button({ label: t('Turn on'), kind: 'main', busy: t('One moment'), onClick: async () => {
      const o = option(clock, step);
      if (length === 'forever' && !(await confirmDialog({
        title: t('Really keep seconds on permanently?'), danger: true, confirm: t('Turn on permanently'),
        text: o.days_left !== null && clock.left > 0 ? t('The clock then keeps running like this every day. It would reach the manufacturer’s rating for your display in {days_left}.', { days_left: span(o.days_left) }) : t('The clock then keeps running like this every day and wears your display nonstop.'),
      }))) return;
      const now = await api.post('/api/clock/seconds', { step, for: length, ...(length === 'forever' ? { confirm: 'forever' } : {}) }, { timeout: 60000 });
      adopt(now);
      d.close(now);
    } })],
  });
  draw();
  return dialog.result;
}

const adopt = (ticks) => { if (frame.status) setStatus({ ...frame.status, clock: { synced: frame.status.clock.synced, time: frame.status.clock.time, timezone: frame.status.clock.timezone, ...ticks } }); };

/** Zurück auf 5 Minuten: Sekunden enden sofort, "jede Minute" wird an den Uhren der Seite geändert. */
async function switchOff(clock) {
  if (clock.seconds) { adopt(await api.delete('/api/clock/seconds', { timeout: 60000 })); return; }
  const path = url`/api/designs/${clock.design}`;
  const page = await api.get(path);
  await api.put(path, { ...page, elements: page.elements.map((el) => (el.properties?.tickMinutes === 1 ? { ...el, properties: { ...el.properties, tickMinutes: 5 } } : el)) });
  adopt({ ...clock, tick_s: 300 });
}

function words(clock) {
  if (clock.seconds) {
    const pace = every(clock.actual_s || (clock.tick_s === 1 ? clock.fastest_s : clock.tick_s));
    const end = clock.until ? t('It moves {pace}, until {until}.', { pace, until: until(clock.until) }) : t('It moves {pace}, with no end.', { pace });
    return clock.possible
      ? { kind: 'warning', title: t('The clock is running with seconds'), text: [end, t('This puts heavy wear on your display.'), clock.plain && t('While it runs, the picture is pure black and white.')].filter(Boolean).join(' ') }
      : { kind: 'warning', title: t('Seconds are turned on but paused'), text: `${clock.why} ${clock.until ? t('Turned on until {until}.', { until: until(clock.until) }) : t('After that they continue by themselves, with no end.')}` };
  }
  if (clock.tick_s === 60 && clock.design) return { kind: 'info', title: t('The clock moves every minute'), text: t('This wears your display more than updating every 5 minutes.') };
  return null;
}

/** Bleibender Hinweis mit "Ausschalten"; el.update(status) bei jedem neuen Stand. */
export function clockHint({ signal, seconds = false } = {}) {
  const el = h('div', { class: 'stapel', hidden: true });
  let key;
  let timer;
  el.update = (status) => {
    const clock = status?.clock;
    const say = clock && (clock.seconds || !seconds) ? words(clock) : null;
    clearTimeout(timer);
    // Das Ende steht fest, also dann einmal nachsehen.
    if (clock?.seconds && clock.until) timer = setTimeout(() => { if (!signal?.aborted) refreshStatus({ signal }).catch(() => {}); }, Math.min(2 ** 31 - 1, Math.max(0, new Date(clock.until) - Date.now()) + 5000));
    const now = JSON.stringify([say, clock?.design]);
    if (now === key) return;
    key = now;
    el.hidden = !say;
    fill(el, say && notice({ ...say, actions: button({ label: t('Turn off'), small: true, busy: t('One moment'), onClick: async () => {
      const place = el.parentElement;
      await switchOff(frame.status?.clock || clock);
      announce(t('Turned off.'));
      // Der Knopf ist weg; mit der Tastatur geht es an derselben Stelle weiter.
      if (place && (!document.activeElement || document.activeElement === document.body)) { place.tabIndex = -1; place.focus({ preventScroll: true }); }
    } }) }));
  };
  signal?.addEventListener('abort', () => clearTimeout(timer));
  return el;
}
