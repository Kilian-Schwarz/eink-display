// Einziger Weg zum Rahmen. Jede Funktion liefert das Ergebnis oder wirft ApiError.
// Es gibt bewusst kein "ok"-Feld zum Vergessen: Wer nach await weiterläuft, hat Erfolg.

import { at, far, remote, STATES } from './basis.js';
import { check, checkError } from './shape.js';

export class ApiError extends Error {
  /**
   * kind: offline | timeout | session | rejected | conflict | server | invalid | aborted
   * uncertain: Die Änderung könnte trotzdem angekommen sein (Zeitüberschreitung beim Schreiben).
   */
  constructor(kind, message, { status = 0, code = '', data = null, uncertain = false } = {}) {
    super(message);
    this.name = 'ApiError';
    Object.assign(this, { kind, status, code, data, uncertain });
  }
}
export const isAborted = (error) => error?.kind === 'aborted' || error?.name === 'AbortError';

/** Jeder Fehler als Satz für Menschen. Unbekanntes landet zusätzlich in der Konsole. */
export function errorText(error) {
  if (error instanceof ApiError) return error.message;
  console.error(error);
  return 'Hier ist etwas schiefgegangen. Lade die Seite neu und versuche es noch einmal.';
}

/** Meldet 'change', wenn der Rahmen nicht mehr oder wieder erreichbar ist. */
export const connection = Object.assign(new EventTarget(), { lost: false, code: '' });
function setLost(lost, code = '') {
  if (connection.lost === lost && connection.code === code) return;
  Object.assign(connection, { lost, code });
  connection.dispatchEvent(new Event('change'));
}

/** Unterwegs: '' | 'verbindet' (noch keine Antwort seit dem Öffnen) | 'langsam' (eine Anfrage dauert ungewöhnlich lange). */
connection.waiting = '';
const late = new Map(); // Anfrage -> 'verbindet' | 'langsam'
let answered = false;
let calm;
function setWaiting() {
  const now = [...late.values()];
  const next = now.includes('langsam') ? 'langsam' : now.length && !answered ? 'verbindet' : '';
  clearTimeout(calm);
  if (connection.waiting === next) return;
  const apply = () => { connection.waiting = next; connection.dispatchEvent(new Event('change')); };
  // Einmal gezeigt, bleibt der Satz kurz stehen: Folgt gleich die nächste langsame Anfrage, flackert nichts.
  if (next) apply(); else calm = setTimeout(apply, 800);
}
/** Beobachtet eine Anfrage und liefert die Funktion zum Beenden; arrived: Es kam eine Antwort. */
function watch() {
  if (!remote) return () => {};
  const call = {};
  const timers = [['verbindet', 1000], ['langsam', 5000]].map(([kind, ms]) => setTimeout(() => { late.set(call, kind); setWaiting(); }, ms));
  return (arrived) => { timers.forEach(clearTimeout); answered ||= arrived; late.delete(call); setWaiting(); };
}

let renewSession = null;
let renewing = null;
/** app.js hinterlegt hier die erneute Anmeldung: async () => true, sobald angemeldet. */
export function onSessionExpired(handler) { renewSession = handler; }
function renew() {
  if (!renewSession) return Promise.resolve(false);
  renewing ||= Promise.resolve(renewSession()).finally(() => { renewing = null; });
  return renewing;
}

/** away: Die Seite kommt über die Zentrale, also nicht im WLAN des Rahmens. */
export const reach = { away: remote };
let reaching = null;
/** Einmal je Seitenladen; wirft wie api.get und fragt dann beim nächsten Mal neu. */
export function isAway() {
  if (remote) return Promise.resolve(true);
  reaching ||= api.get('/api/auth/status', { session: false }).then((s) => (reach.away = !!s?.away), (error) => { reaching = null; throw error; });
  return reaching;
}
/** Unterwegs: Sagt das Portal, dass dieser Rahmen gerade zu benutzen ist? Die Frage geht nicht bis zum Rahmen. */
export async function frameReady() {
  const response = await fetch('/api/uebersicht', { credentials: 'same-origin', cache: 'no-store', signal: AbortSignal.timeout(15000) });
  if (!response.ok) return false;
  const { pause, haushalte } = await response.json();
  // Nach einem Update kann der Rahmen mehr als beim Öffnen der Seite.
  const mine = haushalte.flatMap((x) => x.rahmen.map((r) => [x, r])).find(([, r]) => r.kennung === far.frame);
  if (mine) {
    const [home, r] = mine;
    if (r.online && (far.wege !== (r.wege ?? 1) || far.role !== home.rolle)) { Object.assign(far, { wege: r.wege ?? 1, role: home.rolle }); connection.dispatchEvent(new Event('rechte')); }
  }
  return !pause && haushalte.some((x) => x.zustand === 'frei' && x.rahmen.some((r) => r.kennung === far.frame && r.online && r.kennt_dich));
}
/** Diese Codes gibt es nur unterwegs. */
function note(data) { if (data?.code === 'offline' || data?.code === 'nur_zuhause') reach.away = true; }

/** 401 unterwegs: Nur das Portal meldet ab. Alles andere heißt, dass der Rahmen dieses Gerät nicht kennt. */
function signedOut(data) {
  if (data?.code === 'anmelden') { location.assign('/'); return new ApiError('aborted', 'Abgebrochen.'); }
  setLost(true, 'kennt_dich_nicht');
  return farFailure(403, { code: 'kennt_dich_nicht' });
}
const sessionError = () => new ApiError('session', 'Du bist nicht mehr angemeldet. Melde dich an und versuche es noch einmal.', { status: 401 });

/** Zustände des Portals, die die ganze Seite betreffen. Sie stehen oben, bis eine Anfrage wieder klappt. */
const stateOf = (data) => (remote ? (typeof data?.code === 'string' && Object.hasOwn(STATES, data.code) ? data.code : '') : (data?.code === 'offline' ? 'offline' : ''));

/** Fehlercodes des Rahmens, zu denen es mehr zu sagen gibt als der Status hergibt. */
const FRAME_SAYS = {
  bad_file: 'Diese Datei kann der Rahmen nicht lesen.',
  too_large: 'Die Datei ist zu groß.',
  no_space: 'Die Speicherkarte des Rahmens ist voll. Es hat sich nichts geändert. Platz schaffst du zu Hause unter „Gerät“.',
  busy: 'Der Rahmen ist gerade beschäftigt. Versuche es gleich noch einmal.',
  timeout: 'Die Übertragung ist stehen geblieben. Versuche es noch einmal.',
  no_seconds: 'Dieser Rahmen kann gerade keine Sekunden zeigen. Es bleibt, wie es war.',
  too_many: 'Das war sehr oft hintereinander. Warte einen Moment.',
  zu_oft: 'Das war sehr oft hintereinander. Warte einen Moment.',
  zu_viele: 'Es sind schon zu viele Einladungen offen.',
  nicht_erlaubt: 'Der Rahmen erlaubt das nicht.',
  no_time: 'Der Rahmen kennt die Uhrzeit noch nicht. Versuche es gleich noch einmal.',
  nur_zuhause: 'Das geht nur zu Hause, im WLAN des Rahmens.',
  nur_ansehen: 'Du darfst dir diesen Rahmen ansehen, aber nichts ändern.',
  nur_besitzer: 'Das kann nur, wer den Haushalt verwaltet.',
  marke_unbekannt: 'Diese Seite wurde inzwischen geändert. Lade sie neu, deine Änderungen bleiben dabei erhalten.',
  nur_oeffentlich: 'Diese Adresse geht von unterwegs nicht. Trag sie zu Hause ein, dann klappt es.',
  seite_zu_voll: 'Auf dieser Seite ist zu viel für unterwegs. Gespeichert wurde nichts, deine Änderungen bleiben hier stehen. Kürze lange Texte, nimm etwas weg oder speichere zu Hause.',
  element_doppelt: 'Etwas auf dieser Seite ist versehentlich doppelt. Gespeichert wurde nichts, deine Änderungen bleiben hier stehen. Lösche das Doppelte und füge es neu hinzu, oder speichere zu Hause.',
  zu_gross: 'Das ist zu groß, um es von unterwegs zu senden.',
  zu_schnell: 'Das war sehr oft hintereinander. Warte einen Moment.',
};
/** Unterwegs erscheint nie ein Satz, den der Rahmen geschrieben hat, nur unser eigener zu seinem Code. Unbekanntes: allgemeiner Satz zum Status. */
export function frameText(status, code) {
  if (typeof code === 'string' && Object.hasOwn(FRAME_SAYS, code)) return FRAME_SAYS[code];
  if (status === 409) return 'Das wurde inzwischen an anderer Stelle geändert. Lade die Seite neu, um den neuen Stand zu sehen.';
  if (status === 404) return 'Das gibt es nicht mehr. Vielleicht wurde es an einem anderen Gerät gelöscht.';
  if (status === 413) return FRAME_SAYS.too_large;
  if (status === 429) return FRAME_SAYS.zu_oft;
  if (status === 503) return FRAME_SAYS.busy;
  if (status >= 500) return 'Der Rahmen konnte das nicht ausführen. Versuche es noch einmal.';
  return 'Der Rahmen hat das nicht angenommen. Lade die Seite neu und versuche es noch einmal.';
}

/** Unterwegs: feste Sätze zum Code. Das Portal kennzeichnet Fehler vom Rahmen mit `rahmen` und legt dessen Code daneben. */
function farFailure(status, data, retryAfter, writing) {
  const code = typeof data?.code === 'string' ? data.code : '';
  const make = (kind, text, uncertain = false) => new ApiError(kind, text, { status, code, data, uncertain });
  switch (code) {
    case 'offline': return make('offline', writing ? 'Nicht gespeichert, der Rahmen ist gerade nicht erreichbar. Deine Änderungen bleiben hier stehen. Versuche es gleich noch einmal.' : 'Der Rahmen ist gerade nicht erreichbar.');
    case 'zu_langsam': return writing ? make('timeout', 'Der Rahmen antwortet gerade nicht. Es ist unklar, ob die Änderung angekommen ist. Lade die Seite neu und sieh nach.', true) : make('timeout', 'Der Rahmen antwortet gerade nicht. Versuche es gleich noch einmal.');
    case 'zu_alt': return make('rejected', 'Aktualisiere den Rahmen, dann geht das auch von unterwegs.');
    case 'pause': return make('server', 'Der Zugang von unterwegs macht gerade Pause. Zu Hause läuft alles weiter.');
    case 'gesperrt': return make('rejected', 'Dieser Zugang ist gesperrt. Zu Hause funktioniert dein Rahmen weiter.');
    case 'wartet': return make('rejected', 'Dein Zugang wird noch freigeschaltet. Zu Hause funktioniert dein Rahmen schon ganz.');
    case 'kennt_dich_nicht': return make('rejected', 'Dieses Gerät kennt der Rahmen noch nicht.');
    case 'nur_zuhause': return make('rejected', 'Das geht nur zu Hause, im WLAN des Rahmens.');
    case 'nur_ansehen': return make('rejected', 'Du darfst dir diesen Rahmen ansehen, aber nichts ändern.');
    case 'falsche_antwort': return make('invalid', 'Mit der Antwort des Rahmens stimmt etwas nicht. Versuche es gleich noch einmal.', writing);
    default: break;
  }
  const own = code === 'rahmen' ? data.rahmen : code;
  // Das Portal ließ es durch, der Rahmen nicht: Mehr Rechte gelten erst nach dem Ja zu Hause.
  if (code === 'rahmen' && ['nur_ansehen', 'nur_besitzer'].includes(own)) return make('rejected', 'Das darfst du, sobald zu Hause jemand zustimmt. Die Frage steht am Rahmen unter „Gerät“ bei „Von unterwegs nutzen“.');
  if (own === 'zu_oft') {
    // Die Grenze für Bildwechsel nennt der Rahmen in seinem Satz; davon kommen nur die beiden Zahlen hier an.
    if (data.grenze) return make('rejected', `Von unterwegs lässt sich das Bild höchstens ${data.grenze.mal}-mal in der Stunde wechseln. In ${data.grenze.minuten === 1 ? 'einer Minute' : `${data.grenze.minuten} Minuten`} geht es wieder. Zu Hause gibt es keine Grenze.`);
    const wait = Number(retryAfter);
    if (wait > 0 && wait <= 86400) return make('rejected', `Das war sehr oft hintereinander. In ${wait < 90 ? 'einer Minute' : `${Math.ceil(wait / 60)} Minuten`} geht es weiter.`);
  }
  return make(status === 409 ? 'conflict' : status >= 500 ? 'server' : 'rejected', frameText(status, own));
}

function failure(status, data, retryAfter, writing = false) {
  if (remote) return farFailure(status, data, retryAfter, writing);
  // Neue Endpunkte liefern "code" und eine deutsche Meldung, ältere eine englische ohne "code".
  const own = data?.code && data.message;
  const make = (kind, text) => new ApiError(kind, own || text, { status, code: data?.code || '', data });
  // Von der Zentrale: Der Rahmen ist dort gerade nicht angemeldet.
  if (data?.code === 'offline') return new ApiError('offline', data.message || 'Der Rahmen ist gerade nicht verbunden. Lade die Seite später neu.', { status, code: 'offline', data });
  if (status === 409) return make('conflict', 'Das wurde inzwischen an anderer Stelle geändert. Lade die Seite neu, um den neuen Stand zu sehen.');
  if (status === 404) return make('rejected', 'Das gibt es nicht mehr. Vielleicht wurde es an einem anderen Gerät gelöscht.');
  if (status === 413) return make('rejected', 'Die Datei ist zu groß.');
  if (status === 421) return make('rejected', 'Unter dieser Adresse ist der Rahmen nicht erreichbar. Nimm die Adresse, die auf dem Rahmen steht.');
  if (status === 429) return make('rejected', retryAfter ? `Das waren zu viele Versuche. Bitte warte ${retryAfter} Sekunden.` : 'Das waren zu viele Versuche. Bitte warte eine Minute.');
  if (status === 503) return make('server', 'Der Rahmen ist gerade beschäftigt. Versuche es gleich noch einmal.');
  if (status >= 500) return make('server', 'Der Rahmen konnte das nicht ausführen. Versuche es noch einmal.');
  if (status === 403) return make('rejected', 'Der Rahmen hat das abgelehnt. Lade die Seite neu und versuche es noch einmal.');
  return make('rejected', 'Der Rahmen hat diese Angaben nicht angenommen. Bitte prüfe sie.');
}

// Unterwegs sieht auch ein abgelaufener Zugangsschutz wie ein Netzfehler aus, dann hilft nur neu laden.
const offlineError = (writing) => {
  let text = writing ? 'Der Rahmen antwortet nicht. Es ist unklar, ob die Änderung angekommen ist.' : 'Der Rahmen antwortet nicht. Prüfe, ob er Strom hat und dein Gerät im selben WLAN ist.';
  if (reach.away) text = writing ? 'Es kam keine Antwort. Es ist unklar, ob die Änderung angekommen ist. Lade die Seite neu und sieh nach.' : 'Es kam keine Antwort. Lade die Seite neu. Bleibt es so, prüfe dein Internet.';
  return new ApiError('offline', text, { uncertain: writing });
};
const timeoutError = (writing) => new ApiError('timeout', writing
  ? 'Der Rahmen hat zu lange nicht geantwortet. Es ist unklar, ob die Änderung angekommen ist.'
  : 'Der Rahmen hat zu lange nicht geantwortet.', { uncertain: writing });
const unfitError = (writing) => new ApiError('invalid', writing
  ? 'Mit der Antwort des Rahmens stimmt etwas nicht. Es ist unklar, ob die Änderung angekommen ist. Lade die Seite neu und sieh nach.'
  : 'Mit der Antwort des Rahmens stimmt etwas nicht. Versuche es gleich noch einmal.', { uncertain: writing });
/** Unterwegs geht keine Antwort eines Rahmens ungeprüft weiter. */
function sound(method, path, data, writing) {
  if (!remote || at(path) === path) return data;
  try { return check(method, path, data); } catch { throw unfitError(writing); }
}
const abortedError = () => new ApiError('aborted', 'Abgebrochen.');

async function once(method, path, { body, signal, timeout, as, reads }) {
  const control = new AbortController();
  let timedOut = false;
  const timer = setTimeout(() => { timedOut = true; control.abort(); }, timeout);
  const stop = () => control.abort();
  if (signal?.aborted) stop();
  signal?.addEventListener('abort', stop);
  const writing = !reads && !['GET', 'HEAD'].includes(method);
  const done = watch();
  let arrived = false;
  try {
    const response = await fetch(at(path), {
      method, signal: control.signal, credentials: 'same-origin', cache: 'no-cache',
      headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    arrived = true;
    const said = response.ok ? null : await response.json().catch(() => null);
    const refused = remote ? checkError(said) : said;
    note(refused);
    setLost(!!stateOf(refused), stateOf(refused));
    if (remote && response.status === 401) throw signedOut(refused);
    if (response.status === 401 || (response.redirected && new URL(response.url).pathname === '/login')) throw sessionError();
    if (!response.ok) throw failure(response.status, refused, response.headers.get('Retry-After'), writing);
    if (as === 'blob') return await response.blob();
    const text = await response.text();
    if (!text) return sound(method, path, null, writing);
    let data;
    try { data = JSON.parse(text); } catch { throw new ApiError('invalid', 'Der Rahmen hat unverständlich geantwortet. Lade die Seite neu.', { status: response.status, uncertain: writing }); }
    return sound(method, path, data, writing);
  } catch (error) {
    if (error instanceof ApiError) throw error;
    if (signal?.aborted) throw abortedError();
    if (!(timedOut && reads)) setLost(true); // Zeichnen kann dauern, der Rahmen ist trotzdem da.
    throw timedOut ? timeoutError(writing) : offlineError(writing);
  } finally {
    clearTimeout(timer);
    done(arrived);
    signal?.removeEventListener('abort', stop);
  }
}

/** options: { body, signal, timeout = 15000, as: 'json' | 'blob', session = true, reads: POST, das nichts ändert } */
async function request(method, path, { timeout = 15000, as = 'json', session = true, ...rest } = {}) {
  const options = { timeout, as, ...rest };
  try {
    return await once(method, path, options);
  } catch (error) {
    // 401 heißt: nicht ausgeführt. Nach der Anmeldung im Dialog läuft dieselbe Anfrage noch einmal.
    if (error.kind !== 'session' || !session || !(await renew())) throw error;
    return once(method, path, options);
  }
}

function sendForm(path, form, { signal, onProgress, stall = 30000 }) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    let timer;
    let stalled = false;
    // Kein festes Gesamtlimit: Abgebrochen wird erst, wenn sich 30 s lang nichts bewegt.
    const alive = () => { clearTimeout(timer); timer = setTimeout(() => { stalled = true; xhr.abort(); }, stall); };
    const abort = () => xhr.abort();
    const finish = (fn, value) => { clearTimeout(timer); signal?.removeEventListener('abort', abort); fn(value); };
    xhr.open('POST', at(path));
    xhr.upload.onprogress = (e) => { alive(); if (e.lengthComputable) onProgress?.(e.loaded / e.total); };
    xhr.onload = () => {
      let data = null;
      try { data = JSON.parse(xhr.responseText); } catch { /* unten behandelt */ }
      const good = xhr.status >= 200 && xhr.status <= 299;
      if (remote && !good) data = checkError(data);
      note(data);
      setLost(!!stateOf(data), stateOf(data));
      if (remote && xhr.status === 401) finish(reject, signedOut(data));
      else if (xhr.status === 401) finish(reject, sessionError());
      else if (!good) finish(reject, failure(xhr.status, data, xhr.getResponseHeader('Retry-After'), true));
      else if (data === null) finish(reject, new ApiError('invalid', 'Der Rahmen hat unverständlich geantwortet. Lade die Seite neu.', { uncertain: true }));
      else { try { finish(resolve, sound('POST', path, data, true)); } catch (error) { finish(reject, error); } }
    };
    xhr.onerror = () => { setLost(true); finish(reject, offlineError(true)); };
    xhr.onabort = () => { if (stalled) setLost(true); finish(reject, stalled ? timeoutError(true) : abortedError()); };
    if (signal?.aborted) return finish(reject, abortedError());
    signal?.addEventListener('abort', abort);
    alive();
    xhr.send(form);
  });
}

export const api = {
  get: (path, options) => request('GET', path, options),
  blob: (path, options) => request('GET', path, { ...options, as: 'blob' }),
  post: (path, body, options) => request('POST', path, { ...options, body }),
  put: (path, body, options) => request('PUT', path, { ...options, body }),
  patch: (path, body, options) => request('PATCH', path, { ...options, body }),
  delete: (path, options) => request('DELETE', path, options),
  /** Dateien senden. onProgress bekommt 0 bis 1. options: { signal, onProgress, stall } */
  async upload(path, form, options = {}) {
    try { return await sendForm(path, form, options); } catch (error) {
      if (error.kind !== 'session' || !(await renew())) throw error;
      return sendForm(path, form, options);
    }
  },
};

/** Baut eine Adresse: url`/api/photos/${name}` kodiert jeden eingesetzten Wert. */
export const url = (parts, ...values) => parts.reduce((out, part, i) => {
  const value = String(values[i - 1] ?? '');
  // Der Browser kürzt Punkte im Pfad, die Anfrage träfe dann eine andere Route.
  if (!value || value === '.' || value === '..') throw new ApiError('invalid', 'Diese Adresse gibt es nicht.');
  return out + encodeURIComponent(value) + part;
});
/** query({ album: 'x', page: 2, leer: undefined }) -> "?album=x&page=2" */
export function query(params) {
  const text = new URLSearchParams(Object.entries(params).filter(([, v]) => v !== undefined && v !== null && v !== '')).toString();
  return text ? `?${text}` : '';
}
