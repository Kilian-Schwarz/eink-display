// Von wo läuft die Oberfläche? Zu Hause kommt sie vom Rahmen selbst, unterwegs vom Portal unter /r/<Rahmen>/.
// Unterwegs legt portal/rahmen.js Person, Rolle und Namen ab, bevor es die übrigen Teile lädt.
const [, frame = ''] = /^\/r\/([0-9a-z]+)(?:\/|$)/.exec(globalThis.location?.pathname ?? '') || [];
export const far = { frame, base: frame && `/r/${frame}`, person: '', role: '', name: '' };
export const remote = !!frame;
/** Name im Browserspeicher. Unterwegs je Rahmen und Person getrennt, zu Hause unverändert. */
export const key = (name) => (remote ? `${name}@${far.frame}@${far.person}` : name);
/** Was von unterwegs geht, gleich mit eink-tunnel/src/routen.rs; ein Test vergleicht beide. Alles andere geht nur zu Hause. */
const FAR = {
  ansehen: [
    'GET /api/status', 'GET /api/panel', 'GET /api/leben', 'GET /api/shown.png', 'GET /api/thumbs', 'GET /api/thumbs/image',
    'GET /api/photos', 'GET /api/media/images/thumb/{f}', 'GET /api/photos/{f}/panel.png', 'GET /image/{f}', 'GET /api/albums',
    'GET /api/trash', 'GET /api/designs', 'GET /api/page-folders', 'GET /api/plan', 'GET /api/plan/timeline',
  ],
  aendern: [
    'POST /api/photos', 'PATCH /api/photos/{f}', 'POST /api/photos/bulk', 'POST /api/trash/{f}/restore', 'POST /api/albums',
    'PATCH /api/albums/{id}', 'POST /api/show_now', 'DELETE /api/show_now', 'PUT /api/plan',
  ],
};
/** Darf hier geändert werden? Gäste sehen nur an. */
export const mayChange = () => !remote || far.role === 'besitzer' || far.role === 'mitglied';
/** Geht das hier und mit dieser Rolle? Der Weg steht wie in der Routenliste: can('PUT /api/plan'). Was nicht geht, wird weggelassen. */
export const can = (way) => !remote || FAR.ansehen.includes(way) || (mayChange() && FAR.aendern.includes(way));
/** Setzt den Rahmen vor eine Adresse, die sonst am Rahmen selbst liegt. */
export const at = (path) => (remote && /^\/(api|image)\//.test(path) ? far.base + path : path);
/** Zustände unterwegs, vor dem Start und im Betrieb gleich: [Titel, was los ist und was man tun kann, noch einmal versuchen?, Weg zu allen Rahmen?, Impressum?] */
export const STATES = {
  offline: ['Der Rahmen ist gerade nicht erreichbar', 'Prüfe zu Hause Strom und WLAN. Was du siehst, kann veraltet sein. Deine Eingaben bleiben stehen.', true, true],
  zu_langsam: ['Der Rahmen antwortet gerade nicht', 'Vielleicht ist er beschäftigt oder die Leitung langsam. Versuche es gleich noch einmal, deine Eingaben bleiben stehen.', true],
  zu_alt: ['Dieser Rahmen braucht ein Update', 'Öffne ihn zu Hause in seinem WLAN und starte das Update unter „Gerät“. Danach geht hier wieder alles.', true, true],
  pause: ['Der Zugang von unterwegs macht gerade Pause', 'Zu Hause läuft alles weiter. Versuche es später noch einmal.', true],
  gesperrt: ['Dieser Zugang ist gesperrt', 'Zu Hause funktioniert dein Rahmen weiter. Wende dich an den Betreiber, die Adresse steht im Impressum.', true, true, true],
  wartet: ['Dein Zugang wird noch freigeschaltet', 'Zu Hause funktioniert dein Rahmen schon ganz. Sieh später noch einmal nach.', true, true],
  // Entfernt, getrennt oder gesperrt gemeldet, während die Seite offen war.
  unbekannt: ['Du hast hier keinen Zugang mehr', 'Der Rahmen oder dein Zugang wurde entfernt. Frag die Person, die den Zugang verwaltet.', true, true],
  kennt_dich_nicht: ['Dieses Gerät kennt der Rahmen noch nicht', 'Öffne auf deinem bisherigen Handy unter Konto „Weiteres Handy verbinden“, oder tippe zu Hause am Rahmen auf „Von unterwegs nutzen“.', true, true],
};
