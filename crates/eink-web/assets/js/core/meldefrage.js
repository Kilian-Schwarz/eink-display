// Start page: the frame reports counts and errors unless someone switches it off. The hint stays until one of its buttons is used.
import { h } from './dom.js';
import { api } from './api.js';
import { button } from './ui.js';
import { t } from './sprache.js';

/** Only where nobody decided or closed the hint, and only with an update service. */
export const reportsHint = (prefs, update) => prefs.usage_reports == null && !prefs.usage_notice_seen && !!update?.enabled && !!update.service;

/** What the switch saves: off is off. Back on before saving is what it was, only after a saved “off” it is a yes. */
export const reportsValue = (saved, on) => (!on ? false : saved === false ? true : saved ?? null);

/** “Got it” is no consent: it only closes the hint. */
export function reportsCard({ service, signal }) {
  const save = async (change) => { await api.patch('/api/prefs', change, { signal }); el.done = true; el.remove(); };
  const el = h('section', { class: 'karte', aria: { labelledby: 'meldefrage-titel' } },
    h('h2', { id: 'meldefrage-titel' }, t('The frame sends diagnostics')),
    h('p', null, t('Once a day it tells {service} its version, display type and Pi model, whether updates worked, and where the program crashed. Never photos, texts, names, place or Wi-Fi.', { service })),
    h('div', { class: 'knopfreihe' },
      button({ label: t('Turn off'), kind: 'plain', onClick: () => save({ usage_reports: false }) }),
      button({ label: t('Got it'), kind: 'plain', onClick: () => save({ usage_notice_seen: true }) })),
    h('p', { class: 'feld__hinweis' }, t('You can change this at any time under Settings, Updates.')));
  return Object.assign(el, { stays: true });
}
