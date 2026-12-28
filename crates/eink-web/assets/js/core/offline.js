// Rahmen mit eigenem Hotspot: kein Internet. Ein Satz statt Fehlermeldungen, dazu die Uhrzeit vom Handy.
import { h } from './dom.js';
import { api } from './api.js';
import { t } from './sprache.js';
import { frame, onStatus, refreshStatus } from './status.js';

/** Der Rahmen läuft nur mit eigenem Hotspot. Vor dem ersten Status: nein. */
export const isOffline = () => !!frame.status?.offline;

/** Erklärt, was ohne Internet fehlt, mit dem Weg zum Ändern. */
export const offlineNote = (what) => h('p', null, `${what} `, t('This needs the internet, and your frame is running on its own hotspot right now.'), ' ', h('a', { href: '#geraet/wlan' }, t('View Wi-Fi and hotspot')));

const DRIFT_MS = 60000;
const PAUSE_MS = 60000;
let tried = 0;

/** Kennt der Rahmen die Uhrzeit nicht oder geht er ohne Internet falsch, bekommt er die des Handys. */
export function lendClock() {
  onStatus((status) => {
    const clock = status?.clock;
    if (!clock) return;
    const off = Math.abs(Date.now() - Date.parse(clock.time));
    if (clock.synced && !(status.offline && off > DRIFT_MS)) return;
    if (Date.now() - tried < PAUSE_MS && tried) return;
    tried = Date.now();
    let zone = '';
    try { zone = Intl.DateTimeFormat().resolvedOptions().timeZone || ''; } catch { /* dann ohne */ }
    // Misslingt es, bleibt der Hinweis unter „Zustand“ stehen, der nächste Status versucht es wieder.
    api.post('/api/clock', { now_ms: Date.now(), zone }, { session: false }).then(() => refreshStatus()).catch(() => {});
  });
}

/** Nach der ersten Anmeldung im eigenen Betrieb einmal die Zugangskarte anbieten: Später, ohne Passwort, geht das nicht mehr. */
export function offerCard() {
  const KEY = 'zugangskarte';
  const seen = () => { try { return localStorage.getItem(KEY); } catch { return '1'; } };
  let asked = false;
  onStatus(async (status) => {
    if (!status?.offline || asked || seen()) return;
    asked = true;
    try {
      const { own, trial_s: trial, config } = await api.get('/api/device/hotspot');
      if (!own || trial != null) { asked = false; return; }
      const { openAccessCard } = await import('../device/zugangskarte.js');
      const card = openAccessCard(config, { title: t('Your frame now runs on its own hotspot'), intro: t('Print this card and put it behind the frame. If you forget the password later, it tells you how to get back in. You can also find it under “Settings”.') });
      // Erst nach dem Schließen: Wer die Seite neu lädt, sieht das Angebot noch einmal.
      card.result.then(() => { try { localStorage.setItem(KEY, '1'); } catch { /* egal */ } });
    } catch { /* unter „Gerät“ steht sie weiter */ }
  });
}
