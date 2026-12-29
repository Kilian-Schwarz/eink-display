// Start page, asked once: may the frame report counts and errors? Never during setup, only after the place is set.
import { h } from './dom.js';
import { api } from './api.js';
import { button } from './ui.js';
import { t } from './sprache.js';

/** Either answer is saved on the frame, so nobody is asked again. */
export function reportsCard({ signal }) {
  const answer = async (yes) => { await api.patch('/api/prefs', { usage_reports: yes }, { signal }); el.remove(); };
  const el = h('section', { class: 'karte', aria: { labelledby: 'meldefrage-titel' } },
    h('h2', { id: 'meldefrage-titel' }, t('Would you like to help improve the frame?')),
    h('p', null, t('Then it reports once a day its version, display type and Pi model, whether updates worked, and where the program crashed. Never photos, texts, names, place or Wi-Fi.')),
    h('div', { class: 'knopfreihe' },
      button({ label: t('Yes, help'), kind: 'plain', onClick: () => answer(true) }),
      button({ label: t('No thanks'), kind: 'plain', onClick: () => answer(false) })),
    h('p', { class: 'feld__hinweis' }, t('You can change this at any time under Device, Updates.')));
  return el;
}
