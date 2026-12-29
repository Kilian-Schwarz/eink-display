// Unterwegs, aber im selben Netz: Die Seite kommt vom Server und spricht trotzdem direkt mit dem Rahmen, über einen
// WebRTC-Datenkanal. Alles hier ist Zugabe: Geht es nicht, läuft jede Anfrage wie sonst über den Server.
import { at, far, remote } from './basis.js';

const [HEAD, PIECE, END, ABORT, ROOM] = [1, 2, 3, 4, 5]; // Art der Nachricht, siehe eink-direkt
const SIZE = 16384; // Inhalt je Nachricht
const START = 128 * 1024; // so viel darf jede Anfrage schicken, ohne dass der Rahmen zugestimmt hat
const FULL = 256 * 1024; // mehr legen wir dem Browser nicht auf Vorrat hin
const LARGEST = 12 << 20;
const AT_ONCE = 6; // der Rahmen erlaubt acht
const PICTURES = 3;
const OPENING = 6000;
const SILENT = 4000;
const DOUBT = { picture: 1500, other: 2500 }; // So lange darf die Leitung ganz schweigen, dann fragt Lesendes auch den Server.
const GRACE = 1000;
const RENEW = 60000;
const HIDDEN = 30000;
const WAIT = [3000, 15000, 60000, 300000, 900000]; // Nach einem Abriss von vorn, sonst ab einer Minute.

/** done: Der Rahmen kann die ganze Anfrage bekommen haben. stalled: Es bewegte sich zu lange nichts. */
class Lost extends Error {
  constructor(text, { done = false, stalled = false } = {}) { super(text); Object.assign(this, { name: 'Lost', done, stalled }); }
}
const aborted = () => new DOMException('aborted', 'AbortError');
const text = new TextEncoder();

/** Aus dem eigenen Angebot nur, was der Rahmen braucht. */
export function offered(sdp) {
  const find = (pattern) => pattern.exec(sdp)?.[1] ?? '';
  return { ufrag: find(/^a=ice-ufrag:(\S+)/m), pwd: find(/^a=ice-pwd:(\S+)/m), abdruck: find(/^a=fingerprint:sha-256 (\S+)/im).replaceAll(':', '').toLowerCase() };
}
/** Die Antwort als SDP nach fester Vorlage; nichts Ungeprüftes kommt hinein. */
export function answered(v, mid = '0') {
  const good = /^[0-9a-f]{16}$/.test(v?.id) && /^[\w+/]{4,64}$/.test(v.ufrag) && /^[\w+/]{22,128}$/.test(v.pwd) && /^[0-9a-f]{64}$/.test(v.abdruck) && /^\w{1,16}$/.test(mid)
    && Array.isArray(v.adressen) && v.adressen.length > 0 && v.adressen.length <= 8;
  const places = good && v.adressen.map((a) => /^(?:(\d{1,3}(?:\.\d{1,3}){3})|\[([0-9a-f:]{2,39})\]):(\d{4,5})$/.exec(a));
  if (!places || !places.every(Boolean)) throw new Lost('answer');
  return ['v=0', 'o=- 1 1 IN IP4 0.0.0.0', 's=-', 't=0 0', 'a=ice-lite', `a=group:BUNDLE ${mid}`,
    'm=application 9 UDP/DTLS/SCTP webrtc-datachannel', 'c=IN IP4 0.0.0.0', `a=mid:${mid}`, `a=ice-ufrag:${v.ufrag}`, `a=ice-pwd:${v.pwd}`,
    `a=fingerprint:sha-256 ${v.abdruck.toUpperCase().match(/../g).join(':')}`, 'a=setup:passive', 'a=sctp-port:5000', `a=max-message-size:${SIZE + 5}`,
    ...places.map(([, four, six, port], i) => `a=candidate:${i + 1} 1 udp ${2130706431 - i} ${four || six} ${port} typ host`), 'a=end-of-candidates', ''].join('\r\n');
}

const pictureType = (b) => ([0x89, 0x50, 0x4e, 0x47].every((x, i) => b[i] === x) ? 'image/png' : [0xff, 0xd8, 0xff].every((x, i) => b[i] === x) ? 'image/jpeg' : '');
/** Baut dieselbe Antwort, die der Server aus der des Rahmens gemacht hätte. */
async function response(head, parts) {
  const headers = { 'Content-Type': 'application/json' };
  if (head.s === 204) return new Response(null, { status: 204, headers });
  if (head.s === 200 || head.s === 201) {
    if (/^image\//.test(head.t)) headers['Content-Type'] = pictureType(new Uint8Array(await new Blob(parts.slice(0, 4)).arrayBuffer()));
    if (!headers['Content-Type']) throw new Lost('picture', { done: true });
    return new Response(new Blob(parts, { type: headers['Content-Type'] }), { status: head.s, headers });
  }
  if (Number.isInteger(head.r)) headers['Retry-After'] = String(head.r);
  if (!(head.s >= 400 && head.s <= 499) && head.s !== 503) return new Response('{"code":"falsche_antwort"}', { status: 502, headers });
  // Ein Code des Rahmens darf nie wie einer des Servers wirken.
  let said = null;
  try { said = JSON.parse(await new Blob(parts).text()); } catch { /* dann ohne */ }
  return new Response(JSON.stringify({ code: 'rahmen', rahmen: said?.code, message: said?.message }), { status: head.s, headers });
}

/** Eine stehende Verbindung. ended(line) meldet genau einmal ihr Ende. */
export class Line {
  constructor(pc, channel, { id = '', ended = () => {}, changed = () => {} } = {}) {
    Object.assign(this, { pc, channel, id, ended, changed, closed: false, doubted: false, heard: 0, born: Date.now(), nr: 0, calls: new Map(), queue: [], pictures: 0, low: new Set(), buffered: 0 });
    channel.bufferedAmountLowThreshold = FULL / 2;
    channel.onbufferedamountlow = () => this.wake();
    channel.onmessage = (event) => { try { this.hear(event.data); } catch { this.close(); } };
    channel.onclose = channel.onerror = () => this.close();
    pc.oniceconnectionstatechange = () => { if (['failed', 'closed'].includes(pc.iceConnectionState)) this.close(); else changed(); };
  }

  get good() { return !this.closed && !this.doubted && this.channel.readyState === 'open' && !['disconnected', 'failed', 'closed'].includes(this.pc.iceConnectionState); }

  close() {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.watch);
    try { this.pc.close(); } catch { /* schon zu */ }
    for (const wait of this.queue.splice(0)) wait.fail(new Lost('closed'));
    for (const call of [...this.calls.values()]) call.fail(new Lost('closed', { done: call.done }));
    this.wake();
    this.ended(this);
  }

  /** Der Server hat geantwortet, hier kam nichts. Schreibendes, das noch läuft, behält seine Zeit: Ob es ankam, weiß nur der Rahmen. */
  doubt() {
    this.doubted = true;
    if ([...this.calls.values()].some((x) => x.writes)) this.changed(); else this.close();
  }

  wake() { for (const go of [...this.low]) go(); }

  /** Bewegt sich nichts und ist der Weg gestört, gilt er als weg. */
  look() {
    const now = Date.now();
    const buffered = this.channel.bufferedAmount;
    for (const call of [...this.calls.values()]) {
      if (buffered < this.buffered && !call.done) call.moved = now;
      if (now - call.moved >= SILENT && this.pc.iceConnectionState === 'disconnected') { this.close(); return; }
      if (call.stall && now - call.moved >= call.stall) { this.tell(ABORT, call.nr); call.fail(new Lost('stalled', { done: call.done, stalled: true })); }
    }
    this.buffered = buffered;
  }

  tell(kind, nr, content = new Uint8Array(0)) {
    if (this.closed || this.channel.readyState !== 'open') return false;
    const message = new Uint8Array(5 + content.length);
    message[0] = kind;
    new DataView(message.buffer).setUint32(1, nr);
    message.set(content, 5);
    try { this.channel.send(message); return true; } catch { this.close(); return false; }
  }

  hear(data) {
    this.heard = Date.now();
    const view = new DataView(data);
    const call = this.calls.get(view.getUint32(1));
    if (!call) return; // schon abgebrochen
    call.moved = Date.now();
    switch (view.getUint8(0)) {
      case HEAD:
        if (call.head) throw new Lost('head');
        call.head = JSON.parse(new TextDecoder().decode(new Uint8Array(data, 5)));
        if (!Number.isInteger(call.head?.s)) throw new Lost('head');
        return;
      case PIECE:
        call.size += data.byteLength - 5;
        if (!call.head || call.size > LARGEST) throw new Lost('piece');
        call.parts.push(new Uint8Array(data, 5));
        return;
      case END:
        if (!call.head || (call.head.l !== undefined && call.head.l !== call.size)) throw new Lost('end');
        call.finish();
        return;
      case ABORT: call.fail(new Lost('refused', { done: call.done })); return;
      case ROOM: call.room += view.getUint32(5); this.wake(); return;
      default: throw new Lost('kind');
    }
  }

  /** Platz unter den laufenden Anfragen. Bilder lassen allem anderen den Vortritt. Nach schnellem Rollen warten viele: Dann zählt, was zuletzt ins Bild kam. */
  next() {
    while (!this.closed && this.calls.size < AT_ONCE && this.queue.length) {
      let i = this.queue.findIndex((x) => !x.picture);
      if (i < 0) { if (this.pictures >= PICTURES) return; i = this.queue.length > 24 ? this.queue.length - 1 : 0; }
      this.queue.splice(i, 1)[0].go();
    }
  }

  /** body: Uint8Array oder Blob. Liefert eine Response oder wirft Lost oder AbortError. */
  ask(path, { method = 'GET', type, body, signal, onProgress, stall = 0, picture = false } = {}) {
    return new Promise((resolve, reject) => {
      if (signal?.aborted) { reject(aborted()); return; }
      if (this.closed) { reject(new Lost('closed')); return; }
      const call = { picture, writes: method !== 'GET', stall, room: START, moved: 0, head: null, parts: [], size: 0, over: false, done: false };
      const settle = (then) => {
        if (call.over) return;
        call.over = true;
        signal?.removeEventListener('abort', stop);
        this.queue = this.queue.filter((x) => x !== call);
        if (this.calls.delete(call.nr) && picture) this.pictures--;
        if (!this.calls.size) { clearInterval(this.watch); this.watch = 0; }
        this.wake();
        then();
        if (this.doubted && !this.closed) this.doubt(); else this.next();
      };
      const stop = () => { if (call.nr) this.tell(ABORT, call.nr); call.fail(aborted()); };
      call.fail = (error) => settle(() => reject(error));
      call.finish = () => {
        if (!call.done) this.tell(ABORT, call.nr); // Antwort vor dem Ende der Anfrage: Der Rest interessiert nicht mehr.
        // Der Rahmen kennt die Sitzung nicht mehr. Ausgeführt ist nichts; was los ist, sagt der Server.
        if (call.head.s === 401) { call.fail(new Lost('unknown')); this.close(); return; }
        settle(() => resolve(response(call.head, call.parts)));
      };
      call.go = () => {
        call.nr = ++this.nr;
        call.moved = Date.now();
        this.calls.set(call.nr, call);
        if (picture) this.pictures++;
        this.watch ||= setInterval(() => this.look(), 500);
        this.send(call, path, { method, type, body, onProgress }).catch(() => call.fail(new Lost('unreadable', { done: call.done })));
      };
      signal?.addEventListener('abort', stop);
      this.queue.push(call);
      this.next();
    });
  }

  async send(call, path, { method, type, body, onProgress }) {
    const size = body ? body.size ?? body.length : 0;
    this.tell(HEAD, call.nr, text.encode(JSON.stringify({ m: method, p: path, ...(body && { t: type, l: size }) })));
    let block = new Uint8Array(0);
    for (let sent = 0, from = 0; sent < size;) {
      while (!call.over && (call.room <= 0 || this.channel.bufferedAmount >= FULL)) await new Promise((go) => { const once = () => { this.low.delete(once); go(); }; this.low.add(once); });
      if (call.over) return;
      if (sent - from >= block.length) {
        from = sent;
        // Stückweise lesen: Ein Foto am Stück wäre auf alten Handys zu viel Speicher.
        const part = body instanceof Blob ? new Uint8Array(await body.slice(from, from + START).arrayBuffer()) : body;
        if (!part.length) throw new Lost('empty');
        block = part;
        if (call.over) return;
      }
      const piece = block.subarray(sent - from, sent - from + Math.min(SIZE, call.room));
      if (!this.tell(PIECE, call.nr, piece)) return;
      sent += piece.length;
      call.room -= piece.length;
      onProgress?.(Math.max(0, sent - this.channel.bufferedAmount) / size);
    }
    if (call.over) return;
    call.done = true; // Vor dem Senden: Ab hier kann die Änderung angekommen sein.
    this.tell(END, call.nr);
  }
}

/** Verabredet eine Verbindung über den Server. Wirft, wenn sie nicht nach sechs Sekunden steht. */
async function open(hooks) {
  const pc = new RTCPeerConnection();
  const control = new AbortController();
  let timer;
  const late = new Promise((_, reject) => { timer = setTimeout(() => { control.abort(); reject(new Lost('late')); }, OPENING); });
  try {
    const channel = pc.createDataChannel('eink', { negotiated: true, id: 0, ordered: true });
    channel.binaryType = 'arraybuffer';
    const ready = new Promise((resolve, reject) => { channel.onopen = resolve; channel.onclose = channel.onerror = () => reject(new Lost('closed')); });
    ready.catch(() => {});
    const arrange = async () => {
      await pc.setLocalDescription(await pc.createOffer());
      const { sdp } = pc.localDescription;
      const said = await fetch(`${far.base}/direkt`, { method: 'POST', credentials: 'same-origin', cache: 'no-store', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(offered(sdp)), signal: control.signal });
      if (!said.ok) throw new Lost('refused');
      const answer = await said.json();
      await pc.setRemoteDescription({ type: 'answer', sdp: answered(answer, /^a=mid:(\S+)/m.exec(sdp)?.[1]) });
      await ready;
      return new Line(pc, channel, { id: answer.id, ...hooks });
    };
    return await Promise.race([arrange(), late]);
  } catch (error) { pc.close(); throw error; } finally { clearTimeout(timer); }
}

let line = null;
let opening = null;
let again = 0;
let renewing = 0;
let resting = 0;
let step = 2;
let shaky = false;
let listening = false;
/**
 * most: Größeres geht über den Server. Am Pi Zero gemessen dauerten 2,3 MB direkt 6 s, über den Server 1 bis 2 s.
 * Die Ursache (der Rahmen verlor bei Stau jedes 33. Paket) ist behoben; die Grenze fällt erst nach einer neuen Messung dort.
 * 'change', sobald on wechselt. fetch und upload sind an, solange die Verbindung taugt, sonst nehmen sie den Server. */
export const direct = Object.assign(new EventTarget(), { on: false, most: 256 << 10 });

function show() {
  const on = !!line?.good;
  if (direct.on === on) return;
  direct.on = on;
  direct.dispatchEvent(new Event('change'));
}
function later() {
  clearTimeout(again);
  again = setTimeout(() => { again = 0; connect(); }, WAIT[step]);
  step = Math.min(step + 1, WAIT.length - 1);
}
function gone(old) {
  if (line !== old) return;
  line = null;
  clearInterval(renewing);
  show();
  // Nach dem ersten Abriss rasch wieder; reißt es gleich noch einmal, werden die Pausen länger.
  const quick = Date.now() - old.born < RENEW;
  if (old.refused) step = Math.max(step, 2); else if (!quick || !shaky) step = 0;
  shaky = quick;
  if (!document.hidden) later();
}
/** Ohne Verlängerung schließt der Rahmen: So wirken Abmelden, Pause und Sperre des Servers auch hier. */
async function renew() {
  const mine = line;
  if (!mine || (document.hidden && !mine.calls.size)) return;
  const said = await fetch(`${far.base}/direkt/${mine.id}/weiter`, { method: 'POST', credentials: 'same-origin', cache: 'no-store', headers: { 'Content-Type': 'application/json' }, signal: AbortSignal.timeout(15000) }).catch(() => null);
  if (!said || said.ok) return; // Server gerade weg: Die Frist läuft am Rahmen.
  const { code } = await said.json().catch(() => ({}));
  if ([401, 403, 404].includes(said.status) || code === 'pause') { mine.refused = true; mine.close(); }
}
function connect() {
  if (line || opening || document.hidden || !far.direkt) return;
  clearTimeout(again);
  again = 0;
  opening = open({ ended: gone, changed: show }).then((l) => {
    if (l.closed || document.hidden) { l.close(); if (!document.hidden) later(); return; }
    line = l;
    times.near = { ms: 0, n: 0 };
    slowSince = 0;
    renewing = setInterval(renew, RENEW);
    show();
  }, later).finally(() => { opening = null; });
}
function rest() {
  clearTimeout(resting);
  if (!document.hidden) { if (!line) { step = Math.min(step, 2); connect(); } return; }
  // Verdeckt braucht die Seite nichts; eine laufende Übertragung darf fertig werden.
  resting = setTimeout(() => { if (line?.calls.size) rest(); else line?.close(); }, HIDDEN);
}

/** Im Hintergrund versuchen; darf beliebig oft gerufen werden. Die Seite wartet nie darauf. */
direct.start = () => {
  if (!remote || !far.direkt || typeof globalThis.RTCPeerConnection !== 'function') return;
  if (!listening) {
    listening = true;
    document.addEventListener('visibilitychange', rest);
    addEventListener('online', () => { step = Math.min(step, 2); connect(); });
    addEventListener('pagehide', () => line?.close());
    addEventListener('pageshow', (event) => { if (event.persisted) connect(); });
  }
  if (!again) connect();
};

const direkt = (path) => (line?.good && at(path) !== path ? line : null);
/**
 * Lesendes auf dem direkten Weg. Schweigt die ganze Leitung zu lange, ohne dass der Browser sie für gestört hält, geht dieselbe
 * Frage nebenher über den Server; die erste brauchbare Antwort zählt. Arbeitet der Rahmen nur langsam, aber hörbar, bleibt es bei einer.
 */
function ask(now, path, { method = 'GET', body, signal, ...init }, picture = false) {
  const [here, there] = [new AbortController(), new AbortController()];
  signal?.addEventListener('abort', () => { here.abort(); there.abort(); }, { once: true });
  return new Promise((resolve, reject) => {
    const begun = Date.now();
    let asked = 0;
    let lost = null; // Direkt ging es nicht.
    let said = null; // Der Server hat nichts Brauchbares gesagt.
    let watch = 0;
    const end = (then, value) => { clearInterval(watch); then(value); };
    const server = () => {
      if (asked) return;
      asked = Date.now();
      fetch(at(path), { ...init, method, body, signal: there.signal }).then((response) => {
        if (!response.ok && !lost) { said = () => end(resolve, response); return; }
        end(resolve, response);
        if (lost || now.closed) return;
        setTimeout(() => { here.abort(); if (now.heard < asked && !now.closed) now.doubt(); }, now.heard < asked ? GRACE : 0);
      }, (error) => { if (lost) end(reject, error); else said = () => end(reject, error); });
    };
    now.ask(path, { method, signal: here.signal, picture, ...(body !== undefined && { type: 'application/json', body: text.encode(body) }) }).then((response) => {
      end(resolve, response);
      there.abort();
    }, (error) => {
      lost = error;
      if (signal?.aborted) end(reject, error); else if (said) said(); else server();
    });
    watch = setInterval(() => { if (Date.now() - Math.max(begun, now.heard) >= (picture ? DOUBT.picture : DOUBT.other)) { clearInterval(watch); server(); } }, 250);
  });
}
/** Wie fetch(at(path), init). init.again: darf notfalls zweimal ankommen; beim Lesen immer. */
direct.fetch = async (path, { again: twice, ...init } = {}) => {
  const now = direkt(path);
  if (now && init.signal?.aborted) throw aborted();
  if (now && (twice || (init.method || 'GET') === 'GET')) return ask(now, path, init);
  if (now) {
    const { method, body, signal } = init;
    try {
      return await now.ask(path, { method, signal, ...(body !== undefined && { type: 'application/json', body: text.encode(body) }) });
    } catch (error) {
      // Nie doppelt schreiben: Über den Server nur, was der Rahmen sicher nicht ganz bekommen hat.
      if (signal?.aborted || error.done) throw error;
    }
  }
  return fetch(at(path), init);
};
/** Formular mit Dateien. null: Es ist sicher nichts angekommen, der Server soll es nehmen. Sonst wie direct.fetch. */
direct.upload = async (path, form, { signal, onProgress, stall } = {}) => {
  const now = direkt(path);
  if (!now) return null;
  try {
    const packed = new Response(form);
    const type = packed.headers.get('Content-Type');
    const body = await packed.blob();
    if (body.size > direct.most) return null;
    return await now.ask(path, { method: 'POST', type, body, signal, onProgress, stall });
  } catch (error) {
    if (signal?.aborted || error.done) throw error;
    return null;
  }
};

// --- Bilder: Die Seite darf nur eigene Adressen und Blobs zeigen, darum kommen sie als Blob. Reihe und Merken macht bilder.js. ---
const SMALL = 200 << 10; // Nur Vorschaubilder sind untereinander vergleichbar.
const times = { near: { ms: 0, n: 0 }, server: { ms: 0, n: 0 } };
let slowSince = 0;
function took(way, ms) { const x = times[way]; x.ms = x.n ? x.ms * 0.8 + ms * 0.2 : ms; x.n++; }
/** Direkt messbar langsamer? Dann für eine Minute über den Server, danach ein neuer Vergleich. */
function slower() {
  if (slowSince && Date.now() - slowSince > RENEW) { slowSince = 0; times.near = { ms: 0, n: 0 }; }
  if (!slowSince && times.near.n >= 6 && times.server.n >= 4 && times.near.ms > 150 && times.near.ms > times.server.ms * 1.5) slowSince = Date.now();
  return !!slowSince;
}
/** Nehmen Bilder gerade den direkten Weg? */
Object.defineProperty(direct, 'near', { get: () => !!line?.good && !slower() });
/** Ein Bild auf dem gerade besseren Weg: { blob } oder { status, code, after }. Wirft nur bei Netzfehler und Abbruch. */
direct.picture = async (path, { signal } = {}) => {
  const now = direct.near ? direkt(path) : null;
  const begun = Date.now();
  const init = { method: 'GET', credentials: 'same-origin', signal };
  const said = now ? await ask(now, path, init, true) : await fetch(at(path), init);
  const { status } = said;
  if (!said.ok) {
    const { code } = await said.json().catch(() => ({})) ?? {};
    return { status, code, after: Number(said.headers.get('Retry-After')) || 0 };
  }
  const blob = await said.blob();
  if (!blob.type.startsWith('image/')) return { status: 502, code: 'falsche_antwort' };
  if (blob.size <= SMALL) took(now ? 'near' : 'server', Date.now() - begun);
  return { blob };
};
