// Zweiter Rahmen: Antworten mit Gedächtnis. Zustand umschalten:
// GET /dev/rahmen?stand=leer|gleich|uebertragung|abgleich|weg|nie|update-hier|update-dort|fremd|platz|drei|code|wahl|laeuft|vorbereitung|gescheitert|alt|fehler|seins|seins-internet|haengt
//   &streit=1  zusätzlich zwei Streitfälle   &fund=viele|keiner|gleiche|verbunden|lange   &fehler=<Fehlercode der nächsten Anfrage>
//   dazu für „Nur zeigen“: stand=gibtvor|folgt|foto|wartet|eigenes|beendet|umstellen|vorgeben-weg|folgt-weg, &grund=wifi|hidden|missing|too_big
//   stand=regal: je Fall ein Rahmen zum Stöbern, siehe regal.mjs
// Richtiger Code: 4827 1935. "0000 0000" ist abgelaufen. Danach läuft die Übertragung etwa 12 s.
import * as regal from './regal.mjs';

const card = (id, name, color, addr, more) => ({ id, name, addr, version: '2.0.0', paired: false, ...more,
  panel: { model: color ? 'waveshare_7in3_e' : 'waveshare_7in5_v2', width: 800, height: 480, mode: color ? 'color6' : 'gray4', rotate180: false, live: !color, takes_s: color ? 30 : 5 } });
const ME = card('00000000000000aa', 'Küche', false, '192.168.1.20:80');
const FLUR = card('00000000000000bb', 'Flur', true, '192.168.1.21:80');
const LANG = card('00000000000000cc', '<b>Gästezimmer</b> im Obergeschoss neben der Treppe', false, 'gaeste.local:8080');
const ago = (h) => new Date(Date.now() - h * 36e5).toISOString();
const peer = (c, state, more) => ({ card: { ...c, version: '', paired: true }, state, last_ok: ago(0.05), waiting: 0, done: 0, total: 0, showing: 'Küche am Morgen', ...more });
const LOST = [{ id: 4, key: 'plan', label: 'Der Plan', at: ago(2), won_by: 'Flur' }, { id: 3, key: 'settings', label: 'Die Einstellungen', at: ago(27), won_by: 'einem anderen Rahmen' }];
const ERRORS = {
  not_allowed: [403, 'Der andere Rahmen hat ein älteres Programm. Öffne ihn, geh zu Gerät, Zweiter Rahmen, und tippe auf „Verbinden erlauben“.'],
  not_found: [404, 'Dort wurde kein Rahmen gefunden.'], unreachable: [502, 'Der andere Rahmen antwortet nicht. Ist er eingeschaltet und im selben WLAN?'],
  too_many: [429, 'Der andere Rahmen zeigt gerade keine neue Zahl. Versuche es in einer Stunde noch einmal oder starte ihn neu.'], needs_update: [409, 'Die beiden Rahmen haben verschiedene Programmversionen. Bitte aktualisiere erst beide.'],
  no_space: [507, 'Auf der Speicherkarte ist zu wenig Platz. Es wurde nichts geändert.'], not_trusted: [502, 'Der andere Rahmen konnte sich nicht ausweisen. Es wurde nichts geändert.'],
  busy: [503, 'Einer der Rahmen wird gerade schon verbunden. Bitte warte kurz.'], expired: [410, 'Die Zahl gilt nicht mehr. Bitte beginne noch einmal von vorn.'],
};
const error = (code, more) => [ERRORS[code][0], { code, message: ERRORS[code][1], ...more }];
const wait = (ms) => new Promise((r) => { setTimeout(r, ms); });

let s;
let calls = [];
const waiting = () => ({ step: 'waiting', name: FLUR.name, takes_s: 30, until: new Date(Date.now() + 6e5).toISOString() });
const choose = () => ({ step: 'choose', id: FLUR.id, all: !!s.all, mine: { pages: 2, photos: 3 }, theirs: { pages: 5, photos: 40 }, name: FLUR.name });

export function set(q) {
  const old = calls;
  if (q.has('neustart')) { regal.forget(); return {}; }
  if (!q.has('stand')) return { calls: old };
  calls = []; regal.set(q);
  const what = q.get('stand');
  s = { peers: [], lost: q.get('streit') ? LOST.map((l) => ({ ...l })) : [], pairing: null, left: 3, start: 0, found: q.get('fund') || 'viele', fail: q.get('fehler'), what };
  const one = (state, more) => { s.peers = [peer(FLUR, state, more)]; };
  ({ regal: () => { s.peers = regal.peers(card, peer, q.get('nur')); }, gleich: () => one('same'), uebertragung: () => one('transferring', { done: 12, total: 40 }), abgleich: () => one('transferring', { showing: null }),
    wlan: () => one('same', { way: 'wifi' }), internet: () => one('same', { way: 'internet' }), 'internet-privat': () => one('same', { way: 'internet', held: 2 }), 'folgt-internet': () => { one('same', { mode: 'follow', way: 'internet' }); s.following = {}; },
    weg: () => one('unreachable', { last_ok: ago(20), waiting: 2 }), nie: () => one('unreachable', { last_ok: null, waiting: 1 }),
    'update-hier': () => one({ needs_update: { who: ME.id } }), 'update-dort': () => one({ needs_update: { who: FLUR.id } }, { waiting: 1 }),
    fremd: () => one('unknown'), platz: () => one('low_space'), drei: () => { s.peers = [peer(FLUR, 'same'), peer(LANG, 'unreachable', { last_ok: ago(50) })]; },
    gibtvor: () => one('same', { mode: 'lead', kept: q.get('grund') || undefined }), folgt: () => { one('same', { mode: 'follow', kept: q.get('grund') || undefined }); s.following = {}; },
    foto: () => { one('same', { mode: 'follow' }); s.following = { title: '' }; }, wartet: () => { one('same', { mode: 'follow' }); s.following = { waits: true }; }, eigenes: () => one('same', { mode: 'follow' }),
    beendet: () => { one('same', { mode: 'follow', paused: true }); s.following = { ended: true }; }, drueben: () => one('same', { mode: 'lead', ended: true }), umstellen: () => one('unreachable', { switching: 'lead' }),
    'vorgeben-weg': () => one('unreachable', { mode: 'lead', last_ok: ago(20) }), 'folgt-weg': () => { one('unreachable', { mode: 'follow', last_ok: ago(20) }); s.following = {}; },
    code: () => { s.pairing = waiting(); }, wahl: () => { s.all = true; s.pairing = choose(); }, haengt: () => { s.pairing = choose(); s.stumm = true; }, seins: () => one('same', { mode: 'lead', apart: true, way: 'wifi' }), 'seins-internet': () => one('same', { mode: 'lead', apart: true, way: 'internet' }), laeuft: () => { s.start = Date.now(); }, vorbereitung: () => { s.pairing = { step: 'joining', done: 0, total: 0 }; },
    gescheitert: () => { s.pairing = { step: 'failed', message: 'Auf der Speicherkarte ist zu wenig Platz. Es wurde nichts geändert.' }; } }[what] || (() => {}))();
  return { stand: what };
}
set(new URLSearchParams('stand=leer'));

function now() {
  if (s.start) {
    const done = Math.floor((Date.now() - s.start) / 300);
    if (done >= 40) { s.start = 0; s.pairing = null; s.peers = [...s.peers.filter((p) => p.card.id !== FLUR.id), peer(FLUR, 'same')]; } else s.pairing = { step: 'joining', done, total: 40 };
  }
  return { me: ME, peers: s.peers, lost: s.lost, pairing: s.pairing, may_look: regal.look, ask_look: regal.look === null && s.peers.some((p) => p.mode) };
}

/** Zusatz zu /api/status. */
export const following = () => (s.following ? { shown: { hash: 'aa', page: 'builtin', reason: { kind: 'default' }, since: ago(1) }, next: null, following: { id: FLUR.id, name: FLUR.name, title: 'Küche heute', since: ago(1), waits: false, ...s.following } } : {});

export async function answer(method, path, data, q) {
  const key = `${method} ${path}`;
  calls.push([key + (q.get('ask') ? '?ask=1' : ''), data, Date.now()]);
  if (s.what === 'alt') return [404, { message: 'not found' }];
  if (s.what === 'fehler') return [500, { code: 'internal', message: 'Der Rahmen konnte das nicht ausführen.' }];
  if (key === 'GET /api/frames') return now();
  const shelf = await regal.answer(key, path, data, q);
  if (shelf) return shelf;
  if (s.fail && method !== 'GET' && !path.endsWith('/search')) { const code = s.fail; s.fail = null; await wait(400); return error(code); }
  if (key === 'POST /api/frames/search') {
    await wait(s.found === 'lange' ? 30000 : 3000);
    return { found: { viele: [FLUR, LANG], keiner: [], gleiche: [FLUR, { ...LANG, name: 'Flur' }], verbunden: [{ ...FLUR, paired: true }, LANG], lange: [FLUR] }[s.found] };
  }
  if (key === 'POST /api/frames/pair') { await wait(1200); if (data.addr === 'weg') return error('not_found'); if (data.addr === 'zu') return error('not_allowed'); s.left = 3; s.all = !data.apart; return s.pairing = waiting(); }
  if (key === 'DELETE /api/frames/pair') { now(); s.pairing = null; s.start = 0; return { message: 'Das Verbinden wurde abgebrochen.' }; }
  if (key === 'POST /api/frames/pair/code') {
    await wait(1500);
    if (data.code === '00000000' || !s.pairing) { s.pairing = null; return error('expired'); }
    if (data.code === '48271935') { if (s.all) return s.pairing = choose(); s.pairing = null; s.peers = [...s.peers.filter((p) => p.card.id !== FLUR.id), peer(FLUR, 'same', { mode: 'lead', apart: true, way: 'wifi' })]; return { step: 'done', id: FLUR.id, name: FLUR.name }; }
    if (--s.left > 0) return [400, { code: 'wrong_code', message: 'Die Zahl stimmt nicht. Schau noch einmal auf das andere Display.', left: s.left }];
    s.pairing = null;
    return [400, { code: 'wrong_code', message: 'Die Zahl war dreimal falsch. Bitte beginne noch einmal von vorn.', left: 0 }];
  }
  if (key === 'POST /api/frames/pair/keep') { s.start = Date.now(); return [202, now().pairing]; }
  const lost = /^\/api\/frames\/lost\/(\d+)/.exec(path);
  if (lost) {
    const before = s.lost.length;
    s.lost = s.lost.filter((l) => l.id !== Number(lost[1]));
    return before === s.lost.length ? [404, { code: 'not_found', message: 'Diese Fassung gibt es nicht mehr.' }] : { message: 'Erledigt.' };
  }
  if (path.endsWith('/mirror')) {
    await wait(600);
    if (s.stumm) return error('unreachable');
    let p = s.peers.find((x) => path.includes(x.card.id));
    if (!p && s.pairing?.step === 'choose') { s.pairing = null; s.peers = [p = peer(FLUR, 'same')]; }
    if (!p) return error('not_found');
    p.apart = data.mode === 'apart';
    if (p.apart) s.following = null; else if (data.mode === 'off') { p.paused = true; if (s.following) s.following.ended = true; } else { p.mode = data.mode; p.paused = false; s.following = data.mode === 'follow' ? {} : null; }
    return { message: 'ok' };
  }
  if (method === 'DELETE') { s.peers = s.peers.filter((p) => !path.endsWith(p.card.id)); return { message: 'Die Rahmen sind getrennt. Beide behalten alle Inhalte.' }; }
  return undefined;
}
