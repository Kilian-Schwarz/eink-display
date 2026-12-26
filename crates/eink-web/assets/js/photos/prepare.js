// Macht aus einer Datei vom Handy das, was der Rahmen speichert: höchstens 1600 Punkte lange Kante,
// richtig herum, JPEG oder PNG. Das Aufnahmedatum wird vorher aus den EXIF-Bytes gelesen.
const EDGE = 1600;
const MAX_BYTES = 10 * 1024 * 1024;

const HEIC = 'Dieses Foto ist im Format HEIC, das dein Browser nicht öffnen kann. ';
const heicText = () => HEIC + (/Android/.test(navigator.userAgent) ? 'Speichere in deiner Foto-App eine Kopie als JPEG und nimm diese.'
  : /Mac/.test(navigator.platform) ? 'Nimm dafür Safari, oder öffne es in „Vorschau“ und wähle „Ablage“ › „Exportieren“ › JPEG.'
    : 'Lade es direkt vom iPhone hoch oder speichere es als JPEG.');
const UNREADABLE = 'Diese Datei konnte nicht als Foto geöffnet werden. Nimm ein Foto im Format JPEG oder PNG.';

export const isIOS = () => /iP(hone|ad|od)/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);

/** EXIF aus JPEG oder HEIC: { orientation, takenAt }. Fehlt etwas, bleibt das Feld leer. */
export function readExif(bytes) {
  const out = { orientation: 1, takenAt: null };
  let at = -1;
  for (let i = 0; i + 8 < bytes.length; i++) {
    if (bytes[i] === 0x45 && bytes[i + 1] === 0x78 && bytes[i + 2] === 0x69 && bytes[i + 3] === 0x66 && !bytes[i + 4] && !bytes[i + 5] && (bytes[i + 6] === 0x49 || bytes[i + 6] === 0x4d)) { at = i + 6; break; }
  }
  if (at < 0) return out;
  try {
    const view = new DataView(bytes.buffer, bytes.byteOffset + at);
    const little = view.getUint16(0) === 0x4949;
    const u16 = (o) => view.getUint16(o, little);
    const u32 = (o) => view.getUint32(o, little);
    const ascii = (o, n) => String.fromCharCode(...new Uint8Array(view.buffer, view.byteOffset + o, n)).replace(/\0.*$/s, '');
    const ifd = (start) => {
      const tags = new Map();
      for (let i = 0, n = u16(start); i < n; i++) {
        const entry = start + 2 + i * 12;
        const type = u16(entry + 2);
        const count = u32(entry + 4);
        if (type === 2) tags.set(u16(entry), ascii(count > 4 ? u32(entry + 8) : entry + 8, count));
        else tags.set(u16(entry), type === 3 ? u16(entry + 8) : u32(entry + 8));
      }
      return tags;
    };
    const first = ifd(u32(4));
    out.orientation = first.get(0x0112) || 1;
    const exif = first.has(0x8769) ? ifd(first.get(0x8769)) : new Map();
    const text = exif.get(0x9003) || first.get(0x0132);
    const m = /^(\d{4}):(\d\d):(\d\d) (\d\d):(\d\d):(\d\d)/.exec(text || '');
    if (m && m[1] > '1970') {
      const [, y, mo, d, h, mi, s] = m;
      const offset = /^[+-]\d\d:\d\d$/.test(exif.get(0x9011) || '') ? exif.get(0x9011) : '';
      const date = new Date(`${y}-${mo}-${d}T${h}:${mi}:${s}${offset}`);
      if (!Number.isNaN(date.getTime())) out.takenAt = date.toISOString();
    }
  } catch { /* beschädigte Angaben halten das Foto nicht auf */ }
  return out;
}

export function isHeic(file, head) {
  const brand = String.fromCharCode(...head.slice(4, 12));
  return /^ftyp(hei[cxms]|hev[cx]|mif1|msf1)/.test(brand) || /image\/hei[cf]/.test(file.type) || /\.hei[cf]$/i.test(file.name);
}

async function decode(blob) {
  try {
    return await createImageBitmap(blob, { imageOrientation: 'from-image' });
  } catch {
    const src = URL.createObjectURL(blob);
    try {
      const img = new Image();
      img.src = src;
      await img.decode();
      if (!img.naturalWidth) throw new Error('leer');
      return img;
    } finally { URL.revokeObjectURL(src); }
  }
}

const canvasOf = (width, height) => Object.assign(document.createElement('canvas'), { width, height });
const toBlob = (canvas, type, quality) => new Promise((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error(UNREADABLE))), type, quality));
const free = (canvas) => { canvas.width = 0; canvas.height = 0; };

/** Halbiert schrittweise, das bleibt schärfer als ein einziger großer Sprung. */
function scaled(source, sw, sh, width, height) {
  let current = source;
  let w = sw;
  let h = sh;
  for (;;) {
    const nw = Math.max(width, Math.ceil(w / 2));
    const nh = Math.max(height, Math.ceil(h / 2));
    const next = canvasOf(nw, nh);
    const ctx = next.getContext('2d', { willReadFrequently: nw === width && nh === height });
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(current, 0, 0, w, h, 0, 0, nw, nh);
    if (current !== source) free(current);
    current = next; w = nw; h = nh;
    if (nw === width && nh === height) return next;
  }
}

/** Transparenz oder höchstens 256 Farben: dann bleibt PNG verlustfrei und klein. */
function wantsPng(canvas) {
  const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
  const colors = new Set();
  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] < 255) return true;
    if (colors.size <= 256) colors.add((data[i] << 16) | (data[i + 1] << 8) | data[i + 2]);
  }
  return colors.size <= 256;
}

async function encode(canvas, png) {
  if (png) {
    const blob = await toBlob(canvas, 'image/png');
    if (blob.size <= MAX_BYTES * 0.9) return blob;
  }
  // JPEG kennt keine Transparenz: Weiß darunter statt Schwarz.
  const ctx = canvas.getContext('2d');
  ctx.globalCompositeOperation = 'destination-over';
  ctx.fillStyle = '#fff';
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  return toBlob(canvas, 'image/jpeg', 0.9);
}

const named = (name, blob) => `${name.replace(/\.[^.]*$/, '') || 'foto'}.${blob.type === 'image/png' ? 'png' : 'jpg'}`;

/** { blob, name, takenAt }. Wirft Error mit einem Satz für Menschen. */
export async function prepare(file) {
  const head = new Uint8Array(await file.slice(0, 16).arrayBuffer());
  const heic = isHeic(file, head);
  const jpeg = head[0] === 0xff && head[1] === 0xd8;
  // HEIC legt die Angaben oft ans Ende, JPEG immer an den Anfang.
  const exif = jpeg || heic ? readExif(new Uint8Array(await file.slice(0, heic ? 40e6 : 256 * 1024).arrayBuffer())) : { orientation: 1, takenAt: null };
  let image;
  try { image = await decode(file); } catch { throw new Error(heic ? heicText() : UNREADABLE); }
  const sw = image.naturalWidth || image.width;
  const sh = image.naturalHeight || image.height;
  const factor = Math.min(1, EDGE / Math.max(sw, sh));
  try {
    if (jpeg && factor === 1 && exif.orientation === 1 && file.size <= MAX_BYTES) return { blob: file, name: named(file.name, { type: 'image/jpeg' }), takenAt: exif.takenAt };
    const canvas = scaled(image, sw, sh, Math.max(1, Math.round(sw * factor)), Math.max(1, Math.round(sh * factor)));
    const blob = await encode(canvas, !jpeg && !heic && wantsPng(canvas));
    free(canvas);
    return { blob, name: named(file.name, blob), takenAt: exif.takenAt };
  } finally { image.close?.(); }
}
