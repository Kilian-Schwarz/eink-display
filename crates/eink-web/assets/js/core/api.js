// Einziger Weg zum Rahmen. Jede Funktion liefert das Ergebnis oder wirft ApiError.
// Es gibt bewusst kein "ok"-Feld zum Vergessen: Wer nach await weiterläuft, hat Erfolg.

import { at, far, remote, STATES } from './basis.js';
import { direct } from './direkt.js';
import { check, checkError } from './shape.js';
import { t, tn } from './sprache.js';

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
  return t('Something went wrong here. Reload the page and try again.');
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
    far.direkt = r.direkt === true;
    direct.start();
    if (r.online && (far.wege !== (r.wege ?? 1) || far.role !== home.rolle)) { Object.assign(far, { wege: r.wege ?? 1, role: home.rolle }); connection.dispatchEvent(new Event('rechte')); }
  }
  return !pause && haushalte.some((x) => x.zustand === 'frei' && x.rahmen.some((r) => r.kennung === far.frame && r.online && r.kennt_dich));
}
/** Diese Codes gibt es nur unterwegs. */
function note(data) { if (data?.code === 'offline' || data?.code === 'nur_zuhause') reach.away = true; }

/** 401 unterwegs: Nur das Portal meldet ab. Die Seite bleibt mit allen Eingaben stehen, oben erscheint das Anmelden (portal/rahmen.js). Alles andere heißt, dass der Rahmen dieses Gerät nicht kennt. */
function signedOut(data) {
  if (data?.code === 'anmelden') return new ApiError('session', t('You are no longer signed in. Tap “Sign in” at the top of the page, your entries stay here. Then try again.'), { status: 401, code: 'anmelden' });
  setLost(true, 'kennt_dich_nicht');
  return farFailure(403, { code: 'kennt_dich_nicht' });
}
const sessionError = () => new ApiError('session', t('You are no longer signed in. Sign in and try again.'), { status: 401 });

/** Zustände des Portals, die die ganze Seite betreffen. Sie stehen oben, bis eine Anfrage wieder klappt. */
const stateOf = (data) => (remote ? (typeof data?.code === 'string' && Object.hasOwn(STATES, data.code) ? data.code : '') : (data?.code === 'offline' ? 'offline' : ''));

/** Fehlercodes des Rahmens, zu denen es mehr zu sagen gibt als der Status hergibt. */
const FRAME_SAYS = {
  bad_file: t('The frame cannot read this file.'),
  too_large: t('The file is too large.'),
  no_space: t('The frame’s memory card is full. Nothing has changed. You can free up space at home under “Settings”.'),
  busy: t('The frame is busy right now. Try again in a moment.'),
  timeout: t('The transfer got stuck. Try again.'),
  no_seconds: t('This frame cannot show seconds right now. Everything stays as it was.'),
  too_many: t('That was a lot in a short time. Wait a moment.'),
  zu_oft: t('That was a lot in a short time. Wait a moment.'),
  zu_viele: t('There are already too many open invitations.'),
  nicht_erlaubt: t('The frame does not allow this.'),
  no_time: t('The frame does not know the time yet. Try again in a moment.'),
  nur_zuhause: t('This only works at home, on the same Wi-Fi as the frame.'),
  nur_ansehen: t('You can view this frame, but you cannot change anything.'),
  nur_besitzer: t('Only the household manager can do this.'),
  marke_unbekannt: t('This page has been changed in the meantime. Reload it, your changes will be kept.'),
  seite_geaendert: t('This page has been changed in the meantime. Reload it, your changes will be kept.'),
  nur_oeffentlich: t('This address does not work away from home. Enter it at home, then it will work.'),
  seite_zu_voll: t('There is too much on this page to save it away from home. Nothing was saved, your changes stay here. Shorten long texts, remove something or save at home.'),
  element_doppelt: t('Something on this page is there twice by mistake. Nothing was saved, your changes stay here. Delete the duplicate and add it again, or save at home.'),
  zu_gross: t('This is too large to send away from home.'),
  zu_schnell: t('That was a lot in a short time. Wait a moment.'),
};
/** Unterwegs erscheint nie ein Satz, den der Rahmen geschrieben hat, nur unser eigener zu seinem Code. Unbekanntes: allgemeiner Satz zum Status. */
export function frameText(status, code) {
  if (typeof code === 'string' && Object.hasOwn(FRAME_SAYS, code)) return FRAME_SAYS[code];
  if (status === 409) return t('This has been changed somewhere else in the meantime. Reload the page to see the latest version.');
  if (status === 404) return t('This no longer exists. Maybe it was deleted on another device.');
  if (status === 413) return FRAME_SAYS.too_large;
  if (status === 429) return FRAME_SAYS.zu_oft;
  if (status === 503) return FRAME_SAYS.busy;
  if (status >= 500) return t('The frame could not do that. Try again.');
  return t('The frame did not accept that. Reload the page and try again.');
}

/** Unterwegs: feste Sätze zum Code. Das Portal kennzeichnet Fehler vom Rahmen mit `rahmen` und legt dessen Code daneben. */
function farFailure(status, data, retryAfter, writing) {
  const code = typeof data?.code === 'string' ? data.code : '';
  const make = (kind, text, uncertain = false) => new ApiError(kind, text, { status, code, data, uncertain });
  switch (code) {
    case 'offline': return make('offline', writing ? t('Not saved, the frame cannot be reached right now. Your changes stay here. Try again in a moment.') : t('The frame cannot be reached right now.'));
    case 'zu_langsam': return writing ? make('timeout', t('The frame is not answering right now. It is unclear whether the change got through. Reload the page and check.'), true) : make('timeout', t('The frame is not answering right now. Try again in a moment.'));
    case 'zu_alt': return make('rejected', t('Update the frame, then this also works away from home.'));
    case 'pause': return make('server', t('Access away from home is paused right now. At home everything keeps running.'));
    case 'gesperrt': return make('rejected', t('This access is blocked. Your frame still works at home.'));
    case 'wartet': return make('rejected', t('Your access is still waiting for approval. At home your frame already works fully.'));
    case 'kennt_dich_nicht': return make('rejected', t('The frame does not know this device yet.'));
    case 'nur_zuhause': return make('rejected', t('This only works at home, on the same Wi-Fi as the frame.'));
    case 'nur_ansehen': return make('rejected', t('You can view this frame, but you cannot change anything.'));
    case 'falsche_antwort': return make('invalid', t('Something is wrong with the frame’s answer. Try again in a moment.'), writing);
    default: break;
  }
  const own = code === 'rahmen' ? data.rahmen : code;
  // Das Portal ließ es durch, der Rahmen nicht: Mehr Rechte gelten erst nach dem Ja zu Hause.
  if (code === 'rahmen' && ['nur_ansehen', 'nur_besitzer'].includes(own)) return make('rejected', t('You can do this once someone at home agrees. The request is on the frame under “Settings”, “Use away from home”.'));
  if (own === 'zu_oft') {
    // Die Grenze für Bildwechsel nennt der Rahmen in seinem Satz; davon kommen nur die beiden Zahlen hier an.
    if (data.grenze) return make('rejected', tn(data.grenze.minuten, 'Away from home, the picture can change at most {times} times an hour. You can change it again in a minute. At home there is no limit.', 'Away from home, the picture can change at most {times} times an hour. You can change it again in {minutes} minutes. At home there is no limit.', { times: data.grenze.mal, minutes: data.grenze.minuten }));
    const wait = Number(retryAfter);
    const minutes = wait < 90 ? 1 : Math.ceil(wait / 60);
    if (wait > 0 && wait <= 86400) return make('rejected', tn(minutes, 'That was a lot in a short time. You can go on in a minute.', 'That was a lot in a short time. You can go on in {minutes} minutes.', { minutes }));
  }
  return make(status === 409 ? 'conflict' : status >= 500 ? 'server' : 'rejected', frameText(status, own));
}

function failure(status, data, retryAfter, writing = false) {
  if (remote) return farFailure(status, data, retryAfter, writing);
  // Neue Endpunkte liefern "code" und eine deutsche Meldung, ältere eine englische ohne "code".
  const own = data?.code && data.message;
  const make = (kind, text) => new ApiError(kind, own || text, { status, code: data?.code || '', data });
  // Von der Zentrale: Der Rahmen ist dort gerade nicht angemeldet.
  if (data?.code === 'offline') return new ApiError('offline', data.message || t('The frame is not connected right now. Reload the page later.'), { status, code: 'offline', data });
  if (status === 409) return make('conflict', t('This has been changed somewhere else in the meantime. Reload the page to see the latest version.'));
  if (status === 404) return make('rejected', t('This no longer exists. Maybe it was deleted on another device.'));
  if (status === 413) return make('rejected', t('The file is too large.'));
  if (status === 421) return make('rejected', t('The frame cannot be reached at this address. Use the address shown on the frame.'));
  if (status === 429) return make('rejected', retryAfter ? tn(Number(retryAfter), 'Too many attempts. Please wait {n} second.', 'Too many attempts. Please wait {n} seconds.') : t('Too many attempts. Please wait a minute.'));
  if (status === 503) return make('server', t('The frame is busy right now. Try again in a moment.'));
  if (status >= 500) return make('server', t('The frame could not do that. Try again.'));
  if (status === 403) return make('rejected', t('The frame refused that. Reload the page and try again.'));
  return make('rejected', t('The frame did not accept these details. Please check them.'));
}

// Unterwegs sieht auch ein abgelaufener Zugangsschutz wie ein Netzfehler aus, dann hilft nur neu laden.
const offlineError = (writing) => {
  let text = writing ? t('The frame is not answering. It is unclear whether the change got through.') : t('The frame is not answering. Check that it has power and that your device is on the same Wi-Fi.');
  if (reach.away) text = writing ? t('No answer came. It is unclear whether the change got through. Reload the page and check.') : t('No answer came. Reload the page. If that does not help, check your internet.');
  return new ApiError('offline', text, { uncertain: writing });
};
const timeoutError = (writing) => new ApiError('timeout', writing
  ? t('The frame took too long to answer. It is unclear whether the change got through.')
  : t('The frame took too long to answer.'), { uncertain: writing });
const unfitError = (writing) => new ApiError('invalid', writing
  ? t('Something is wrong with the frame’s answer. It is unclear whether the change got through. Reload the page and check.')
  : t('Something is wrong with the frame’s answer. Try again in a moment.'), { uncertain: writing });
/** Unterwegs geht keine Antwort eines Rahmens ungeprüft weiter. */
function sound(method, path, data, writing) {
  if (!remote || at(path) === path) return data;
  try { return check(method, path, data); } catch { throw unfitError(writing); }
}
let writes = 0;
/** Wird gerade etwas gesendet, das etwas ändert? */
export const sending = () => writes > 0;
const abortedError = () => new ApiError('aborted', t('Canceled.'));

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
  if (writing) writes++;
  try {
    const response = await direct.fetch(path, {
      method, again: !!reads, signal: control.signal, credentials: 'same-origin', cache: 'no-cache',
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
    try { data = JSON.parse(text); } catch { throw new ApiError('invalid', t('The frame’s answer made no sense. Reload the page.'), { status: response.status, uncertain: writing }); }
    return sound(method, path, data, writing);
  } catch (error) {
    if (error instanceof ApiError) throw error;
    if (signal?.aborted) throw abortedError();
    if (!(timedOut && reads)) setLost(true); // Zeichnen kann dauern, der Rahmen ist trotzdem da.
    throw timedOut ? timeoutError(writing) : offlineError(writing);
  } finally {
    if (writing) writes--;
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

/** Antwort auf ein Formular, gleich auf welchem Weg sie kam. */
function received(path, status, text, retryAfter) {
  let data = null;
  try { data = JSON.parse(text); } catch { /* unten behandelt */ }
  const good = status >= 200 && status <= 299;
  if (remote && !good) data = checkError(data);
  note(data);
  setLost(!!stateOf(data), stateOf(data));
  if (remote && status === 401) throw signedOut(data);
  if (status === 401) throw sessionError();
  if (!good) throw failure(status, data, retryAfter, true);
  if (data === null) throw new ApiError('invalid', t('The frame’s answer made no sense. Reload the page.'), { uncertain: true });
  return sound('POST', path, data, true);
}

async function sendForm(path, form, { signal, onProgress, stall = 30000 }) {
  let answer;
  try { answer = await direct.upload(path, form, { signal, onProgress, stall }); } catch (error) {
    if (signal?.aborted) throw abortedError();
    setLost(true);
    throw error.stalled ? timeoutError(true) : offlineError(true);
  }
  if (answer) return received(path, answer.status, await answer.text(), answer.headers.get('Retry-After'));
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
      try { finish(resolve, received(path, xhr.status, xhr.responseText, xhr.getResponseHeader('Retry-After'))); } catch (error) { finish(reject, error); }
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
    writes++;
    try { return await sendForm(path, form, options); } catch (error) {
      if (error.kind !== 'session' || !(await renew())) throw error;
      return await sendForm(path, form, options);
    } finally { writes--; }
  },
};

/** Baut eine Adresse: url`/api/photos/${name}` kodiert jeden eingesetzten Wert. */
export const url = (parts, ...values) => parts.reduce((out, part, i) => {
  const value = String(values[i - 1] ?? '');
  // Der Browser kürzt Punkte im Pfad, die Anfrage träfe dann eine andere Route.
  if (!value || value === '.' || value === '..') throw new ApiError('invalid', t('This address does not exist.'));
  return out + encodeURIComponent(value) + part;
});
/** query({ album: 'x', page: 2, leer: undefined }) -> "?album=x&page=2" */
export function query(params) {
  const text = new URLSearchParams(Object.entries(params).filter(([, v]) => v !== undefined && v !== null && v !== '')).toString();
  return text ? `?${text}` : '';
}
