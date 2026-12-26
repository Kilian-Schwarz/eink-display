// QR-Code als Bild am Bildschirm und auf Papier.
import { qrBlocks, qrModules } from '../pages/baukasten/qr.js';

/** Adresse des Rahmens in seinem eigenen WLAN. */
export const ADDRESS = 'http://10.42.0.1';

/** QR-Code als Bild, immer schwarz auf weiß mit Rand, auch im dunklen Design. */
export function qrImage(text, label) {
  const modules = qrModules(text);
  if (!modules) return null;
  const size = modules.length + 8;
  const make = (tag, attrs) => { const el = document.createElementNS('http://www.w3.org/2000/svg', tag); for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, v); return el; };
  const svg = make('svg', { viewBox: `0 0 ${size} ${size}`, role: 'img', 'aria-label': label, class: 'device-qr', 'shape-rendering': 'crispEdges' });
  svg.append(make('rect', { width: size, height: size, fill: '#fff' }));
  for (const b of qrBlocks(modules)) svg.append(make('rect', { x: b.x + 4, y: b.y + 4, width: b.w, height: b.h, fill: '#000' }));
  return svg;
}
