// Kachelraster für Fotos, Seiten, Alben und Vorlagen, mit Mehrfachauswahl.
import { h, icon } from './dom.js';
import { button } from './ui.js';
import { t } from './sprache.js';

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
  const bar = h('div', { class: 'auswahlleiste', role: 'region', aria: { label: t('Selection') }, hidden: true });
  const el = h('div', { class: 'kachel-block' }, list, bar);
  const cells = new Map();
  let items = [];
  el.selection = new Set();
  const showSelection = () => {
    for (const [id, cell] of cells) { const on = el.selection.has(id); cell.classList.toggle('kachel--gewaehlt', on); const box = cell.querySelector('input'); if (box) box.checked = on; }
    const n = el.selection.size;
    el.classList.toggle('kachel-block--auswahl', n > 0);
    bar.hidden = n === 0;
    if (n) bar.replaceChildren(h('strong', { role: 'status' }, t('{n} selected', { n })), button({ label: n < items.length ? t('Select all') : t('Clear selection'), kind: 'quiet', small: true, onClick: () => { el.selection = n < items.length ? new Set(cells.keys()) : new Set(); showSelection(); } }), button({ label: t('Done'), kind: 'quiet', small: true, onClick: () => el.clearSelection() }), h('div', { class: 'auswahlleiste__knoepfe' }, actions([...el.selection])));
    if (n) el.style.setProperty('--leiste', `${bar.offsetHeight}px`);
  };
  /** Was gerade angetippt wurde, darf nicht unter der Leiste verschwinden. */
  const clear = (id) => {
    const low = cells.get(id).getBoundingClientRect().bottom - (innerHeight - parseFloat(getComputedStyle(bar).bottom) - bar.offsetHeight - 8);
    if (low > 0) scrollBy({ top: low, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth' });
  };
  const pick = (id, on) => {
    const before = el.selection.size;
    if (on) el.selection.add(id); else el.selection.delete(id);
    showSelection();
    if (!before && on) clear(id);
  };
  const make = (item) => {
    const view = tile(item);
    const picture = view.node || (view.src ? h('img', { src: view.src, alt: view.alt || '', loading: 'lazy', decoding: 'async', on: { error: (e) => e.target.replaceWith(h('span', { class: 'kachel__fehlt' }, icon('image'), t('No picture'))) } }) : h('span', { class: 'kachel__fehlt' }, icon('image')));
    const target = href?.(item);
    // Während der Auswahl wählt ein Tippen auf das Bild aus, statt zu öffnen.
    const click = (e) => { if (el.selection.size) { e.preventDefault(); pick(view.id, !el.selection.has(view.id)); } else if (!target) onOpen?.(item); };
    return [view.id, h('li', { class: `kachel${view.muted ? ' kachel--blass' : ''}`, data: { id: view.id } },
      h(target ? 'a' : 'button', { class: 'kachel__knopf', href: target, type: target ? undefined : 'button', on: { click } },
        h('span', { class: 'kachel__bild' }, picture),
        h('span', { class: 'kachel__titel' }, view.title),
        view.meta && h('span', { class: 'kachel__zusatz' }, view.meta),
        view.badges?.length ? h('span', { class: 'kachel__marken' }, view.badges.map((b) => h('span', { class: 'marke' }, b.icon && icon(b.icon, { size: 16 }), b.label))) : null),
      actions && h('label', { class: 'kachel__wahl' }, h('input', { type: 'checkbox', aria: { label: t('Select {title}', { title: view.title }) }, on: { change: (e) => pick(view.id, e.target.checked) } }), h('span', { aria: { hidden: 'true' } }, icon('check', { size: 18 }))))];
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
