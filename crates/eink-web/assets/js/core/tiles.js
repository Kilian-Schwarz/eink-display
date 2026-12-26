// Kachelraster für Fotos, Seiten, Alben und Vorlagen, mit Mehrfachauswahl.
import { h, icon } from './dom.js';
import { button } from './ui.js';

/**
 * const grid = tileGrid({
 *   label: 'Fotos',
 *   tile: (item) => ({ id, title, meta, src, alt, node, badges: [{ label, icon }], muted }),
 *   onOpen: (item) => …  oder  href: (item) => '#fotos/…',
 *   actions: (ids) => [knopf],     // Leiste, sobald etwas ausgewählt ist; schaltet die Auswahl ein
 *   shape: 'quer' | 'quadrat' });
 * grid.update(items);  grid.extend(items) beim Nachladen;  grid.selection (Set);  grid.clearSelection();  grid.focusItem(id)
 * src ist eine Bildadresse, node ein eigenes Element (z. B. panelView in mode 'thumb').
 */
export function tileGrid({ label, tile, onOpen, href, actions, shape = 'quer' }) {
  const list = h('ul', { class: `kacheln kacheln--${shape}`, aria: { label } });
  const bar = h('div', { class: 'auswahlleiste', role: 'region', aria: { label: 'Auswahl' }, hidden: true });
  const el = h('div', { class: 'kachel-block' }, list, bar);
  const cells = new Map();
  let items = [];
  el.selection = new Set();
  const showSelection = () => {
    for (const [id, cell] of cells) { const on = el.selection.has(id); cell.classList.toggle('kachel--gewaehlt', on); const box = cell.querySelector('input'); if (box) box.checked = on; }
    const n = el.selection.size;
    el.classList.toggle('kachel-block--auswahl', n > 0);
    bar.hidden = n === 0;
    if (n) bar.replaceChildren(h('strong', { role: 'status' }, `${n} ausgewählt`), button({ label: n < items.length ? 'Alle auswählen' : 'Auswahl aufheben', kind: 'quiet', small: true, onClick: () => { el.selection = n < items.length ? new Set(cells.keys()) : new Set(); showSelection(); } }), button({ label: 'Fertig', kind: 'quiet', small: true, onClick: () => el.clearSelection() }), h('div', { class: 'auswahlleiste__knoepfe' }, actions([...el.selection])));
  };
  const pick = (id, on) => { if (on) el.selection.add(id); else el.selection.delete(id); showSelection(); };
  const make = (item) => {
    const t = tile(item);
    const picture = t.node || (t.src ? h('img', { src: t.src, alt: t.alt || '', loading: 'lazy', decoding: 'async', on: { error: (e) => e.target.replaceWith(h('span', { class: 'kachel__fehlt' }, icon('image'), 'Kein Bild')) } }) : h('span', { class: 'kachel__fehlt' }, icon('image')));
    const target = href?.(item);
    // Während der Auswahl wählt ein Tippen auf das Bild aus, statt zu öffnen.
    const click = (e) => { if (el.selection.size) { e.preventDefault(); pick(t.id, !el.selection.has(t.id)); } else if (!target) onOpen?.(item); };
    return [t.id, h('li', { class: `kachel${t.muted ? ' kachel--blass' : ''}`, data: { id: t.id } },
      h(target ? 'a' : 'button', { class: 'kachel__knopf', href: target, type: target ? undefined : 'button', on: { click } },
        h('span', { class: 'kachel__bild' }, picture),
        h('span', { class: 'kachel__titel' }, t.title),
        t.meta && h('span', { class: 'kachel__zusatz' }, t.meta),
        t.badges?.length ? h('span', { class: 'kachel__marken' }, t.badges.map((b) => h('span', { class: 'marke' }, b.icon && icon(b.icon, { size: 16 }), b.label))) : null),
      actions && h('label', { class: 'kachel__wahl' }, h('input', { type: 'checkbox', aria: { label: `${t.title} auswählen` }, on: { change: (e) => pick(t.id, e.target.checked) } }), h('span', { aria: { hidden: 'true' } }, icon('check', { size: 18 }))))];
  };
  el.update = (next) => {
    items = next;
    cells.clear();
    for (const item of next) { const [id, cell] = make(item); cells.set(id, cell); }
    list.replaceChildren(...cells.values());
    el.selection = new Set([...el.selection].filter((id) => cells.has(id)));
    showSelection();
  };
  /** Wie update, hängt aber nur Neues an: Vorhandene Kacheln, Fokus und Rollstand bleiben. */
  el.extend = (next) => {
    items = next;
    for (const item of next.slice(cells.size)) { const [id, cell] = make(item); if (!cells.has(id)) { cells.set(id, cell); list.append(cell); } }
    showSelection();
  };
  el.clearSelection = () => { el.selection.clear(); showSelection(); list.querySelector('.kachel__knopf')?.focus({ preventScroll: true }); };
  /** Springt zur Kachel und hebt sie kurz hervor, z. B. nach dem Anlegen. */
  el.focusItem = (id) => { const cell = cells.get(id); if (!cell) return; cell.scrollIntoView({ block: 'center' }); cell.querySelector('.kachel__knopf').focus({ preventScroll: true }); cell.classList.add('kachel--neu'); };
  return el;
}
