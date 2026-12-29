// Rückweg: aus einer Auswahl heraus eine neue Seite anlegen und danach genau dorthin zurück.
// Liegt im Tab-Speicher, damit auch ein Neuladen unterwegs nichts verliert.
import { key } from './basis.js';
import { parse } from './router.js';

const KEY = key('rueckweg');
const read = () => { try { return JSON.parse(sessionStorage.getItem(KEY) || 'null'); } catch { return null; } };
const write = (value) => { try { if (value) sessionStorage.setItem(KEY, JSON.stringify(value)); else sessionStorage.removeItem(KEY); } catch { /* gesperrt: dann ohne Rückweg */ } };

/** slot: wofür ausgesucht wird; label: Text des Knopfs; known: Seiten, die es schon gibt. */
export const begin = ({ slot, label, known, hash = location.hash }) => write({ slot, label, known, hash });
/** Offener Rückweg. id: nur, wenn diese Seite unterwegs neu entstanden ist. */
export function pending(id) {
  const way = read();
  return way && !way.made && (id === undefined || !way.known.includes(id)) ? way : null;
}
/** made: { show, playlist } wie aus der Auswahl. Liefert die Adresse, zu der es zurückgeht. */
export function finish(made) { const way = read(); write({ ...way, made }); return way.hash; }
/** Holt das Neue genau einmal ab. Wer ohne zurückkommt, beendet den Rückweg damit. */
export function take(slot) {
  const way = read();
  if (way?.slot !== slot) return null;
  write(null);
  return way.made || null;
}
export const cancel = () => write(null);
/**
 * Bei jedem Wechsel, vor dem Aufbau der Ansicht. Wer die Seiten oder das Anlegen verlässt, hat es sich anders überlegt:
 * Sonst böte eine viel später angelegte Seite noch den alten Weg an. Ein fertiger Rückweg gilt nur für sein Ziel.
 */
export function visit(route) {
  const way = read();
  if (!way) return;
  const list = !route.path.length || route.path[0] === 'ordner';
  if (way.made ? route.full !== parse(way.hash).full : route.area !== 'seiten' || list) write(null);
}
