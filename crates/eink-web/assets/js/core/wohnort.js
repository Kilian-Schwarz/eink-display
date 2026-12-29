// Startseite, einmalig: „Wo steht dein Rahmen?“. Die Einrichtung läuft ohne Internet, darum fragt erst sie nach dem Ort.
import { fill, h } from './dom.js';
import { api, errorText, isAborted } from './api.js';
import { button, notice, skeleton } from './ui.js';
import { t } from './sprache.js';

const KEY = 'eink-gelesen-wohnort';
export const skipped = () => { try { return !!localStorage.getItem(KEY); } catch { return false; } };
const skip = () => { try { localStorage.setItem(KEY, '1'); } catch { /* dann fragt sie beim nächsten Mal wieder */ } };

const ZONES = { de: 'Europe/Berlin', at: 'Europe/Vienna', ch: 'Europe/Zurich', li: 'Europe/Vaduz', lu: 'Europe/Luxembourg', gb: 'Europe/London', ie: 'Europe/Dublin', nl: 'Europe/Amsterdam', be: 'Europe/Brussels', fr: 'Europe/Paris', it: 'Europe/Rome', dk: 'Europe/Copenhagen', pl: 'Europe/Warsaw', cz: 'Europe/Prague', se: 'Europe/Stockholm', no: 'Europe/Oslo', tr: 'Europe/Istanbul', gr: 'Europe/Athens' };
/** Was zum Treffer der Ortssuche gespeichert wird. Länder mit mehreren Zeitzonen nehmen die des Handys, es liegt meist daneben. */
export function placePatch(place, hit, here = Intl.DateTimeFormat().resolvedOptions().timeZone) {
  const country = hit.country_code || '';
  const zone = ZONES[country] || (country && here);
  return { place, ...zone && { timezone: zone }, holiday_state: /^DE-([A-Z]{2})$/.exec(hit.state_code || '')?.[1] || '' };
}

/** done(meldung) läuft nach dem Speichern, ohne Meldung nach „Später“. */
export function placeCard({ signal, done }) {
  const search = h('div', null, skeleton('zeilen', 1));
  const failed = h('div', { role: 'status' });
  const el = h('section', { class: 'karte wohnort', aria: { labelledby: 'wohnort-titel' } },
    h('h2', { id: 'wohnort-titel' }, t('Where is your frame?')),
    h('p', null, t('Then it shows your weather.')),
    search,
    failed,
    h('div', null, button({ label: t('Later'), kind: 'quiet', onClick: () => { skip(); done(); } })));
  import('../pages/choose.js').then(({ placeSearch }) => {
    let saving = false;
    search.replaceChildren(placeSearch({ signal, onPick: async (place, hit) => {
      if (saving) return;
      saving = true;
      fill(failed);
      try {
        await api.patch('/api/prefs', placePatch(place, hit), { signal });
        skip();
        done(notice({ kind: 'success', title: t('Saved: {place}', { place: place.name }) }));
      } catch (error) {
        if (!isAborted(error)) fill(failed, notice({ kind: 'error', title: t('Not saved'), text: errorText(error) }));
      } finally { saving = false; }
    } }));
  }).catch(() => el.remove());
  return Object.assign(el, { first: true });
}
