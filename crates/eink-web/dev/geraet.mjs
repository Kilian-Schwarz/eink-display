// Gerät und Einrichtung (F4): Antworten mit Gedächtnis und Störfälle.
// GET /dev/geraet?panel=ready|confirm|choose|none|unsupported&wear=ok|pace|reached|unknown|new&managed=0|1&reset=1
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import * as unterwegs from './unterwegs.mjs';
import * as zentrale from './zentrale.mjs';
export { zentrale };

let state;
function reset() {
  state = { panel: 'ready', wear: 'ok', managed: true, down: 0, update: null, updateAt: 0, settings: {}, hass: null,
    getauscht: false, frueher: 0, energy: { price_ct: null, plug: '', measured: null }, strom: 'jahr', setup: { lost: 0, problem: null, password: false }, log: [] };
}
reset();

const record = (type, source) => ({ state: 'ready', version: 1, display_type: type, source, fingerprint: 'ab', gray4: null, checked: new Date().toISOString() });
const panels = { ready: record('waveshare_7in5_v2', 'detected'), confirm: { state: 'confirm', suggested: 'waveshare_7in5_v2' }, choose: { state: 'choose', reason: '' }, none: { state: 'no_hardware' }, unsupported: { state: 'unsupported', name: '4,2 Zoll' } };
let panel = null;
let chosen = 'waveshare_7in5_v2';

const WEAR = {
  pace: { full: 210000, partial: 420000, forecast: { used_percent: 63, age_percent: 18, per_day_full: 260, per_day_partial: 1180, years_left: 0.7, limited_by: 'refreshes', level: 'pace' } },
  reached: { full: 400000, partial: 610000, forecast: { used_percent: 101, age_percent: 74, per_day_full: 40, per_day_partial: 200, years_left: 0, limited_by: 'refreshes', level: 'reached' } },
  unknown: { full: 320, partial: 0, forecast: { used_percent: null, age_percent: null, per_day_full: 24, per_day_partial: 0, years_left: null, limited_by: null, level: 'ok' } },
  new: { full: 2, partial: 0, forecast: { used_percent: 0.0002, age_percent: 0, per_day_full: 0, per_day_partial: 0, years_left: null, limited_by: null, level: 'ok' } },
};
/** Language of the display, setting `language`. */
export const language = () => state.settings.language || 'de';
export const status = (answer) => { if (state.getauscht) answer.wear = WEAR.new; else if (WEAR[state.wear]) answer.wear = WEAR[state.wear]; answer.language = state.settings.language || 'de'; return answer; };

// Strom: erfundene Zahlen eines Zero W mit einer Lücke. GET /dev/geraet?strom=jahr|neu|unbekannt
function energy() {
  const now = new Date();
  const today = now.toISOString().slice(0, 10);
  const e = state.energy;
  const w = 0.81 * (e.measured?.factor || 1);
  const row = (key, hours, measured = 0) => ({ key, wh: w * hours, hours, measured });
  const back = (n) => new Date(now - n * 864e5).toISOString().slice(0, 10);
  const month = (n) => new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() - n, 1)).toISOString().slice(0, 7);
  const year = now.getUTCFullYear();
  const fresh = state.strom === 'neu';
  const known = state.strom !== 'unbekannt' || !!e.measured;
  const days = fresh || !known ? [] : Array.from({ length: 31 }, (_, i) => 30 - i).filter((n) => n < 9 || n > 12).map((n) => row(back(n), n === 0 ? 9.4 : n === 13 ? 6 : 24, n < 3 && e.plug ? 1 : 0));
  const months = fresh || !known ? [] : [9, 8, 7, 5, 4, 3, 2, 1, 0].map((n) => row(month(n), n === 9 ? 200 : n === 0 ? 480 : 720));
  return { today, model: known ? 'Raspberry Pi Zero W Rev 1.1' : 'Raspberry Pi 3 Model B Plus Rev 1.3', known, since: fresh || !known ? null : `${month(9)}-17`, watts: known ? w : null,
    parts: known ? { idle: 0.55, cpu: 0.018, wifi: 0, panel: 0.0001, supply: 0.242 } : null, year_kwh: known ? w * 8.766 : null, price_ct: e.price_ct ?? 37.3, price_is_default: e.price_ct === null, prefs: { ...e },
    days, months, years: days.length ? [row(String(year - 1), 1500), row(String(year), 5100)] : [],
    tips: known && !fresh ? [{ id: 'fast_wifi', kwh_year: 1.1, amount: 0 }, { id: 'vpn', kwh_year: 0.042, amount: 0 }, { id: 'clock', kwh_year: 0.043, amount: 204 }] : [] };
}

const notManaged = [409, { code: 'not_managed', message: 'Diese Funktion gibt es nur auf Rahmen mit dem fertigen Speicherkarten-Abbild.' }];

/** Geräteverwaltung und Display; undefined = nicht zuständig. */
export async function device(method, path, data, fixture) {
  const key = `${method} ${path}`;
  if (path.startsWith('/api/remote')) return unterwegs.answer(method, path, data);
  if (path.startsWith('/api/zentrale')) return zentrale.answer(method, path, data);
  if (path.startsWith('/api/device/') && !state.managed && !['/api/device/backup', '/api/device/energy'].includes(path)) return notManaged;
  if (key === 'GET /api/device/energy') return energy();
  if (key === 'PATCH /api/device/energy') {
    if (data.measured) data.measured.factor = data.measured.watts / 0.7875;
    Object.assign(state.energy, data);
    return energy();
  }
  if (key === 'GET /settings') return { language: 'de', ...(await fixture('_settings')), ...state.settings };
  if (key === 'POST /update_settings' && data.language !== undefined && !['de', 'en'].includes(data.language)) return [400, { message: 'language must be de or en' }];
  if (key === 'POST /update_settings') { Object.assign(state.settings, data); return { success: true }; }
  if (key === 'POST /api/auth/password') return data.old === 'rahmen' ? { ok: true } : [401, { code: 'wrong_password', message: 'Das alte Passwort stimmt nicht.' }];
  if (key === 'GET /api/panel') return panel || panels[state.panel];
  if (key === 'POST /api/panel/choose') { chosen = data.display_type; return { ok: true }; }
  if (key === 'POST /api/panel/confirm') { panel = data.ok ? record(chosen, 'confirmed') : panels.choose; return panel; }
  if (key === 'POST /api/panel/detect') { panel = null; return { ok: true }; }
  if (path === '/api/leben' || path === '/api/leben/neu') {
    if (method !== 'GET') state.getauscht = method === 'POST';
    const z = (voll) => ({ voll, grau: 0, schnell: 0, teil: 0 });
    return { zaehler: z(120), frueher: z(state.getauscht ? 0 : state.frueher), summe: z(120 + state.frueher), seit: 1767225600, stunden: 900, starts: 12, display: 'waveshare_7in5_v2', prognose: WEAR.new.forecast,
      sichern: { an: false, gemeldet: null }, rueckgaengig_bis: state.getauscht ? Math.floor(Date.now() / 1000) + 7 * 86400 : null };
  }
  if (key === 'GET /api/hass/config') return state.hass || fixture('hass_config');
  if (key === 'POST /api/hass/config') { state.hass = { configured: !!data.base_url, base_url: data.base_url, token_set: !!data.base_url }; return state.hass; }
  if (key === 'GET /api/device/backup') return { buffer: Buffer.alloc(2048), type: 'application/x-tar' };
  if (key === 'GET /api/device/update') {
    const u = await fixture('device_update');
    if (!state.updateAt) return { ...u, history: [{ version: u.current, installed_at: '2026-11-02T03:00:00Z' }] };
    if (Date.now() < state.updateAt + 8000) return { ...u, state: Date.now() < state.updateAt + 4000 ? 'downloading' : 'installing' };
    return { ...u, current: u.available, available: null, next_try: null, notes: '', failed: [] };
  }
  if (key === 'POST /api/device/update/check') { return fixture('device_update');
  }
  if (key === 'POST /api/device/update/install') { state.updateAt = Date.now(); return [202, { message: 'ok' }]; }
  if (key === 'POST /api/device/restart') { state.down = Date.now() + 9000; return [202, { message: 'ok' }]; }
  return undefined;
}
export const restarting = (path) => path === '/health' && Date.now() < state.down;

const hash = (html, tag) => `'sha256-${createHash('sha256').update(html.split(`<${tag}>`)[1].split(`</${tag}>`)[0]).digest('base64')}'`;

/** Einrichtung über den Hotspot: eigene Seite mit Prüfsummen wie build.rs, FakeNet-Drehbuch.
    Passwort "falsch123" scheitert: Hotspot 6 s weg, dann wrong_password. Sonst bleibt er weg. */
export async function setup(req, res, url, body, assets, json) {
  if (url.pathname === '/dev/geraet') {
    if (url.searchParams.has('unterwegs')) unterwegs.set(url.searchParams);
    zentrale.set(url.searchParams);
    if (url.searchParams.get('reset')) { reset(); panel = null; }
    for (const k of ['panel', 'wear']) if (url.searchParams.get(k)) { state[k] = url.searchParams.get(k); panel = null; }
    if (url.searchParams.get('frueher')) state.frueher = Number(url.searchParams.get('frueher'));
    if (url.searchParams.get('managed')) state.managed = url.searchParams.get('managed') === '1';
    if (url.searchParams.get('strom')) state.strom = url.searchParams.get('strom');
    for (const k of ['password', 'problem']) if (url.searchParams.has(k)) state.setup[k] = url.searchParams.get(k) || null;
    json(res, 200, { panel: state.panel, wear: state.wear, managed: state.managed, log: state.log, away: zentrale.away, zentrale: zentrale.log });
    return true;
  }
  if (url.pathname === '/setup') {
    const html = await readFile(join(assets, 'setup/index.html'), 'utf8');
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Security-Policy': `default-src 'none'; script-src 'self' ${hash(html, 'script')}; style-src 'self' ${hash(html, 'style')}; font-src 'self'; img-src 'self' blob: data:; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'` });
    res.end(html);
    return true;
  }
  if (!url.pathname.startsWith('/api/setup/')) return false;
  const s = state.setup;
  const data = await body(req);
  if (Date.now() < s.lost) { req.socket.destroy(); return true; }
  if (url.pathname === '/api/setup/state') {
    json(res, 200, { state: 'hotspot', networks: [{ ssid: 'Heimnetz', signal: 78, secured: true }, { ssid: 'Nachbarn-2,4GHz mit einem sehr langen Namen', signal: 52, secured: true }, { ssid: 'Gastnetz', signal: 31, secured: false }], problem: s.problem, name: 'eink', needs_password: !s.password, reports: { service: 'updates.example', on: true } });
  } else if (url.pathname === '/api/setup/rescan') {
    s.lost = Date.now() + 9000;
    json(res, 202, { message: 'ok' });
  } else if (url.pathname === '/api/setup/finish') {
    state.log.push(data);
    s.password = true;
    s.problem = data.wifi?.password === 'falsch123' ? 'wrong_password' : null;
    json(res, 202, { message: 'ok' });
    s.lost = Date.now() + (s.problem ? 6000 : 600000);
  } else return false;
  return true;
}
