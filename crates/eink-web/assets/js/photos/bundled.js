// Offer to add the pictures that ship with the frame, or to bring back deleted ones.
import { h } from '../core/dom.js';
import { button } from '../core/ui.js';

export const offers = ({ albumId, onlyHidden, missing, allowed }) => !albumId && !onlyHidden && allowed && missing > 0;

export function bundledOffer({ add, ...state }) {
  if (!offers(state)) return null;
  return h('div', { class: 'stapel' },
    h('p', null, 'Zum Rahmen gehören 16 gezeichnete Landschaften.'),
    h('div', null, button({ label: 'Mitgelieferte Bilder hinzufügen', icon: 'images', small: true, busy: 'Einen Moment', onClick: add })));
}
