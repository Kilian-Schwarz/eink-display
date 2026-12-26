// WLAN-Code auf der Seite. Solange der Rahmen kein eigenes QR-Element zeichnet, entsteht er aus Rechtecken.
import { qrBlocks, qrModules, wifiText } from './qr.js';

const part = (el, i, x, y, w, h, fill, z) => ({ id: `${el.id}--${i}`, type: 'shape', x, y, width: w, height: h, rotation: 0, zIndex: z, locked: true, visible: true, groupId: `qr-${el.id}`, properties: { fill, stroke: fill, strokeWidth: 0, rx: 0, ry: 0, qrOf: el.id } });
/** Zeichnet alle WLAN-Felder neu. Alte Punkte verschwinden, das Feld selbst bleibt mit seinen Angaben stehen. */
export function drawQr(elements) {
  const out = [];
  for (const el of elements) {
    if (el.properties?.qrOf) continue;
    out.push(el);
    if (el.type !== 'widget_qr') continue;
    const wifi = el.properties.wifi || {};
    const modules = wifi.ssid ? qrModules(wifiText(wifi)) : null;
    const size = Math.min(el.width, el.height); const z = el.zIndex || 0;
    out.push(part(el, 0, Math.round(el.x), Math.round(el.y), Math.round(size), Math.round(size), '#FFFFFF', z));
    if (!modules) continue;
    const k = Math.floor(size / (modules.length + 4)); const from = Math.floor((size - k * modules.length) / 2);
    qrBlocks(modules).forEach((b, i) => out.push(part(el, i + 1, Math.round(el.x) + from + b.x * k, Math.round(el.y) + from + b.y * k, b.w * k, b.h * k, '#000000', z)));
  }
  return out;
}
/** Ohne die einzelnen Punkte, für Listen und Fragen. */
export const withoutQr = (elements) => elements.filter((el) => !el.properties?.qrOf);
