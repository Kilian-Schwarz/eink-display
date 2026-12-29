// Geheime Werte bleiben zu Hause. Unterwegs steht an ihrer Stelle eine Marke, die der Rahmen beim Speichern zurücktauscht.
// Eine Marke gilt nur in ihrem Feld desselben Elements. Sie wird nie angezeigt und nie in eine Kopie übernommen.
import { t } from './sprache.js';
const MARK = /^eink-marke-[0-9a-f]{72}$/;
export const isMark = (v) => typeof v === 'string' && MARK.test(v);
export const AT_HOME = t('Entered at home');

/** Kommt irgendwo darin eine Marke vor? */
export const hasMark = (v) => (v && typeof v === 'object' ? Object.values(v).some(hasMark) : isMark(v));

const PLACE = ['latitude', 'longitude'];
const drop = (v) => {
  if (Array.isArray(v)) return v.map(drop);
  if (!v || typeof v !== 'object') return isMark(v) ? '' : v;
  const place = PLACE.some((k) => isMark(v[k]));
  // Ohne Koordinaten hilft auch der Ortsname nicht; „Noch kein Ort“ ist dann ehrlich.
  return Object.fromEntries(Object.entries(v).filter(([k]) => !place || ![...PLACE, 'locationName', 'usePlace'].includes(k)).map(([k, x]) => [k, drop(x)]));
};
/** Kopien ohne geheime Werte: { elements, emptied } mit der Zahl der Elemente, denen jetzt etwas fehlt. */
export function withoutMarks(elements) {
  let emptied = 0;
  return { elements: elements.map((el) => { if (!hasMark(el.properties)) return el; emptied += 1; return { ...el, properties: drop(el.properties) }; }), get emptied() { return emptied; } };
}
export const EMPTIED = t('Calendar, place and Home Assistant are empty in the copy. Enter them again there or make the copy at home.');
/**
 * Die Seite wurde woanders geändert, alte Marken gelten nicht mehr: Jede wird durch die jetzige an derselben Stelle ersetzt,
 * sonst geleert. { elements, lost } nennt die Zahl der geleerten Stellen. keep: Was fehlt, behält die alte Marke, das Speichern fragt dann nach.
 */
export function renewMarks(elements, fresh, { keep = false } = {}) {
  let lost = 0;
  const swap = (mine, now) => {
    if (isMark(mine)) { if (isMark(now)) return now; lost += 1; return keep ? mine : ''; }
    if (Array.isArray(mine)) return mine.map((x, i) => swap(x, Array.isArray(now) ? now[i] : undefined));
    if (mine && typeof mine === 'object') return Object.fromEntries(Object.entries(mine).map(([k, x]) => [k, swap(x, now?.[k])]));
    return mine;
  };
  const list = elements.map((el) => ({ ...el, properties: swap(el.properties, fresh.find((x) => x.id === el.id && x.type === el.type)?.properties) }));
  return { elements: list, lost };
}
