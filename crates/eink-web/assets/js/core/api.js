// Einziger Weg zum Rahmen. Jede Funktion liefert das Ergebnis oder wirft ApiError.
// Es gibt bewusst kein "ok"-Feld zum Vergessen: Wer nach await weiterläuft, hat Erfolg.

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
export const connection = Object.assign(new EventTarget(), { lost: false });
function setLost(lost) {
  if (connection.lost === lost) return;
  connection.lost = lost;
  connection.dispatchEvent(new Event('change'));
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
export const reach = { away: false };
let reaching = null;
/** Einmal je Seitenladen; wirft wie api.get und fragt dann beim nächsten Mal neu. */
export function isAway() {
  reaching ||= api.get('/api/auth/status', { session: false }).then((s) => (reach.away = !!s?.away), (error) => { reaching = null; throw error; });
  return reaching;
}
/** Diese Codes gibt es nur unterwegs. */
function note(data) { if (data?.code === 'offline' || data?.code === 'nur_zuhause') reach.away = true; }

const sessionError = () => new ApiError('session', 'Du bist nicht mehr angemeldet. Melde dich an und versuche es noch einmal.', { status: 401 });

function failure(status, data, retryAfter) {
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
const abortedError = () => new ApiError('aborted', 'Abgebrochen.');

async function once(method, path, { body, signal, timeout, as, reads }) {
  const control = new AbortController();
  let timedOut = false;
  const timer = setTimeout(() => { timedOut = true; control.abort(); }, timeout);
  const stop = () => control.abort();
  if (signal?.aborted) stop();
  signal?.addEventListener('abort', stop);
  const writing = !reads && !['GET', 'HEAD'].includes(method);
  try {
    const response = await fetch(path, {
      method, signal: control.signal, credentials: 'same-origin', cache: 'no-cache',
      headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const refused = response.ok ? null : await response.json().catch(() => null);
    note(refused);
    setLost(refused?.code === 'offline');
    if (response.status === 401 || (response.redirected && new URL(response.url).pathname === '/login')) throw sessionError();
    if (!response.ok) throw failure(response.status, refused, response.headers.get('Retry-After'));
    if (as === 'blob') return await response.blob();
    const text = await response.text();
    if (!text) return null;
    try { return JSON.parse(text); } catch { throw new ApiError('invalid', 'Der Rahmen hat unverständlich geantwortet. Lade die Seite neu.', { status: response.status, uncertain: writing }); }
  } catch (error) {
    if (error instanceof ApiError) throw error;
    if (signal?.aborted) throw abortedError();
    if (!(timedOut && reads)) setLost(true); // Zeichnen kann dauern, der Rahmen ist trotzdem da.
    throw timedOut ? timeoutError(writing) : offlineError(writing);
  } finally {
    clearTimeout(timer);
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
    xhr.open('POST', path);
    xhr.upload.onprogress = (e) => { alive(); if (e.lengthComputable) onProgress?.(e.loaded / e.total); };
    xhr.onload = () => {
      let data = null;
      try { data = JSON.parse(xhr.responseText); } catch { /* unten behandelt */ }
      note(data);
      setLost(data?.code === 'offline');
      if (xhr.status === 401) finish(reject, sessionError());
      else if (xhr.status < 200 || xhr.status > 299) finish(reject, failure(xhr.status, data, xhr.getResponseHeader('Retry-After')));
      else if (data === null) finish(reject, new ApiError('invalid', 'Der Rahmen hat unverständlich geantwortet. Lade die Seite neu.', { uncertain: true }));
      else finish(resolve, data);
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
export const url = (parts, ...values) => parts.reduce((out, part, i) => out + encodeURIComponent(values[i - 1]) + part);
/** query({ album: 'x', page: 2, leer: undefined }) -> "?album=x&page=2" */
export function query(params) {
  const text = new URLSearchParams(Object.entries(params).filter(([, v]) => v !== undefined && v !== null && v !== '')).toString();
  return text ? `?${text}` : '';
}
