// Uhr jede Minute oder mit Sekunden: Rückfrage mit Zahlen für dieses Display, und der Hinweis, solange sie läuft.
// Sekunden sind ein Zustand des Rahmens (POST /api/clock/seconds), "jede Minute" gehört zur Uhr auf der Seite.
import { api, url } from './api.js';
import { remote } from './basis.js';
import { announce, fill, h } from './dom.js';
import { choiceField, selectField } from './fields.js';
import { dayTime, number, plural, time, day } from './format.js';
import { frame, refreshStatus, setStatus } from './status.js';
import { button, confirmDialog, notice, openDialog } from './ui.js';

const STEPS = { 1: 'Jede Sekunde', 5: 'Alle 5 Sekunden', 10: 'Alle 10 Sekunden', 30: 'Alle 30 Sekunden' };
/** 1, 5, 60 … als „jede Sekunde“, „alle 5 Sekunden“, „jede Minute“. */
const every = (s) => (s === 1 ? 'jede Sekunde' : s === 60 ? 'jede Minute' : s < 60 ? `alle ${s} Sekunden` : `alle ${plural(s / 60, 'Minute', 'Minuten')}`);
const about = (n) => number(n < 100 ? n : n < 10000 ? Math.round(n / 10) * 10 : Math.round(n / 1000) * 1000);
/** Grobe Dauer: Der Nennwert gibt keine genaue Zahl her. */
export function span(days, n = 'n') {
  if (days < 2) return `etwa eine${n ? 'm' : 'n'} Tag`;
  if (days < 60) return `etwa ${number(days)} Tage${n}`;
  if (days < 730) return `etwa ${number(Math.round(days / 30.4))} Monate${n}`;
  return `etwa ${number(Math.round(days / 365))} Jahre${n}`;
}
const option = (clock, step) => clock.options?.find((o) => o.step === step);
const until = (value) => (day(value) === 'heute' ? `${time(value)} Uhr` : dayTime(value));

/** Nennwert des Herstellers, Rest dieses Displays und was das heißt. */
function wearLines(clock) {
  if (!clock.rated) return ['Für dieses Display gibt es keine Herstellerangabe, wie viele Aktualisierungen es verträgt.'];
  const rest = clock.left === 0 ? 'Die hat es schon hinter sich.' : clock.left / clock.rated > 0.99 ? 'Davon ist bisher kaum etwas verbraucht.' : `Davon sind noch rund ${about(clock.left)} übrig.`;
  return [`Der Hersteller nennt für dieses Display ${number(clock.rated)} Aktualisierungen. ${rest} Das ist ein Nennwert, kein festes Ende: Danach läuft das Display meist weiter, kann aber blasser werden oder Schatten zeigen.`];
}
const power = (o) => (o.extra_wh_day < 0.1 ? 'Der Strom dafür fällt nicht ins Gewicht.' : `Strom: geschätzt ${number(o.extra_wh_day, 1)} Wattstunden mehr am Tag, wenn sie immer läuft. Im Jahr wären das rund ${number(o.extra_wh_day * 0.365, 1)} Kilowattstunden.`);

/** Rückfrage vor "jede Minute". Liefert true oder false. */
export async function askMinute() {
  const clock = await latest();
  const o = clock && option(clock, 60);
  const lines = o ? [
    `Der Rahmen zeichnet die Uhr dann rund ${about(o.per_day)}-mal am Tag neu, fünfmal so oft wie alle 5 Minuten. Alle 15 Minuten baut er das ganze Bild neu auf und flackert dabei kurz.`,
    o.days_left !== null && clock.left > 0 && `Liefe die Uhr immer so, wäre der Nennwert des Herstellers in ${span(o.days_left)} erreicht.`,
    ...wearLines(clock), power(o)].filter(Boolean)
    : ['Das Display wird fünfmal so oft neu gezeichnet wie bei 5 Minuten und nutzt sich entsprechend schneller ab.'];
  return (await openDialog({
    title: 'Uhr jede Minute weiterstellen?',
    body: h('div', { class: 'stapel' }, lines.map((t) => h('p', null, t))),
    actions: (d) => [button({ label: 'Abbrechen', onClick: () => d.close() }), button({ label: 'Jede Minute nehmen', kind: 'main', onClick: () => d.close(true) })],
  }).result) === true;
}

async function latest() {
  try { return (await refreshStatus()).clock; } catch { return frame.status?.clock; }
}

const LENGTHS = { '10m': 'Für 10 Minuten', '1h': 'Für eine Stunde', evening: 'Bis heute Abend', forever: 'Dauerhaft' };
/** Von unterwegs höchstens eine Stunde, länger nimmt der Rahmen es nicht an. */
export const lengths = (away = remote) => Object.entries(LENGTHS).filter(([value]) => !away || SECONDS[value]);
const SECONDS = { '10m': 600, '1h': 3600 };

const ELSEWHERE = 'Sekunden laufen immer auf der Seite, die gerade auf dem Rahmen zu sehen ist. Zeig diese Seite zuerst auf dem Rahmen an, dann kannst du sie hier einschalten.';

/** Sekunden einschalten, mit Warnung. design: Seite, an der gerade gearbeitet wird. Liefert den neuen Stand oder undefined. */
export async function secondsDialog({ design, dirty = false } = {}) {
  const clock = await latest();
  let why = null;
  if (!clock) why = 'Der Rahmen antwortet gerade nicht. Versuche es in einer Minute noch einmal.';
  else if (dirty) why = 'Speichere zuerst deine Änderungen, damit der Rahmen diese Uhr kennt.';
  else if (clock.options.length && design && clock.design !== design) why = ELSEWHERE;
  else if (!clock.possible) why = clock.why;
  if (why) {
    await openDialog({ title: 'Sekunden gehen gerade nicht', text: why, actions: (d) => [button({ label: 'Verstanden', kind: 'main', onClick: () => d.close() })] }).result;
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
    const always = o.days_left !== null && clock.left > 0 ? ` Liefe sie immer so, wäre der Nennwert des Herstellers in ${span(o.days_left)} erreicht.` : '';
    fill(facts, notice({ kind: 'warning', title: 'Sekunden nutzen dein Display stark ab', text: `${SECONDS[length] ? `${LENGTHS[length]} sind das rund ${n} Aktualisierungen.` : `Das sind rund ${n} Aktualisierungen in jeder Stunde.`}${always}` }));
    fill(more, [
      clock.plain && 'Solange Sekunden laufen, zeigt der Rahmen die Seite in reinem Schwarz und Weiß. Fotos bestehen dann aus feinen Punkten.',
      'Alle 10 Minuten baut der Rahmen das ganze Bild neu auf und flackert dabei kurz. In der Ruhezeit und nach einem Neustart laufen keine Sekunden.',
      ...wearLines(clock), power(o)].filter(Boolean).map((t) => h('p', null, t)));
    go?.setLabel(length === 'forever' ? 'Dauerhaft einschalten …' : `${LENGTHS[length]} einschalten`);
  };
  let go;
  const dialog = openDialog({
    title: 'Uhr mit Sekunden',
    body: h('div', { class: 'felder' },
      facts,
      selectField({ label: 'Wie oft springt die Uhr?', value: String(step), options: Object.entries(STEPS).map(([value, label]) => ({ value, label: value === '1' && clock.fastest_s > 1 ? `So oft es geht, ${every(clock.fastest_s)}` : label })), onChange: (v) => { step = Number(v); draw(); } }),
      choiceField({ label: 'Wie lange?', layout: 'liste', value: length, hint: remote ? 'Länger geht nur zu Hause.' : undefined, options: lengths().map(([value, label]) => ({ value, label, text: value === 'evening' ? 'Bis zur Ruhezeit, sonst bis 22 Uhr' : undefined })), onChange: (v) => { length = v; draw(); } }),
      more),
    actions: (d) => [button({ label: 'Abbrechen', onClick: () => d.close() }), go = button({ label: 'Einschalten', kind: 'main', busy: 'Einen Moment', onClick: async () => {
      const o = option(clock, step);
      if (length === 'forever' && !(await confirmDialog({
        title: 'Sekunden wirklich dauerhaft?', danger: true, confirm: 'Dauerhaft einschalten',
        text: o.days_left !== null && clock.left > 0 ? `Die Uhr läuft dann jeden Tag so weiter. In ${span(o.days_left)} wäre der Nennwert erreicht, den der Hersteller für dein Display nennt.` : 'Die Uhr läuft dann jeden Tag so weiter und nutzt dein Display ohne Pause ab.',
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
    const rest = !clock.until && clock.days_left !== null && clock.left > 0 ? ` In diesem Tempo ist der Nennwert des Herstellers in ${span(clock.days_left)} erreicht.` : '';
    const end = clock.until ? `Sie springt ${pace}, bis ${until(clock.until)}.` : `Sie springt ${pace}, ohne Ende.`;
    return clock.possible
      ? { kind: 'warning', title: 'Die Uhr läuft mit Sekunden', text: `${end} Das nutzt dein Display stark ab.${rest}${clock.plain ? ' So lange ist das Bild reines Schwarz-Weiß.' : ''}` }
      : { kind: 'warning', title: 'Sekunden sind eingeschaltet, pausieren aber', text: `${clock.why} ${clock.until ? `Eingeschaltet bis ${until(clock.until)}.` : 'Danach laufen sie von selbst weiter, ohne Ende.'}` };
  }
  if (clock.tick_s === 60 && clock.design) return { kind: 'info', title: 'Die Uhr springt jede Minute', text: `Das beansprucht dein Display mehr als alle 5 Minuten.${clock.days_left !== null && clock.left > 0 ? ` Bis zum Nennwert des Herstellers sind es so noch ${span(clock.days_left, '')}.` : ''}` };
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
    fill(el, say && notice({ ...say, actions: button({ label: 'Ausschalten', small: true, busy: 'Einen Moment', onClick: async () => {
      const place = el.parentElement;
      await switchOff(frame.status?.clock || clock);
      announce('Ausgeschaltet.');
      // Der Knopf ist weg; mit der Tastatur geht es an derselben Stelle weiter.
      if (place && (!document.activeElement || document.activeElement === document.body)) { place.tabIndex = -1; place.focus({ preventScroll: true }); }
    } }) }));
  };
  signal?.addEventListener('abort', () => clearTimeout(timer));
  return el;
}
