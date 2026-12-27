// „Von unterwegs nutzen“: Antworten wie api/zentrale.rs.
// GET /dev/geraet?zentrale=neu|umstieg|verbindet|link|frage|verbunden|gesichert|diagnose|aus|wartet|gesperrt|falsch|unbekannt|ohne-passwort|fehlt&away=an|aus
const empty = { an: false, server: 'eink.portal.example', vorgabe: 'eink.portal.example', umstieg: false, zustand: 'off', text: '', merkmal: null, password_set: true, link: null, frage: null, sichern: { an: false, gemeldet: null }, diagnose: { bis: null, geholt: null }, personen: [] };
const people = [
  { person: '01'.repeat(16), name: 'Anna', rolle: 'besitzer', geraete: [{ id: 'a1', geraet: 'iPhone' }, { id: 'a2', geraet: 'Computer' }] },
  { person: '02'.repeat(16), name: 'Hugo Maximilian von und zu Beispielhausen', rolle: 'mitglied', geraete: [] },
];
const on = (zustand, more) => ({ ...empty, an: true, merkmal: '8139770ea87d175f', personen: people, zustand, ...more });
const link = (n = 1) => ({ adresse: `https://eink.portal.example/einrichten#1.${String(n).padEnd(43, 'x')}`, art: 'neu', sekunden: 860 });
const CASES = {
  neu: empty,
  umstieg: { ...empty, umstieg: true },
  verbindet: on('connecting', { personen: [], link: link() }),
  link: on('vorraum', { personen: [], link: link() }),
  frage: on('vorraum', { personen: [], frage: { nr: 1, name: 'Anna', geraet: 'iPhone', art: 'neu' } }),
  verbunden: on('connected'),
  gesichert: on('connected', { sichern: { an: true, gemeldet: Math.floor(Date.now() / 1000) - 7200 } }),
  diagnose: on('connected', { diagnose: { bis: Math.floor(Date.now() / 1000) + 5 * 86400, geholt: Math.floor(Date.now() / 1000) - 7200 } }),
  aus: { ...on('off'), an: false },
  wartet: on('waiting', { text: 'Der Server antwortet nicht.' }),
  gesperrt: on('refused', { text: 'Dieser Rahmen ist auf dem Server gesperrt. Zu Hause ändert sich nichts.' }),
  falsch: on('falsch', { text: 'Der Server hat sich nicht ausgewiesen. Es wurde nichts übertragen.' }),
  unbekannt: on('unbekannt', { text: 'Der Server kennt diesen Rahmen nicht mehr. Richte ihn neu ein.' }),
  'ohne-passwort': { ...empty, password_set: false },
  fehlt: null,
};
let state = { ...empty };
/** Was nach einer Weile von selbst passiert. */
let later = [];
let links = 0;
export let away = false;
export const log = [];

export function set(q) {
  if (q.has('away')) away = q.get('away') === 'an';
  if (!q.has('zentrale')) return;
  const next = CASES[q.get('zentrale')];
  state = next === null ? null : { ...(next || empty) };
  later = [];
  log.length = 0;
}

const soon = (ms, change) => later.push({ at: Date.now() + ms, change });

export function answer(method, path, data) {
  if (!state) return [503, { code: 'unavailable', message: 'Das gibt es auf diesem Rahmen nicht.' }];
  for (const l of later.filter((l) => l.at <= Date.now())) state = { ...state, ...l.change };
  later = later.filter((l) => l.at > Date.now());
  const what = path.slice('/api/zentrale'.length);
  if (what === '/diagnose') {
    const today = Math.floor(Date.now() / 86400000) * 86400;
    return { fassung: '2.1.0', eintraege: [{ zeit: today - 172800, art: 'start', anzahl: 1 }, { zeit: today, art: 'start', anzahl: 2 }, { zeit: today, art: 'display_antwortet_nicht', anzahl: 1 }, { zeit: today, art: 'leitung_abgerissen', anzahl: 14 }] };
  }
  if (method !== 'GET') log.push({ method, what, data });
  if (what === '/einrichten' && method === 'POST') {
    const was = state;
    state = { ...state, an: true, umstieg: false, zustand: was.zustand === 'connected' ? 'connected' : 'connecting', frage: null, link: { ...link(++links), art: data.neu || !was.personen.length ? 'neu' : 'dazu' } };
    if (was.zustand !== 'connected') soon(1500, { zustand: 'vorraum' });
  } else if (what === '/einrichten') {
    later = [];
    state = state.personen.length ? { ...state, link: null, frage: null } : { ...state, an: false, zustand: 'off', link: null, frage: null };
  } else if (what === '/antwort') {
    if (state.frage?.nr !== data.nr) return [410, { code: 'vorbei', message: 'Diese Anfrage gibt es nicht mehr. Erzeuge einen neuen Link.' }];
    if (data.ja) { state = { ...state, frage: null, zustand: 'connecting', merkmal: '8139770ea87d175f', sichern: { an: !!data.sichern, gemeldet: null }, personen: [people[0]] }; soon(1500, { zustand: 'connected' }); } else state = { ...empty };
  } else if (method === 'DELETE') {
    const id = what.split('/')[2];
    const personen = state.personen.filter((p) => p.person !== id).map((p) => ({ ...p, geraete: p.geraete.filter((g) => g.id !== id) }));
    state = { ...state, personen, ...(!personen.length && { an: false, zustand: 'off' }) };
  } else if (method === 'PATCH') {
    const server = data.server === undefined ? state.server : data.server.trim() || state.vorgabe;
    if (!/^[a-z0-9-]+(\.[a-z0-9-]+)+(:\d+)?$/i.test(server)) return [400, { code: 'invalid', message: 'Das ist keine Serveradresse. Sie sieht aus wie eink.meine-seite.example.' }];
    state = { ...state, server, ...(data.an !== undefined && { an: data.an, zustand: data.an ? 'connecting' : 'off' }) };
    if (data.sichern !== undefined || data.an === false) state.sichern = { an: !!data.sichern, gemeldet: null };
    if (data.diagnose !== undefined || data.an === false) state.diagnose = { ...state.diagnose, bis: data.diagnose ? Math.floor(Date.now() / 1000) + 7 * 86400 : null };
    if (data.an) soon(1500, { zustand: 'connected' });
  }
  return state;
}

/** Was away.rs unterwegs ablehnt, soweit die Oberfläche es fragen könnte. */
const HOME = [/^\w+ \/api\/remote/, /^POST \/api\/auth\/(password|setup)$/, /^\w+ \/api\/device\/(wifi|backup|restore|reset)/, /^POST \/api\/hass\/config$/, /^PATCH \/api\/zentrale$/,
  /^\w+ \/api\/frames\/(search|pair)/, /^DELETE \/api\/frames\/(?!lost\/)[^/]+$/, /^\w+ \/api\/(refresh_status|client_heartbeat|frame$|setup\/)/];
export const refused = (method, path) => away && HOME.some((x) => x.test(`${method} ${path}`));
