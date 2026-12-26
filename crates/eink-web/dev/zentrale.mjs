// Zugang über die Zentrale: Antworten wie api/zentrale.rs, dazu "away" wie src/away.rs.
// GET /dev/geraet?zentrale=aus|neu|verbindet|verbunden|wartet|abgelehnt|ohne-passwort|fehlt&away=an|aus
const empty = { an: false, server: '', kennung: '', zustand: 'off', text: '', adresse: null, password_set: true };
const KEY = '3f9a1c7be04d5268a1b2c3d4e5f60718293a4b5c6d7e8f9012a3b4c5d6e7f809';
const on = (zustand, more) => ({ ...empty, an: true, server: 'geraete.rahmen.example', kennung: KEY, zustand, ...more });
const CASES = {
  neu: empty,
  aus: { ...empty, server: 'geraete.rahmen.example', kennung: KEY },
  verbindet: on('connecting'),
  verbunden: on('connected', { adresse: 'k7m2x9qa.rahmen.example' }),
  wartet: on('waiting', { text: 'Die Zentrale ist nicht erreichbar.' }),
  abgelehnt: on('refused', { text: 'Die Zentrale kennt diesen Rahmen nicht.' }),
  'ohne-passwort': { ...empty, password_set: false },
  fehlt: null,
};
let state = { ...empty };
let until = 0;
export let away = false;
export const log = [];

export function set(q) {
  if (q.has('away')) away = q.get('away') === 'an';
  if (!q.has('zentrale')) return;
  const next = CASES[q.get('zentrale')];
  state = next === null ? null : { ...(next || empty) };
  until = 0;
  log.length = 0;
}

export function answer(method, path, data) {
  if (path === '/api/zentrale/off') { if (method !== 'POST') return [405, {}]; log.push('aus'); state = { ...state, an: false, zustand: 'off', text: '', adresse: null }; return { ok: true }; }
  if (!state) return [503, { code: 'unavailable', message: 'Das gibt es auf diesem Rahmen nicht.' }];
  if (until && Date.now() > until) { until = 0; state = on('connected', { server: state.server, adresse: 'k7m2x9qa.rahmen.example' }); }
  if (method === 'PATCH') {
    log.push(data);
    const server = (data.server ?? state.server).trim();
    if (data.an === true) {
      if (!state.password_set) return [409, { code: 'password_first', message: 'Lege zuerst ein Passwort für den Rahmen fest.' }];
      if (!/^[a-z0-9-]+(\.[a-z0-9-]+)+(:\d+)?$/i.test(server)) return [400, { code: 'invalid', message: 'Das ist keine Adresse. Beispiel: geraete.rahmen.example' }];
      state = on('connecting', { server });
      until = Date.now() + 2500;
    } else if (data.an === false) { state = { ...state, an: false, server, zustand: 'off', text: '', adresse: null }; until = 0; } else state = { ...state, server };
  }
  return state;
}

/** Was away.rs unterwegs ablehnt, soweit die Oberfläche es fragen könnte. */
const HOME = [/^\w+ \/api\/remote/, /^POST \/api\/auth\/(password|setup)$/, /^\w+ \/api\/device\/(wifi|backup|restore|reset)/, /^POST \/api\/hass\/config$/, /^PATCH \/api\/zentrale$/,
  /^\w+ \/api\/frames\/(search|pair)/, /^DELETE \/api\/frames\/(?!lost\/)[^/]+$/, /^\w+ \/api\/(refresh_status|client_heartbeat|frame$|setup\/)/];
export const refused = (method, path) => away && HOME.some((x) => x.test(`${method} ${path}`));
