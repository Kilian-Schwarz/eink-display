// Von wo läuft die Oberfläche? Zu Hause kommt sie vom Rahmen selbst, unterwegs vom Portal unter /r/<Rahmen>/.
// Unterwegs legt portal/rahmen.js Person, Rolle und Namen ab, bevor es die übrigen Teile lädt.
import { t } from './sprache.js';
const [, frame = ''] = /^\/r\/([0-9a-z]+)(?:\/|$)/.exec(globalThis.location?.pathname ?? '') || [];
export const far = { frame, base: frame && `/r/${frame}`, person: '', role: '', name: '', wege: 1, direkt: false };
export const remote = !!frame;
/** Name im Browserspeicher. Unterwegs je Rahmen und Person getrennt, zu Hause unverändert. */
export const key = (name) => (remote ? `${name}@${far.frame}@${far.person}` : name);
/** Was von unterwegs geht, gleich mit eink-tunnel/src/routen.rs; ein Test vergleicht beide. Alles andere geht nur zu Hause. */
const FAR = {
  ansehen: [
    'GET /api/status', 'GET /api/panel', 'GET /api/leben', 'GET /api/shown.png', 'GET /api/thumbs', 'GET /api/thumbs/image',
    'GET /api/photos', 'GET /api/media/images/thumb/{f}', 'GET /api/photos/{f}/panel.png', 'GET /image/{f}', 'GET /api/albums',
    'GET /api/trash', 'GET /api/designs', 'GET /api/page-folders', 'GET /api/plan', 'GET /api/plan/timeline',
    'GET /api/prefs',
  ],
  aendern: [
    'POST /api/photos', 'PATCH /api/photos/{f}', 'POST /api/photos/bulk', 'POST /api/trash/{f}/restore', 'POST /api/albums',
    'PATCH /api/albums/{id}', 'POST /api/show_now', 'DELETE /api/show_now', 'PUT /api/plan',
    'PATCH /api/prefs',
    'GET /settings',
    'POST /update_settings',
    'POST /api/designs',
    'GET /api/designs/{id}',
    'PUT /api/designs/{id}',
    'PATCH /api/designs/{id}',
    'DELETE /api/designs/{id}',
    'POST /api/designs/{id}/duplicate',
    'GET /api/designs/{id}/history',
    'GET /api/designs/{id}/history/{ts}',
    'POST /api/designs/{id}/history/{ts}/restore',
    'GET /api/gone-designs',
    'POST /api/gone-designs/{id}/restore',
    'GET /api/templates',
    'POST /api/templates',
    'GET /api/templates/{id}',
    'PATCH /api/templates/{id}',
    'DELETE /api/templates/{id}',
    'POST /api/templates/{id}/duplicate',
    'GET /api/gone-templates',
    'POST /api/gone-templates/{id}/restore',
    'POST /api/page-folders',
    'POST /api/page-folders/move',
    'PATCH /api/page-folders/{id}',
    'DELETE /api/page-folders/{id}',
    'POST /api/render',
    'POST /api/widget_content',
    'GET /api/widget_layouts/{type}',
    'GET /location_search',
    'GET /api/plan/history',
    'GET /api/plan/history/{ts}',
    'GET /api/photos/{f}/history',
    'DELETE /api/albums/{id}',
    'GET /api/media/images',
    'GET /api/media/fonts',
    'GET /api/device/energy',
    'PATCH /api/device/energy',
    'GET /api/device/storage',
    'GET /api/device/update',
    'POST /api/media/images/upload',
    'POST /api/pickups',
    'POST /api/trigger_refresh',
    'POST /api/clock/seconds',
    'DELETE /api/clock/seconds',
    'GET /api/frames',
    'POST /api/frames/{id}/mirror',
    'GET /api/frames/{id}/shelf/{what}',
    'GET /api/frames/{id}/shelf/{what}/images',
    'POST /api/frames/{id}/take',
    'GET /api/frames/take',
    'DELETE /api/frames/take',
    'POST /api/frames/take/resume',
    'POST /api/frames/take/undo',
    'GET /api/malen',
    'POST /api/malen',
  ],
  besitzer: [
    'POST /api/device/update/check',
    'POST /api/device/update/install',
    'POST /api/device/restart',
  ],
};
/** So viele Wege am Ende jeder Liste fehlen einem Rahmen mit Stand 1, 2, 3 und 4 (far.wege). */
const NEU = { ansehen: [1, 0, 0, 0], aendern: [56, 11, 9, 2], besitzer: [3, 0, 0, 0] };
const kennt = (teil, way) => FAR[teil].slice(0, FAR[teil].length - (NEU[teil][far.wege - 1] || 0)).includes(way);
/** Darf hier geändert werden? Gäste sehen nur an. */
export const mayChange = () => !remote || far.role === 'besitzer' || far.role === 'mitglied';
/** Geht das hier und mit dieser Rolle? Der Weg steht wie in der Routenliste: can('PUT /api/plan'). Was nicht geht, wird weggelassen. */
export const can = (way) => !remote || kennt('ansehen', way) || (mayChange() && kennt('aendern', way)) || (far.role === 'besitzer' && kennt('besitzer', way));
/** Setzt den Rahmen vor eine Adresse, die sonst am Rahmen selbst liegt. */
export const at = (path) => (remote && /^\/((api|image)\/|(settings|update_settings|location_search)(\?|$))/.test(path) ? far.base + path : path);
/** Zustände unterwegs, vor dem Start und im Betrieb gleich: [Titel, was los ist und was man tun kann, noch einmal versuchen?, Weg zu allen Rahmen?, Impressum?] */
export const STATES = {
  anmelden: [t('Please sign in again'), t('You have been away for a while. After this you carry on where you left off.')],
  offline: [t('The frame cannot be reached right now'), t('Check power and Wi-Fi at home. What you see may be out of date. Your entries stay here.'), true, true],
  zu_langsam: [t('The frame is not answering right now'), t('It may be busy or the connection slow. Try again in a moment, your entries stay here.'), true],
  zu_alt: [t('This frame needs an update'), t('Open it at home on its Wi-Fi and start the update under “Settings”. After that everything works here again.'), true, true],
  pause: [t('Access away from home is paused right now'), t('At home everything keeps running. Try again later.'), true],
  gesperrt: [t('This access is blocked'), t('Your frame still works at home. Contact the service operator, the address is in the legal notice.'), true, true, true],
  wartet: [t('Your access is still waiting for approval'), t('At home your frame already works fully. Check back later.'), true, true],
  // Entfernt, getrennt oder gesperrt gemeldet, während die Seite offen war.
  unbekannt: [t('You no longer have access here'), t('The frame or your access was removed. Ask the person who manages access.'), true, true],
  kennt_dich_nicht: [t('The frame does not know this device yet'), t('On your previous phone, open “Connect another phone” under Account, or tap “Use away from home” on the frame at home.'), true, true],
};
