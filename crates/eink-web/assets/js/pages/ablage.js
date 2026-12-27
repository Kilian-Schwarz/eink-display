// Zwischenablage für Elemente. Sie gilt in diesem Fenster und überlebt den Wechsel zu einer anderen Seite.
import { key } from '../core/basis.js';
import { duplicate, setProps } from './model.js';

const KEY = key('eink.elemente');
/** { from: Seite, elements, to? }. Mit to fügt die Zielseite beim Öffnen von selbst ein. */
export function remember(copy) { try { sessionStorage.setItem(KEY, JSON.stringify(copy)); } catch { /* voll oder gesperrt: dann gibt es nur kein Einfügen */ } }
export function held() { try { const c = JSON.parse(sessionStorage.getItem(KEY)); return c?.elements?.length ? c : null; } catch { return null; } }
/** Holt, was für diese Seite bestimmt ist, genau einmal. */
export function takeFor(id) { const c = held(); if (c?.to !== id) return null; remember({ from: c.from, elements: c.elements }); return c; }

/** Fügt Kopien ein: auf derselben Seite leicht versetzt, auf einer anderen an derselben Stelle. Liefert { elements, ids } wie duplicate. */
export function insert(elements, copied, makeId, { otherPage = false } = {}) {
  const real = new Set(elements); const marked = copied.filter((el) => !el.properties?.qrOf).map((el, i) => ({ ...el, id: `ablage-${i}` }));
  const r = duplicate([...elements, ...marked], marked.map((el) => el.id), makeId);
  const slots = new Set(elements.map((el) => el.properties?.slot).filter(Boolean));
  const list = r.elements.filter((el) => real.has(el) || r.ids.includes(el.id)).map((el) => {
    if (real.has(el) || !otherPage) return el;
    const { slot } = el.properties || {};
    // Gleichnamige Felder würden sonst gemeinsam ausgefüllt; Felder des Baukastens gehören zu dessen Aufteilung.
    const free = slot && (slots.has(slot) || slot.startsWith('feld-')) ? setProps(el, { slot: undefined }) : el;
    return { ...free, x: el.x - 20, y: el.y - 20 };
  });
  return { elements: list, ids: r.ids };
}
