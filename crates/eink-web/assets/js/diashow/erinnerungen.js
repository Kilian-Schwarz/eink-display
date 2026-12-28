// Erinnerungen: Fotos vom selben Tag früherer Jahre. Gleiche Regel wie eink-core/src/memories.rs, ohne Dokument und Netz.
import { wallNow } from '../core/format.js';
import { t, tDisplay } from '../core/sprache.js';

const ALL = 'alle';
const NEAR = 3;
const DAY = 864e5;

/** Kennung der Quelle -> { spare, line } oder null. Mit Ersatzalbum "erinnerungen:album_x", ohne Text "erinnerungen-ohne". */
export function memoriesOf(id) {
  const [, head, spare] = /^(erinnerungen(?:-ohne)?)(?::(.*))?$/.exec(id || '') || [];
  if (!head) return null;
  return { spare: !spare || memoriesOf(spare) ? ALL : spare, line: head === 'erinnerungen' };
}
export const memoriesId = ({ spare = ALL, line = true } = {}) => `erinnerungen${line ? '' : '-ohne'}${spare === ALL ? '' : `:${spare}`}`;

/** Name einer Quelle; undefined, wenn es das Album nicht mehr gibt. */
export const sourceName = (id, albums) => (memoriesOf(id) ? t('Memories') : id === ALL ? t('All photos') : albums.find((a) => a.id === id)?.name);
/** Kann das Foto überhaupt als Erinnerung kommen? */
export const canRemember = (p) => !!p.taken_at && !p.hidden && !p.no_memory;
/** "Für 143 von 365 Tagen gibt es ein passendes Foto." */
export const daysText = (days) => (days ? t('There’s a matching photo for {days} of 365 days.', { days }) : t('There’s no matching photo for any day yet. Only photos with a date taken in earlier years count.'));

const utc = (y, m, d) => { const t = Date.UTC(y, m - 1, d); return new Date(t).getUTCMonth() === m - 1 ? t : Date.UTC(y, 1, 28); };
const parts = (iso) => iso.split('-').map(Number);
/** Aufnahmetag am Ort des Rahmens, oder null. */
const takenDay = (p, zone) => (canRemember(p) && !Number.isNaN(Date.parse(p.taken_at)) ? parts(wallNow(zone, new Date(p.taken_at)).date) : null);

function anniversary([y, m, d], today, year) {
  let best = null;
  for (const at of [year - 1, year, year + 1]) {
    const away = Math.abs(utc(at, m, d) - today) / DAY;
    if (at > y && away <= NEAR && (!best || away < best.away)) best = { years: at - y, away };
  }
  return best;
}
const lineOf = (exact, years) => {
  if (years === 1) return exact ? tDisplay('One year ago today') : tDisplay('One year ago this week');
  return exact ? tDisplay('{years} years ago today', { years }) : tDisplay('{years} years ago this week', { years });
};
/** Passende Fotos als [{ photo, line }], in der Reihenfolge der Liste. */
export function memories(photos, zone, now = new Date()) {
  const [y, m, d] = parts(wallNow(zone, now).date);
  const today = Date.UTC(y, m - 1, d);
  const found = photos.map((photo) => ({ photo, hit: takenDay(photo, zone) })).filter((x) => x.hit).map((x) => ({ photo: x.photo, hit: anniversary(x.hit, today, y) })).filter((x) => x.hit);
  const exact = found.some((x) => x.hit.away === 0);
  return found.filter((x) => !exact || x.hit.away === 0).map(({ photo, hit }) => ({ photo, line: lineOf(exact, hit.years) }));
}
/** An wie vielen der nächsten 365 Tage gibt es ein passendes Foto? */
export function memoryDays(photos, zone, now = new Date()) {
  const [y, m, d] = parts(wallNow(zone, now).date);
  const start = Date.UTC(y, m - 1, d);
  const taken = photos.map((p) => takenDay(p, zone)).filter(Boolean);
  const hit = new Set();
  for (const day of taken) {
    for (const at of [y - 1, y, y + 1, y + 2]) {
      if (at <= day[0]) continue;
      const n = Math.round((utc(at, day[1], day[2]) - start) / DAY);
      for (let i = Math.max(0, n - NEAR); i <= Math.min(364, n + NEAR); i++) hit.add(i);
    }
  }
  return hit.size;
}
