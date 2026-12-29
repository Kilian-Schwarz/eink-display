// Speichern, ohne etwas zu verlieren: wenn eine Antwort ausblieb oder während des Speicherns weitergetippt wird.
import { isMark } from '../core/marken.js';

const place = ({ x, y, width, height, type }) => [x, y, width, height, type];
/** Gleicher Wert; die Reihenfolge der Schlüssel zählt nicht. Marken sind jedes Mal andere. hidden: Eine Marke steht auch für das, was gerade eingetragen wurde. */
function match(a, b, hidden) {
  if (a === b) return true;
  if (isMark(a) || isMark(b)) return (isMark(a) && isMark(b)) || (hidden && ![a, b].some((v) => v === undefined || v === null || v === ''));
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(a) !== Array.isArray(b)) return false;
  return [...new Set([...Object.keys(a), ...Object.keys(b)])].every((k) => match(a[k], b[k], hidden));
}
/** Steht auf beiden Seiten dasselbe? Name, Fläche und Elemente; was der Rahmen sonst ergänzt, zählt nicht. */
export const alike = (a, b, { hidden = false } = {}) => (a?.name || '').trim() === (b?.name || '').trim() && match(a?.canvas, b?.canvas, hidden) && a?.elements?.length === b?.elements?.length
  && a.elements.every((el, i) => { const other = b.elements[i]; return el.id === other.id && match(place(el), place(other)) && (el.visible !== false) === (other.visible !== false) && match(el.properties || {}, other.properties || {}, hidden); });

/**
 * Speichert, bis nichts mehr offen ist. draft.save() schickt den Stand beim Antippen; was währenddessen getippt wird, bliebe sonst liegen,
 * und auf dem Display stünde der alte Text. false: abgebrochen. Wirft bei einem Fehler.
 */
export async function settle(draft) {
  while (draft.dirty || draft.saving) if (!(await draft.save())) { if (draft.error) throw draft.error; return false; }
  return true;
}

/**
 * Anlegen, dessen Antwort verloren gehen kann: Der nächste Versuch sieht erst nach, ob es schon da ist. list() liefert alle Einträge { id, … },
 * known ein Promise auf die Kennungen von vorher oder null. Aufruf: (make, same), same(eintrag) erkennt das Angelegte.
 */
export function once(list, known) {
  let unsure = false;
  return async (make, same) => {
    const before = unsure && await known;
    const there = before && (await list()).find((x) => !before.includes(x.id) && same(x));
    if (there) { unsure = false; return there; }
    try { const made = await make(); unsure = false; return made; } catch (error) { if (error.uncertain) unsure = true; throw error; }
  };
}
