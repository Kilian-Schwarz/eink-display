// Ausfüllen statt gestalten: Welche Angaben braucht eine Seite, und wie kommen sie hinein.
// Jedes Element darf in `properties` stehen haben:
//   slot     Name des Felds. Elemente mit demselben slot werden gemeinsam ausgefüllt.
//   ask      Frage dazu ("Wem gratulierst du?"). Texte ohne ask sind Gestaltung und werden nicht gefragt.
//   askHint, askRows (mehrzeilig ab 2), askList (Liste zum Abhaken), askMax (Zeichen, die gut passen),
//   fixed    true: gehört fest zur Vorlage und wird nie gefragt (Fotos einer eigenen Vorlage)
//   askDay   true: darf sich nach der Tageszeit richten (tageszeit.js); 'an': tut es von Anfang an
//   askPart  Bild passt nur dazu (morgens … nachts, sonntag, wochenende): dafür wechselnde Sätze
//   askPick  { Zeichen: Name }: eins davon auswählen statt schreiben (Symbole)
// Reine Funktionen. Geändert werden nur die genannten Eigenschaften, alles andere bleibt, wie es ist.
import { toSingle, toSlides } from '../../diashow/rotation.js';
import { kindOf } from '../catalog.js';
import { followPlace, ownPlace, readTarget, secondPlace, setProps, setText, textOf, usesPlace } from '../model.js';
import { fillIn, followParts, readGreeting, writeGreeting } from '../tageszeit.js';
import { hasPickups, ownDays, pickupProps } from '../../core/pickups.js';
import { wifiText } from './qr.js';
import { drawQr } from './wlan.js';
import { tDisplay } from '../../core/sprache.js';

const KIND = { image: 'photo', widget_calendar: 'calendar', widget_timer: 'event', widget_weather: 'place', widget_forecast: 'place', widget_umbrella: 'place', widget_holidays: 'state', widget_birthdays: 'people', widget_pickups: 'pickups', widget_news: 'news', widget_hass: 'hass', widget_qr: 'wifi' };
/** Art der Angabe, die ein Element braucht, oder null. */
export const askOf = (el) => (el.properties?.fixed ? null : kindOf(el) === 'text' ? (el.properties?.ask ? (el.properties.askDay || el.properties.askPart || el.properties.variants ? 'greeting' : 'text') : null) : kindOf(el) === 'widget_progress' ? (el.properties?.ask ? 'period' : null) : KIND[kindOf(el)] || null);
/** Ort und Bundesland gelten für die ganze Seite, alles andere je Feld. Ein zweiter Ort zählt als Feld. */
const slotOf = (el, kind) => (kind === 'state' || (kind === 'place' && !secondPlace(el)) ? kind : [kind, el.properties?.slot || el.id, ['text', 'greeting'].includes(kind) && el.properties.part].filter(Boolean).join(':'));

const READ = {
  text: (el) => textOf(el),
  greeting: (el) => readGreeting(el),
  photo: ({ properties: p }) => (p.source?.kind === 'album' ? { album: p.source.album, everyMinutes: p.source.everyMinutes, order: p.source.order, first: p.image || '' } : { name: p.image || p.src || '' }),
  calendar: ({ properties: p }) => p.icalUrl || '',
  pickups: ({ properties: p }) => ({ icalUrl: p.icalUrl || '', pickups: ownDays(p) }),
  event: ({ properties: p }) => {
    const t = p.target || {};
    if (t.kind === 'calendar' || t.kind === 'list') return { label: p.label || '', named: 'label' in p, other: t.kind };
    if (t.kind === 'since') return { label: p.label || '', named: 'label' in p, since: true, date: readTarget(t.date)?.day || '', unit: t.unit || 'days', ...('milestones' in p ? { round: !!p.milestones, roundText: p.milestoneText || '' } : {}) };
    const yearly = t.kind === 'yearly';
    return { label: p.label || '', named: 'label' in p, yearly, date: yearly ? t.date || '' : readTarget(p.targetDate)?.day || '' };
  },
  place: ({ properties: p }) => (p.latitude === undefined || p.latitude === '' ? null : { name: p.locationName || '', lat: Number(p.latitude), lon: Number(p.longitude) }),
  state: ({ properties: p }) => p.state || '',
  people: () => '',
  news: ({ properties: p }) => p.feedUrl || '',
  hass: ({ properties: p }) => ({ entityId: p.entityId || '', label: p.label || '', hassMode: p.hassMode || 'temperature' }),
  wifi: ({ properties: p }) => ({ ssid: '', password: '', hidden: false, ...p.wifi }),
  period: ({ properties: p }) => p.period || 'year',
};

/** Mehrere Teile eines Zählers: Zählen sie verschieden, wird die Einheit nicht gefragt. */
const join = (value, more) => { if (more.unit !== value.unit) value.unit = ''; if ('round' in more && !('round' in value)) Object.assign(value, { round: more.round, roundText: more.roundText }); };

/** Fragen zu einer Seite in Lesereihenfolge: { id, kind, slot, ask, hint, rows, list, max, value, ids } */
export function questions(elements) {
  const found = new Map();
  for (const el of elements) {
    const kind = el.visible === false ? null : askOf(el);
    if (!kind) continue;
    const id = slotOf(el, kind); const p = el.properties;
    const old = found.get(id);
    if (old) { old.ids.push(el.id); old.y = Math.min(old.y, el.y); old.ask ||= p.ask || ''; if (kind === 'event' && p.label && !old.value.label) Object.assign(old.value, { label: p.label, named: true }); if (old.value?.since) join(old.value, READ.event(el)); continue; }
    found.set(id, { id, kind, own: kind === 'place' && secondPlace(el), slot: p.slot || el.id, ask: p.ask || '', hint: p.askHint || '', rows: p.askRows || 1, list: !!p.askList, max: p.askMax || 0, pick: p.askPick || null, value: READ[kind](el), ids: [el.id], x: el.x, y: el.y });
  }
  const order = ['event', 'greeting', 'text', 'photo', 'calendar', 'wifi', 'news', 'hass', 'period', 'people', 'place', 'state'];
  const rank = (q) => order.indexOf(q.kind);
  // Erst was die Seite ausmacht, zuletzt, was für den ganzen Rahmen gilt. Texte in Lesereihenfolge (Zeilen von 40 Punkten).
  return [...found.values()].sort((a, b) => rank(a) - rank(b) || Math.round(a.y / 40) - Math.round(b.y / 40) || a.x - b.x).map(({ x, y, ...q }) => q);
}

export function photoProps({ album, name, first, everyMinutes = 1440, order = 'shuffle' }) {
  return album ? { source: { kind: 'album', album, everyMinutes, order }, image: first || '' } : { source: undefined, image: name || '' };
}
function eventProps(p, { label, date, yearly, other, since, unit, round, roundText }) {
  const name = 'label' in p ? { label } : {};
  if (other) return name;
  if (since) return { ...name, target: { ...p.target, kind: 'since', date, ...(unit ? { unit } : {}) }, ...('milestones' in p ? { milestones: !!round, milestoneText: roundText || '' } : {}) };
  if (yearly) return { ...name, target: { kind: 'yearly', date: date.slice(-5) } };
  return { ...name, target: { kind: 'date' }, targetDate: date ? `${date}T00:00:00` : undefined };
}
const WRITE = {
  people: (el) => el,
  text: (el, v) => setText(el, v),
  greeting: (el, v) => writeGreeting(el, v),
  photo: (el, v) => {
    const { source } = photoProps(v);
    if (!source) return setProps(el.properties.source ? toSingle(el) : el, { image: v.name || '' });
    return el.properties.source ? setProps(el, { source: { ...el.properties.source, ...source }, image: v.first || el.properties.image || '' }) : toSlides(el, source, v.first);
  },
  calendar: (el, v) => setProps(el, { icalUrl: v }),
  pickups: (el, v) => setProps(el, pickupProps(v)),
  event: (el, v) => setProps(el, eventProps(el.properties, v)),
  place: (el, v) => (!v ? el : secondPlace(el) ? ownPlace(el, v) : followPlace(el, v)),
  state: (el, v) => setProps(el, { state: v || el.properties.state }),
  news: (el, v) => setProps(el, { feedUrl: v }),
  hass: (el, v) => setProps(el, { entityId: v.entityId, hassMode: v.hassMode, ...('label' in el.properties ? { label: v.label } : {}) }),
  wifi: (el, v) => setProps(el, { wifi: { ssid: v.ssid, password: v.password, hidden: !!v.hidden }, content: v.ssid ? wifiText(v) : undefined }),
  period: (el, v) => setProps(el, { period: v }),
};
/** Setzt die Antwort auf eine Frage ein. Beim WLAN folgen auch die Texte mit slot und fill: 'ssid' oder 'password'. */
export function answer(elements, question, value) {
  const { kind, slot } = question;
  const out = elements.map((el) => {
    if (kind === 'wifi' && kindOf(el) === 'text' && el.properties.slot === slot && el.properties.fill) return setText(el, el.properties.fill === 'ssid' ? value.ssid : value.password || tDisplay('no password'));
    return askOf(el) === kind && slotOf(el, kind) === question.id ? WRITE[kind](el, value) : el;
  });
  return kind === 'greeting' ? followParts(out, value) : out;
}
/** Neue Seite: Texte mit askDay 'an' bekommen gleich Sätze für jede Tageszeit. */
export const greet = (elements, quiet) => questions(elements).filter((q) => q.kind === 'greeting').reduce((list, q) => { const el = list.find((e) => e.id === q.ids[0]); return el.properties.askDay === 'an' && !el.properties.variants ? answer(list, q, fillIn({ ...readGreeting(el, { quiet }), mode: 'parts' })) : list; }, elements);

/** Ergänzt, was in den kurzen Vorlagendateien weggelassen ist, damit gespeicherte Seiten vollständig sind. */
export const complete = (elements) => elements.map((el, i) => ({ id: el.id, type: el.type, x: el.x, y: el.y, width: el.width, height: el.height, rotation: 0, zIndex: i + 1, locked: false, visible: true, groupId: null, ...el }));

/** Feste Beispieltermine einer Vorlage rücken auf ihr nächstes Datum ab heute. */
export function upcoming(elements, now = new Date()) {
  const today = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-${String(now.getDate()).padStart(2, '0')}`;
  return elements.map((el) => {
    const day = el.type === 'widget_timer' && el.properties.target?.kind === 'date' && el.properties.targetDate?.slice(0, 10);
    if (!day) return el;
    // Vorlagen nennen ein Jahr, in dem sie gestaltet wurden: Es zählt der nächste solche Tag.
    const here = `${today.slice(0, 4)}${day.slice(4)}`; const next = here >= today ? here : `${now.getFullYear() + 1}${day.slice(4)}`;
    return next === day ? el : setProps(el, { targetDate: `${next}T00:00:00` });
  });
}

/** Kommt die Seite jedes Jahr im Plan wieder, zählt auch ihr Countdown jedes Jahr. Unverändert bleibt dieselbe Liste. */
export function everyYear(elements) {
  const fixed = (el) => el.type === 'widget_timer' && el.properties.target?.kind === 'date' && el.properties.targetDate;
  return elements.some(fixed) ? elements.map((el) => (fixed(el) ? setProps(el, { target: { kind: 'yearly', date: el.properties.targetDate.slice(5, 10) }, targetDate: undefined }) : el)) : elements;
}

/** Übernimmt Bekanntes (Ort, Bundesland, Kalender, Fotos), ohne schon Beantwortetes zu ändern. */
export function applyKnown(elements, { place, state, calendar, photo }) {
  let out = elements;
  for (const q of questions(elements)) {
    if (q.kind === 'place' && !q.own && place) out = answer(out, q, place);
    if (q.kind === 'state' && state) out = answer(out, q, state);
    if (q.kind === 'calendar' && calendar && !q.value) out = answer(out, q, calendar);
    if (q.kind === 'photo' && photo && !q.value.name && !q.value.first) out = answer(out, q, { ...q.value, ...photo });
  }
  return out;
}

/** Erst beim Gebrauch: Die Sprache des Rahmens steht beim Laden noch nicht fest. */
const samples = () => ({
  widget_calendar: tDisplay('Today\n10:30 Dentist\n18:00 Parents’ evening\nTomorrow\n15:00 Bake a cake\nMonday\n07:00 Paper collection'),
  widget_umbrella: tDisplay('Take an umbrella, rain from 15:00'), widget_weather: tDisplay('21° sunny'), widget_forecast: tDisplay('Sat 12/26° sunny\nSun 13/25° fair\nMon 11/18° rain'),
  widget_news: tDisplay('Town library reopens\nNew bike bridge finished\nStorks return to the marsh'), widget_hass: tDisplay('21.5 °C'),
  widget_pickups: (p) => (p.layout === 'list' ? tDisplay('Tue 5 Jan General waste and paper\nFri 8 Jan Organic\nTue 19 Jan General waste') : tDisplay('Tomorrow: put out general waste and paper')),
  widget_birthdays: tDisplay('Grandma Erna in 2 days\nEmil in 9 days\nWedding in 12 days'),
});
const lacks = { widget_calendar: (p) => !p.icalUrl && !p.calendars?.some?.((c) => c?.icalUrl), widget_weather: (p) => p.latitude === undefined, widget_forecast: (p) => p.latitude === undefined, widget_umbrella: (p) => p.latitude === undefined, widget_news: (p) => !p.feedUrl, widget_hass: (p) => !p.entityId, widget_birthdays: () => true, widget_pickups: (p) => !hasPickups(p) };
/** Nur für die Vorschau: Beispieltext und Beispielcode, wo noch keine Daten da sind. Wird nie gespeichert. */
export const withSamples = (elements) => (elements.some((el) => el.type === 'widget_qr' && !el.properties.wifi?.ssid) ? drawQr(elements.map((el) => (el.type === 'widget_qr' && !el.properties.wifi?.ssid ? setProps(el, { wifi: { ssid: tDisplay('Example'), password: 'beispiel' } }) : el))) : elements).map((el) => (lacks[el.type]?.(el.properties) ? setProps(el, { whenEmpty: 'text', emptyText: typeof samples()[el.type] === 'function' ? samples()[el.type](el.properties) : samples()[el.type] }) : el));

export const usesPlaces = (elements) => elements.some(usesPlace);
/** Hat die Seite Felder aus einer Vorlage oder dem Baukasten? */
export const isGuided = (elements) => (elements || []).some((el) => el.properties?.slot);
