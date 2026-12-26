// Schreibt crop.json aus der Formel der Oberfläche:
// `node crates/eink-render/tests/data/crop.mjs`, nach jeder Änderung an crop.js.
import { writeFileSync } from 'node:fs';
import { cropRect } from '../../../eink-web/assets/js/photos/crop.js';

const cases = [];
for (const [w, h] of [[1600, 960], [1200, 1600], [1000, 1000], [3000, 700], [333, 777], [120, 90]]) {
  for (const [bw, bh] of [[800, 480], [480, 800], [300, 300], [800, 90], [57, 211]]) {
    for (const focus of [null, { x: 0, y: 0 }, { x: 1, y: 1 }, { x: 0.3, y: 0.8 }, { x: 0.55, y: 0.45 }]) {
      const r = cropRect(w, h, bw / bh, focus);
      cases.push({ image: [w, h], box: [bw, bh], focus: focus && [focus.x, focus.y], crop: [r.x, r.y, r.w, r.h] });
    }
  }
}
writeFileSync(new URL('crop.json', import.meta.url), `[\n${cases.map((c) => JSON.stringify(c)).join(',\n')}\n]\n`);
