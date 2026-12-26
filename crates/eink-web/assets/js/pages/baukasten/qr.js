// QR-Code als Punktmuster (Bytes, Fehlerkorrektur M, Größe 1 bis 10: bis 213 Zeichen). Reine Rechnung nach ISO 18004.
const ECC = [0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26];
const BLOCKS = [0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5];
const rawBits = (v) => { let n = (16 * v + 128) * v + 64; if (v > 1) { const a = Math.floor(v / 7) + 2; n -= (25 * a - 10) * a - 55; if (v > 6) n -= 36; } return n; };
const room = (v) => Math.floor(rawBits(v) / 8) - ECC[v] * BLOCKS[v];
const mul = (a, b) => { let z = 0; for (let i = 7; i >= 0; i--) { z = (z << 1) ^ ((z >>> 7) * 0x11d); z ^= ((b >>> i) & 1) * a; } return z; };
function divisor(degree) {
  const out = Array(degree).fill(0); out[degree - 1] = 1;
  let root = 1;
  for (let i = 0; i < degree; i++) { for (let j = 0; j < degree; j++) { out[j] = mul(out[j], root); if (j + 1 < degree) out[j] ^= out[j + 1]; } root = mul(root, 2); }
  return out;
}
function remainder(data, div) {
  const out = div.map(() => 0);
  for (const b of data) { const f = b ^ out.shift(); out.push(0); div.forEach((c, i) => { out[i] ^= mul(c, f); }); }
  return out;
}

/** Quadratische Tabelle aus true (schwarz) und false, ohne den weißen Rand. null: zu lang. */
export function qrModules(text) {
  const bytes = [...new TextEncoder().encode(text)];
  let v = 1;
  while (v <= 10 && 4 + (v < 10 ? 8 : 16) + bytes.length * 8 > room(v) * 8) v++;
  if (v > 10) return null;
  const bits = [];
  const put = (value, n) => { for (let i = n - 1; i >= 0; i--) bits.push((value >>> i) & 1); };
  put(4, 4); put(bytes.length, v < 10 ? 8 : 16); for (const b of bytes) put(b, 8);
  const full = room(v) * 8;
  put(0, Math.min(4, full - bits.length)); put(0, (8 - (bits.length % 8)) % 8);
  for (let pad = 0xec; bits.length < full; pad ^= 0xec ^ 0x11) put(pad, 8);
  const data = Array.from({ length: bits.length / 8 }, (_, i) => bits.slice(i * 8, i * 8 + 8).reduce((a, b) => a * 2 + b, 0));

  const raw = Math.floor(rawBits(v) / 8); const count = BLOCKS[v]; const short = count - (raw % count); const len = Math.floor(raw / count); const div = divisor(ECC[v]);
  const blocks = [];
  for (let i = 0, k = 0; i < count; i++) { const part = data.slice(k, k += len - ECC[v] + (i < short ? 0 : 1)); const ecc = remainder(part, div); if (i < short) part.push(null); blocks.push([...part, ...ecc]); }
  const words = [];
  for (let i = 0; i < blocks[0].length; i++) for (const b of blocks) if (b[i] !== null) words.push(b[i]);

  const n = v * 4 + 17;
  const on = Array.from({ length: n }, () => Array(n).fill(false)); const fixed = on.map((r) => r.slice());
  const set = (x, y, value) => { on[y][x] = value; fixed[y][x] = true; };
  for (let i = 0; i < n; i++) { set(6, i, i % 2 === 0); set(i, 6, i % 2 === 0); }
  const finder = (cx, cy) => { for (let dy = -4; dy <= 4; dy++) for (let dx = -4; dx <= 4; dx++) { const d = Math.max(Math.abs(dx), Math.abs(dy)); const x = cx + dx; const y = cy + dy; if (x >= 0 && x < n && y >= 0 && y < n) set(x, y, d !== 2 && d !== 4); } };
  finder(3, 3); finder(n - 4, 3); finder(3, n - 4);
  const spots = [];
  if (v > 1) { const a = Math.floor(v / 7) + 2; const step = Math.ceil((v * 4 + 4) / (a * 2 - 2)) * 2; spots.push(6); for (let p = n - 7; spots.length < a; p -= step) spots.splice(1, 0, p); }
  spots.forEach((x, i) => spots.forEach((y, j) => { const e = spots.length - 1; if ((i === 0 && j === 0) || (i === 0 && j === e) || (i === e && j === 0)) return; for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) set(x + dx, y + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1); }));
  const format = (mask) => {
    let r = mask; for (let i = 0; i < 10; i++) r = (r << 1) ^ ((r >>> 9) * 0x537); // M = 00
    const f = ((mask << 10) | r) ^ 0x5412; const bit = (i) => ((f >>> i) & 1) === 1;
    for (let i = 0; i <= 5; i++) set(8, i, bit(i));
    set(8, 7, bit(6)); set(8, 8, bit(7)); set(7, 8, bit(8));
    for (let i = 9; i < 15; i++) set(14 - i, 8, bit(i));
    for (let i = 0; i < 8; i++) set(n - 1 - i, 8, bit(i));
    for (let i = 8; i < 15; i++) set(8, n - 15 + i, bit(i));
    set(8, n - 8, true);
  };
  format(0);
  if (v > 6) { let r = v; for (let i = 0; i < 12; i++) r = (r << 1) ^ ((r >>> 11) * 0x1f25); const f = (v << 12) | r; for (let i = 0; i < 18; i++) { const a = n - 11 + (i % 3); const b = Math.floor(i / 3); const value = ((f >>> i) & 1) === 1; set(a, b, value); set(b, a, value); } }
  let i = 0;
  for (let right = n - 1; right >= 1; right -= 2) {
    if (right === 6) right = 5;
    for (let vert = 0; vert < n; vert++) for (let j = 0; j < 2; j++) { const x = right - j; const y = ((right + 1) & 2) === 0 ? n - 1 - vert : vert; if (!fixed[y][x] && i < words.length * 8) { on[y][x] = ((words[i >>> 3] >>> (7 - (i & 7))) & 1) === 1; i++; } }
  }
  const MASKS = [(x, y) => (x + y) % 2, (x, y) => y % 2, (x) => x % 3, (x, y) => (x + y) % 3, (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2, (x, y) => ((x * y) % 2) + ((x * y) % 3), (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2, (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2];
  const flip = (m) => { for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (!fixed[y][x] && MASKS[m](x, y) === 0) on[y][x] = !on[y][x]; };
  let best = 0; let least = Infinity;
  for (let m = 0; m < 8; m++) { flip(m); format(m); const p = penalty(on); if (p < least) { least = p; best = m; } flip(m); }
  flip(best); format(best);
  return on;
}
function penalty(on) {
  const n = on.length; let sum = 0; let dark = 0;
  const line = (get) => { let run = 1; for (let i = 1; i <= n; i++) { if (i < n && get(i) === get(i - 1)) run++; else { if (run >= 5) sum += run - 2; run = 1; } } const s = Array.from({ length: n }, (_, i) => (get(i) ? '1' : '0')).join(''); for (const p of ['10111010000', '00001011101']) for (let k = s.indexOf(p); k >= 0; k = s.indexOf(p, k + 1)) sum += 40; };
  for (let y = 0; y < n; y++) { line((x) => on[y][x]); line((x) => on[x][y]); for (let x = 0; x < n; x++) { if (on[y][x]) dark++; if (x && y && on[y][x] === on[y - 1][x] && on[y][x] === on[y][x - 1] && on[y][x] === on[y - 1][x - 1]) sum += 3; } }
  return sum + Math.floor(Math.abs((dark * 20) / (n * n) - 10)) * 10;
}

/** Wenige Rechtecke statt vieler Punkte: { x, y, w, h } in Modulen. Zusammen genau die schwarzen Punkte. */
export function qrBlocks(modules) {
  const n = modules.length; const left = modules.map((r) => r.slice()); const out = [];
  for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
    if (!left[y][x]) continue;
    let best = null;
    for (let w = 1; x + w <= n && modules[y][x + w - 1]; w++) { let h = 1; while (y + h < n && modules[y + h].slice(x, x + w).every(Boolean)) h++; let gain = 0; for (let j = 0; j < h; j++) for (let i = 0; i < w; i++) if (left[y + j][x + i]) gain++; if (!best || gain > best.gain) best = { x, y, w, h, gain }; }
    for (let j = 0; j < best.h; j++) for (let i = 0; i < best.w; i++) left[y + j][x + i] = false;
    out.push({ x, y, w: best.w, h: best.h });
  }
  return out;
}

const escape = (s) => String(s).replace(/([\\;,:"])/g, '\\$1');
/** Text, den Handys als WLAN verstehen. Ohne Passwort: offenes Netz. */
export const wifiText = ({ ssid, password, hidden }) => `WIFI:T:${password ? 'WPA' : 'nopass'};S:${escape(ssid)};${password ? `P:${escape(password)};` : ''}${hidden ? 'H:true;' : ''};`;
