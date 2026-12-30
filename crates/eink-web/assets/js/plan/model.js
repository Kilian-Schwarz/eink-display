// Reine Planungslogik, ohne Dokument und Netz. Regeln wie eink-schedule (Vertrag 4.1); Test: .test/model.test.mjs
// Datumsangaben sind "JJJJ-MM-TT", jährliche "MM-TT"; Uhrzeiten "HH:MM".
import { canRemember, memoriesOf } from '../diashow/erinnerungen.js';
import { WEEKDAYS, weekdays as weekdayText } from '../core/format.js';
import { t, lang } from '../core/sprache.js';

export const MONTHS = [t('January'), t('February'), t('March'), t('April'), t('May|month'), t('June'), t('July'), t('August'), t('September'), t('October'), t('November'), t('December')];
/** Erlaubte Wechseltakte (Vertrag 4.2). */
export const PERIODS = [
  [5, t('Every 5 minutes')], [10, t('Every 10 minutes')], [15, t('Every 15 minutes')], [30, t('Every 30 minutes')],
  [60, t('Every hour')], [120, t('Every 2 hours')], [180, t('Every 3 hours')], [360, t('Every 6 hours')],
  [720, t('Twice a day')], [1440, t('Every day')], [2880, t('Every 2 days')], [10080, t('Every week')],
];
export const periodText = (m) => PERIODS.find(([n]) => n === m)?.[1] || (m % 1440 === 0 ? t('Every {n} days', { n: m / 1440 }) : t('Every {m} minutes', { m }));
export const ORDERS = [['listed', t('In order')], ['shuffle', t('Shuffled')], ['date', t('By date taken')]];
export const ALL_PHOTOS = 'alle';

const pad = (n) => String(n).padStart(2, '0');
const utc = (iso) => new Date(`${iso}T00:00:00Z`);
export const addDays = (iso, n) => new Date(utc(iso).getTime() + n * 864e5).toISOString().slice(0, 10);
export const weekdayOf = (iso) => WEEKDAYS[(utc(iso).getUTCDay() + 6) % 7][0];
const leap = (y) => (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
export const minuteOf = (hhmm) => Number(hhmm.slice(0, 2)) * 60 + Number(hhmm.slice(3));
const clock = (min) => (min === 1440 ? '24:00' : `${pad(Math.floor(min / 60) % 24)}:${pad(min % 60)}`);

export const isOccasion = (entry) => !!entry.when.dates;

/** Gehört der Kalendertag zum Zeitraum? (beide Tage gehören dazu, 29.02. jährlich sonst am 28.02.) */
export function inDates(dates, iso) {
  if (!dates) return true;
  if (!dates.yearly) return dates.from <= iso && iso <= dates.to;
  const fit = (md) => (md === '02-29' && !leap(Number(iso.slice(0, 4))) ? '02-28' : md);
  const day = iso.slice(5);
  const [from, to] = [fit(dates.from), fit(dates.to)];
  return dates.from <= dates.to ? from <= day && day <= to : day >= from || day <= to;
}
export const startsOn = (when, iso) => inDates(when.dates, iso) && (!when.weekdays?.length || when.weekdays.includes(weekdayOf(iso)));
const span = (when) => {
  if (!when.time) return [0, 1440];
  const [a, b] = [minuteOf(when.time.from), minuteOf(when.time.to)];
  return [a, a < b ? b : b + 1440];
};

/** Gilt der Eintrag an diesem Tag zu dieser Minute? Nachtfenster zählen zum Starttag. */
export function activeAt(entry, iso, minute) {
  const [a, b] = span(entry.when);
  return (startsOn(entry.when, iso) && minute >= a && minute < b) || (b > 1440 && minute < b - 1440 && startsOn(entry.when, addDays(iso, -1)));
}

/** Erster Tag ab `today`, an dem beide gleichzeitig gelten: { date, from, to, whole } oder null. */
export function meeting(a, b, today) {
  const [a0, a1] = span(a.when);
  const [b0, b1] = span(b.when);
  const shifts = [0, -1, 1].filter((s) => a0 < b1 + s * 1440 && b0 + s * 1440 < a1);
  if (!shifts.length) return null;
  const starts = [a, b].filter((e) => e.when.dates && !e.when.dates.yearly).map((e) => e.when.dates.from);
  const first = [addDays(today, -1), ...starts].sort().at(-1);
  // Vier Jahre reichen auch für den 29.02.
  for (let i = 0; i < 1500; i++) {
    const day = addDays(first, i);
    if (!startsOn(a.when, day)) continue;
    for (const s of shifts) {
      if (!startsOn(b.when, addDays(day, s))) continue;
      const start = Math.max(a0, b0 + s * 1440);
      const end = Math.min(a1, b1 + s * 1440);
      const date = addDays(day, Math.floor(start / 1440));
      if (date < today) continue;
      const len = end - start;
      return { date, from: clock(start % 1440), to: clock((start % 1440) + len > 1440 ? ((start % 1440) + len) % 1440 : (start % 1440) + len), whole: len >= 1440 };
    }
  }
  return null;
}

/** Überschneidungen innerhalb derselben Gruppe; der obere Eintrag gewinnt. */
export function conflicts(entries, today) {
  const on = entries.filter((e) => e.enabled);
  const list = [];
  for (let i = 0; i < on.length; i++) {
    for (let k = i + 1; k < on.length; k++) {
      if (isOccasion(on[i]) !== isOccasion(on[k])) continue;
      const hit = meeting(on[i], on[k], today);
      if (hit) list.push({ winner: on[i], loser: on[k], ...hit });
    }
  }
  return list;
}

const dayMonth = (md) => t('{day} {month}|date', { day: Number(md.slice(3)), month: MONTHS[Number(md.slice(0, 2)) - 1] });
export const fullDate = (iso) => `${dayMonth(iso.slice(5))} ${iso.slice(0, 4)}`;
/** "Do., 24.12.", "Thu 24 Dec" (anderes Jahr mit Jahreszahl) */
export function shortDay(iso, today) {
  const weekday = WEEKDAYS[(utc(iso).getUTCDay() + 6) % 7][1];
  const other = !!today && iso.slice(0, 4) !== today.slice(0, 4);
  if (lang === 'en') return `${weekday} ${Number(iso.slice(8))} ${MONTHS[Number(iso.slice(5, 7)) - 1].slice(0, 3)}${other ? ` ${iso.slice(0, 4)}` : ''}`;
  return `${weekday}., ${iso.slice(8)}.${iso.slice(5, 7)}.${other ? iso.slice(0, 4) : ''}`;
}
export const nearDay = (iso, today) => (iso === today ? t('Today') : iso === addDays(today, 1) ? t('Tomorrow') : t('On {iso}', { iso: shortDay(iso, today) }));

export function datesText(dates) {
  const { from, to, yearly } = dates;
  if (yearly) {
    if (from === to) return t('Every year on {from}', { from: dayMonth(from) });
    const head = from.slice(0, 2) === to.slice(0, 2) && from < to ? t('{day}|ordinal', { day: Number(from.slice(3)) }) : dayMonth(from);
    return t('Every year from {head} to {to}', { head, to: dayMonth(to) });
  }
  if (from === to) return t('On {from}', { from: fullDate(from) });
  const sameMonth = from.slice(0, 7) === to.slice(0, 7);
  const head = sameMonth ? t('{day}|ordinal', { day: Number(from.slice(8)) }) : from.slice(0, 4) === to.slice(0, 4) ? dayMonth(from.slice(5)) : fullDate(from);
  return t('From {head} to {to}', { head, to: fullDate(to) });
}
export const timeText = (time) => (time ? t('{from} to {to}|times', { from: time.from, to: time.to }) : t('all day'));
export function whenText(when) {
  if (!when.dates) return `${weekdayText(when.weekdays || [])}, ${timeText(when.time)}`;
  const parts = [datesText(when.dates)];
  if (when.weekdays?.length) parts.push(t('{weekdays} only', { weekdays: weekdayText(when.weekdays) }));
  if (when.time) parts.push(timeText(when.time));
  return parts.join(', ');
}

/** "Am Do., 24.12. gewinnt „Weihnachten“. „Advent“ kommt dann nicht dran." */
export function conflictText(c, today) {
  const hours = c.whole ? '' : t(' from {from} to {to}', { from: c.from, to: c.to });
  let when;
  if (isOccasion(c.winner)) when = `${nearDay(c.date, today)}${hours}`;
  else {
    const days = WEEKDAYS.map(([id]) => id).filter((id) => [c.winner, c.loser].every((e) => !e.when.weekdays?.length || e.when.weekdays.includes(id)));
    const which = days.length === 7 || !days.length ? t('Every day') : weekdayText(days);
    when = `${which}${hours}`;
  }
  if (c.winner.name === c.loser.name) return t('{when}: the upper entry “{name}” wins. The second one with this name doesn’t get a turn.', { when, name: c.winner.name });
  return t('{when}: “{name}” wins. “{x3}” doesn’t get a turn.', { when, name: c.winner.name, x3: c.loser.name });
}

const albumOf = (catalog, id) => catalog.albums.find((a) => a.id === id);
export function albumPhotos(catalog, id) {
  const visible = catalog.photos.filter((p) => !p.hidden);
  if (memoriesOf(id)) { const past = visible.filter(canRemember); return past.length ? past : visible; }
  if (id === ALL_PHOTOS) return visible;
  const names = new Set(albumOf(catalog, id)?.photos);
  return visible.filter((p) => names.has(p.filename));
}
export const photoTitle = (p) => (p.title || p.caption || p.original_name || p.filename).replace(/\.\w{3,4}$/, '');

/** Name in Klartext: „Seite „Küche““. */
export function showText(show, catalog, playlists = []) {
  switch (show?.type) {
    case 'design': { const d = catalog.designs.find((x) => x.id === show.id); return d ? t('Page “{name}”', { name: d.name }) : t('A deleted page'); }
    case 'album': { if (show.id === ALL_PHOTOS) return t('All photos in turn'); if (memoriesOf(show.id)) return t('Memories'); const a = albumOf(catalog, show.id); return a ? t('Album “{name}”', { name: a.name }) : t('A deleted album'); }
    case 'photo': { const p = catalog.photos.find((x) => x.filename === show.name); return p ? t('Photo “{p}”', { p: photoTitle(p) }) : t('A deleted photo'); }
    case 'playlist': {
      const l = playlists.find((x) => x.id === show.id);
      if (!l) return t('A deleted sequence');
      const one = l.items.length === 1 && l.items[0].type === 'album';
      return one ? `${showText(l.items[0], catalog)}, ${lower(periodText(l.every_minutes))}` : t('Sequence “{name}”', { name: l.name });
    }
    default: return t('Nothing selected');
  }
}
/** Für Sätze mit Artikel: "die Seite „Küche“". */
export const theShow = (text) => (lang === 'en'
  ? text.replace(/^(Page|Sequence|Photo|Album) /, (all, noun) => `the ${noun.toLowerCase()} `).replace(/^All /, 'all ')
  : text.replace(/^(Seite|Abfolge) /, 'die $1 ').replace(/^(Foto|Album) /, 'das $1 ').replace(/^Alle /, 'alle '));
export const lower = (text) => text.charAt(0).toLowerCase() + text.slice(1);

/** Warum der Rahmen etwas überspringt, sonst null. */
export function skipReason(show, catalog, playlists = []) {
  if (show.type === 'design') return catalog.designs.some((d) => d.id === show.id) ? null : t('That page no longer exists.');
  if (show.type === 'photo') return catalog.photos.some((p) => p.filename === show.name && !p.hidden) ? null : t('The photo has been deleted or hidden.');
  if (show.type === 'album') return albumPhotos(catalog, show.id).length ? null : t('There’s no visible photo in it.');
  const list = playlists.find((l) => l.id === show.id);
  if (!list) return t('That sequence no longer exists.');
  return list.items.some((i) => i.type !== 'playlist' && !skipReason(i, catalog)) ? null : t('There’s nothing in the sequence that can be shown.');
}

export const isPast = (entry, today) => !!entry.when.dates && !entry.when.dates.yearly && entry.when.dates.to < today;

/** Wie viel Zeit ein Eintrag belegt; der engere soll vor dem weiteren stehen. */
export function size(when) {
  const [a, b] = span(when);
  const share = (b - a) / 1440;
  if (!when.dates) return (when.weekdays?.length || 7) * share;
  const { from, to, yearly } = when.dates;
  const at = (s) => utc(yearly ? `2000-${s}` : s).getTime();
  let days = (at(to) - at(from)) / 864e5 + 1;
  if (days <= 0) days += 366;
  return days * share;
}

/** Neuer Eintrag kommt vor den ersten weiter gefassten, mit dem er sich überschneidet. */
export function insertEntry(entries, entry, today) {
  const at = entries.findIndex((e) => e.enabled && isOccasion(e) === isOccasion(entry) && size(e.when) > size(entry.when) && meeting(e, entry, today));
  const next = [...entries];
  next.splice(at < 0 ? next.length : at, 0, entry);
  return next;
}
/** Tauscht mit dem Nachbarn derselben Gruppe; dir = -1 nach oben, 1 nach unten. */
export function move(entries, id, dir) {
  const from = entries.findIndex((e) => e.id === id);
  if (from < 0) return entries;
  let to = from + dir;
  while (entries[to] && isOccasion(entries[to]) !== isOccasion(entries[from])) to += dir;
  if (!entries[to]) return entries;
  const next = [...entries];
  [next[from], next[to]] = [next[to], next[from]];
  return next;
}
/** Setzt `id` direkt vor `before`. */
export function moveBefore(entries, id, before) {
  const item = entries.find((e) => e.id === id);
  const next = entries.filter((e) => e.id !== id);
  const at = next.findIndex((e) => e.id === before);
  if (!item || at < 0) return entries;
  next.splice(at, 0, item);
  return next;
}

/** Vorschläge im Schritt "Wann?". `ready`: Datum steht schon fest. */
/** Ostersonntag als "JJJJ-MM-TT" (gregorianisch, Meeus/Jones/Butcher). */
export function easter(year) {
  const a = year % 19; const b = Math.floor(year / 100); const c = year % 100;
  const d = (19 * a + b - Math.floor(b / 4) - Math.floor((b - Math.floor((b + 8) / 25) + 1) / 3) + 15) % 30;
  const e = (32 + 2 * (b % 4) + 2 * Math.floor(c / 4) - d - (c % 4)) % 7;
  const f = d + e - 7 * Math.floor((a + 11 * d + 22 * e) / 451) + 114;
  return `${year}-${String(Math.floor(f / 31)).padStart(2, '0')}-${String((f % 31) + 1).padStart(2, '0')}`;
}
export function suggestion(kind, today) {
  const year = Number(today.slice(0, 4)); const sunday = addDays(easter(year), 1) >= today ? easter(year) : easter(year + 1);
  const monday = addDays(today, ((8 - utc(today).getUTCDay()) % 7) || 7);
  const all = {
    geburtstag: { label: t('Birthday'), icon: 'gift', name: t('Birthday'), when: { dates: { from: today.slice(5), to: today.slice(5), yearly: true }, weekdays: [], time: null } },
    jahrestag: { label: t('Anniversary'), icon: 'gift', name: t('Anniversary'), when: { dates: { from: today.slice(5), to: today.slice(5), yearly: true }, weekdays: [], time: null } },
    advent: { label: t('Advent'), icon: 'star', ready: true, name: t('Advent'), when: { dates: { from: '12-01', to: '12-24', yearly: true }, weekdays: [], time: null } },
    weihnachten: { label: t('Christmas'), icon: 'gift', ready: true, name: t('Christmas'), when: { dates: { from: '12-24', to: '12-26', yearly: true }, weekdays: [], time: null } },
    ferien: { label: t('Vacation'), icon: 'sun', name: t('Vacation'), when: { dates: { from: monday, to: addDays(monday, 13), yearly: false }, weekdays: [], time: null } },
    tage: { label: t('Your own day'), icon: 'calendar-days', name: t('Special day'), when: { dates: { from: today, to: today, yearly: false }, weekdays: [], time: null } },
    // Nur für Seiten aus einer Vorlage zum Anlass, nicht in der Auswahl „Wann?“.
    silvester: { label: t('New Year’s Eve'), icon: 'star', ready: true, name: t('New Year’s Eve'), when: { dates: { from: '12-31', to: '01-01', yearly: true }, weekdays: [], time: null } },
    halloween: { label: t('Halloween'), icon: 'star', ready: true, name: t('Halloween'), when: { dates: { from: '10-31', to: '10-31', yearly: true }, weekdays: [], time: null } },
    ostern: { label: t('Easter'), icon: 'sun', ready: true, name: t('Easter'), when: { dates: { from: addDays(sunday, -2), to: addDays(sunday, 1), yearly: false }, weekdays: [], time: null } },
    morgens: { label: t('Every morning'), icon: 'sun', ready: true, name: t('Every morning'), when: { dates: null, weekdays: [], time: { from: '05:00', to: '11:00' } } },
    mittags: { label: t('Every noon'), icon: 'sun', ready: true, name: t('Every noon'), when: { dates: null, weekdays: [], time: { from: '11:00', to: '14:00' } } },
    feierabend: { label: t('After work'), icon: 'house', ready: true, name: t('After work'), when: { dates: null, weekdays: ['mo', 'tu', 'we', 'th', 'fr'], time: { from: '16:00', to: '20:00' } } },
    abends: { label: t('Every evening'), icon: 'house', ready: true, name: t('Every evening'), when: { dates: null, weekdays: [], time: { from: '18:00', to: '22:00' } } },
    nachts: { label: t('Every night'), icon: 'star', ready: true, name: t('Every night'), when: { dates: null, weekdays: [], time: { from: '21:00', to: '05:00' } } },
    sonntag: { label: t('Every Sunday'), icon: 'sun', ready: true, name: t('Every Sunday'), when: { dates: null, weekdays: ['su'], time: null } },
    wochenende: { label: t('Every weekend'), icon: 'sun', ready: true, name: t('Every weekend'), when: { dates: null, weekdays: ['sa', 'su'], time: null } },
    woche: { label: t('Every week'), icon: 'repeat', name: '', when: { dates: null, weekdays: [], time: { from: '06:00', to: '09:00' } } },
  };
  return all[kind] ? { kind, ...all[kind] } : null;
}
/** Aus der Liste der Geburtstage und Jahrestage: wer an seinem Tag noch keinen Eintrag im Plan hat. */
export const unplanned = (people, entries) => (people || []).filter((p) => !entries.some((e) => e.when.dates?.yearly && e.when.dates.from === p.day && e.when.dates.to === p.day));
/** Kurzer Verweis auf jemanden in der Liste, für die Adresse des Assistenten. */
export const personKey = (p) => `${p.day} ${p.name}`;
export const SUGGESTIONS = ['geburtstag', 'jahrestag', 'advent', 'weihnachten', 'ferien', 'tage', 'woche'];

/** Vorschlag für den Namen eines Wocheneintrags. */
export function weekName(when) {
  const at = when.time;
  const part = !at ? '' : minuteOf(at.from) < 11 * 60 ? t('mornings') : minuteOf(at.from) < 17 * 60 ? t('daytime') : t('evenings');
  const days = when.weekdays?.length ? weekdayText(when.weekdays) : t('Daily');
  return part ? `${days} ${part}` : days;
}

/** Fehler eines Eintrags je Feld; {} = in Ordnung. */
export function entryProblems(entry) {
  const p = {};
  if (!entry.name.trim()) p.name = t('Give the entry a name.');
  const d = entry.when.dates;
  if (d && (!d.from || !d.to)) p.dates = t('Please enter both days.');
  else if (d && !d.yearly && d.to < d.from) p.dates = t('The end is before the start.');
  const span = entry.when.time;
  if (span && (!span.from || !span.to)) p.time = t('Please enter a start and an end.');
  else if (span && span.from === span.to) p.time = t('Start and end are the same. Choose two different times.');
  return p;
}

/** Zeitpunkt zu einer Wanduhrzeit in der Zeitzone des Rahmens (ISO, UTC). */
export function instant(iso, hhmm, zone) {
  const wall = Date.parse(`${iso}T${hhmm}:00Z`);
  const offset = (ts) => {
    const p = Object.fromEntries(new Intl.DateTimeFormat('en-US', { timeZone: zone, hourCycle: 'h23', year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' }).formatToParts(new Date(ts)).map((x) => [x.type, x.value]));
    return Date.parse(`${p.year}-${p.month}-${p.day}T${p.hour}:${p.minute}:00Z`) - ts;
  };
  let ts = wall - offset(wall);
  ts = wall - offset(ts);
  return new Date(ts).toISOString();
}

/** Die nächsten besonderen Tage (je Eintrag der erste ab heute). */
export function upcoming(entries, today, limit = 6) {
  const out = [];
  for (const e of entries.filter((x) => x.enabled && isOccasion(x) && !isPast(x, today))) {
    const start = e.when.dates.yearly || e.when.dates.from < today ? today : e.when.dates.from;
    for (let i = 0; i < 1500; i++) {
      const day = addDays(start, i);
      if (startsOn(e.when, day)) { out.push({ date: day, entry: e }); break; }
    }
  }
  return out.sort((a, b) => a.date.localeCompare(b.date)).slice(0, limit);
}

/** Grund eines Abschnitts in Klartext, mit dem, was zurücksteht. iso/minute = Beginn des Abschnitts. */
export function why(reason, entries, iso, minute) {
  const entry = entries.find((e) => e.id === reason.entry);
  const others = entries.filter((e) => e.enabled && e !== entry && activeAt(e, iso, minute));
  const names = (list) => list.map((e) => t('“{name}”', { name: e.name })).join(t(' and |list'));
  const instead = (winner) => (others.length ? t(' {winner} comes before {others}.', { winner, others: names(others) }) : '');
  switch (reason.kind) {
    case 'override': return t('Picked by you, until its time is up.');
    case 'occasion': return entry ? t('Because “{name}” is a special day.{instead}', { name: entry.name, instead: instead(t('“{name}”', { name: entry.name })) }) : t('A special day from your schedule.');
    case 'weekly': return entry ? t('Because it’s “{name}” time this week.{instead}', { name: entry.name, instead: instead(t('“{name}”', { name: entry.name })) }) : t('From your weekly schedule.');
    case 'default': return t('Nothing else is planned, so this is your default.');
    default: return t('Nothing set up yet, so just the date.');
  }
}
