// Arbeitsfläche: das Panelbild vom Rahmen, darüber unsichtbare Trefferflächen, Auswahlrahmen, Griffe und Linien.
// Gezeichnet wird hier kein Inhalt: Bis das neue Bild da ist, wandert ein Ausschnitt des alten mit. Einzige Ausnahme ist
// frisch getippter Text.
import { fill, h } from '../core/dom.js';
import { panelView } from '../core/panel.js';
import { bounds, guidesFor, move, overlaps, pointerAngle, resize, rotateTo, snapEdge, snapMove, union } from './geometry.js';
import { kindOf } from './catalog.js';
import { isVisible, paintOrder } from './model.js';
import { t } from '../core/sprache.js';

const HANDLES = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'];
const place = (node, el, scale) => { for (const [k, v] of [['left', el.x], ['top', el.y], ['width', el.width], ['height', el.height]]) node.style.setProperty(k, `${v * scale}px`); node.style.setProperty('transform', el.rotation ? `rotate(${el.rotation}deg)` : 'none'); };
const boxStyle = (node, b, scale) => { for (const [k, v] of [['left', b.x], ['top', b.y], ['width', b.w], ['height', b.h]]) node.style.setProperty(k, `${v * scale}px`); };

/**
 * ed liefert: elements(), canvas(), selection (Set), multi(), grid(), name(el), problem(id)
 *   select(ids, { add }), commit(elements), editText(id)
 */
export function createStage(ed) {
  const view = panelView({ alt: t('Page'), mode: 'bare' });
  const scroller = h('div', { class: 'pages-flaeche__rolle', role: 'group', aria: { label: t('Edit page. Press Tab to reach an element, Enter to select it and the arrow keys to move it.') } }, view);
  const hits = h('div', { class: 'pages-lage' });
  const ghosts = h('div', { class: 'pages-lage pages-lage--still' });
  const frame = h('div', { class: 'pages-lage pages-lage--still' });
  const lines = h('div', { class: 'pages-lage pages-lage--still' });
  view.overlay.append(hits, ghosts, frame, lines);
  let action = null; // laufendes Ziehen
  let zoomed = false;

  /* --- Vergrößerung --- */
  const fit = () => {
    const available = scroller.clientWidth;
    if (!available) return;
    const dpr = devicePixelRatio || 1;
    const exact = (available * dpr) / 800;
    const whole = Math.floor(exact + 0.001);
    // Am Handy zählt beim Bearbeiten jede Breite; volle Panelpunkte zeigt "Vergrößern".
    const k = whole >= 1 && whole / exact < 0.88 ? exact : whole >= 1 ? whole : null;
    if (!zoomed) view.setZoom(k); else view.setZoom(Math.max(1, Math.round(dpr * ((k || exact) / dpr < 0.9 ? 1 : 2))));
  };
  let width = 0;
  const watch = new ResizeObserver(() => { if (Math.abs(scroller.clientWidth - width) < 1) return; width = scroller.clientWidth; requestAnimationFrame(fit); });
  watch.observe(scroller);
  view.addEventListener('panelsize', () => { copies.clear(); draw(); });

  /* --- Anzeigen --- */
  const shown = (el) => action?.preview?.get(el.id) || el;
  const draw = () => {
    const s = view.scale;
    const list = paintOrder(ed.elements()).filter(isVisible);
    const focused = document.activeElement?.closest?.('.pages-treffer-feld')?.dataset.id;
    fill(hits, list.map((el) => {
      const on = ed.selection.has(el.id);
      const node = h('div', { class: `pages-treffer-feld${on ? ' pages-treffer-feld--an' : ''}${ed.problem(el.id) ? ' pages-treffer-feld--hinweis' : ''}`, tabindex: '0', role: 'button', aria: { label: `${ed.name(el)}${el.locked ? t(', locked') : ''}`, pressed: on }, data: { id: el.id, gesperrt: el.locked ? 'ja' : 'nein' } });
      place(node, shown(el), s);
      return node;
    }));
    if (focused) hits.querySelector(`[data-id="${CSS.escape(focused)}"]`)?.focus({ preventScroll: true });
    drawFrame();
    grid();
    sync();
  };
  const drawFrame = () => {
    const s = view.scale;
    const chosen = ed.elements().filter((el) => ed.selection.has(el.id)).map(shown);
    const single = chosen.length === 1 ? chosen[0] : null;
    fill(frame, chosen.map((el) => { const n = h('div', { class: `pages-rahmen${el.locked ? ' pages-rahmen--gesperrt' : ''}` }); place(n, el, s); return n; }));
    if (chosen.length > 1) { const n = h('div', { class: 'pages-rahmen pages-rahmen--alle' }); boxStyle(n, union(chosen.map(bounds)), s); frame.append(n); }
    if (!single || single.locked || !isVisible(single)) return;
    const w = single.width * s; const hgt = single.height * s;
    const small = Math.min(w, hgt) < 72;
    const ratio = keepsRatio(single);
    const grips = h('div', { class: 'pages-griffe', data: { klein: small ? 'ja' : 'nein' } }, HANDLES.filter((x) => x.length === 2 || (!ratio && (x === 'n' || x === 's' ? w > 110 : hgt > 110))).map((x) => h('span', { class: `pages-griff pages-griff--${x}`, data: { griff: x } })), h('span', { class: 'pages-griff pages-griff--drehen', data: { griff: 'drehen' }, title: t('Rotate') }));
    place(grips, single, s);
    // Am oberen Rand der Seite säße der Drehgriff im Aus.
    grips.classList.toggle('pages-griffe--unten', bounds(single).y * s < 44 && !single.rotation);
    frame.append(grips);
  };
  const grid = () => { view.overlay.classList.toggle('pages-raster', ed.grid()); view.overlay.style.setProperty('--raster', `${20 * view.scale}px`); };
  const showLines = ({ x, y } = {}, label, at) => {
    const s = view.scale;
    const vertical = x !== null && x !== undefined && h('span', { class: 'pages-linie pages-linie--v' });
    const horizontal = y !== null && y !== undefined && h('span', { class: 'pages-linie pages-linie--h' });
    if (vertical) vertical.style.setProperty('left', `${x * s}px`);
    if (horizontal) horizontal.style.setProperty('top', `${y * s}px`);
    const tag = label && h('span', { class: 'pages-mass' }, label);
    fill(lines, vertical, horizontal, tag);
    if (tag) { tag.style.setProperty('left', `${Math.max(0, Math.min(at.x * s, 800 * s - tag.offsetWidth))}px`); tag.style.setProperty('top', `${at.y * s + 34 > 480 * s ? at.y * s - 40 : at.y * s + 8}px`); }
  };

  /* --- Sofort sichtbar, bis das echte Bild kommt ---
     pictured: Elemente, wie sie im gezeigten Bild stehen. Was davon abweicht, wandert als Ausschnitt mit, auch beim
     Rückgängigmachen und mit den Pfeiltasten; getippter Text steht vorläufig in ähnlicher Schrift da. */
  let pictured = null;
  const copies = new Map();
  const copyOf = (old) => {
    if (!copies.has(old.id)) {
      const b = bounds(old); const factor = view.canvas.width / 800;
      const copy = Object.assign(h('canvas', { class: 'pages-ausschnitt', data: { id: old.id } }), { width: Math.max(1, Math.round(b.w * factor)), height: Math.max(1, Math.round(b.h * factor)) });
      copy.getContext('2d').drawImage(view.canvas, -Math.round(b.x * factor), -Math.round(b.y * factor));
      copies.set(old.id, copy);
    }
    return copies.get(old.id);
  };
  const textOf = (el) => (kindOf(el) === 'text' ? String(el.properties?.text ?? '') : '');
  const ghostOf = (el, old, s) => {
    if (!old) { const n = h('div', { class: 'pages-platz' }, ed.name(el)); place(n, el, s); return n; }
    if (textOf(el) !== textOf(old)) {
      const p = el.properties;
      const n = h('div', { class: 'pages-tipp' }, textOf(el));
      place(n, el, s);
      for (const [k, v] of [['font-size', `${(p.fontSize || 24) * s}px`], ['font-weight', p.fontWeight], ['font-style', p.fontStyle], ['text-align', p.textAlign], ['color', p.color], ['font-family', /times|georgia|serif/i.test(p.fontFamily || '') && !/sans/i.test(p.fontFamily) ? 'serif' : /courier|mono/i.test(p.fontFamily || '') ? 'monospace' : 'Arial, sans-serif']]) if (v) n.style.setProperty(k, String(v));
      return n;
    }
    const copy = copyOf(old);
    const turn = (el.rotation || 0) - (old.rotation || 0);
    const to = bounds(el); const from = bounds(old);
    boxStyle(copy, turn ? { x: to.x + (to.w - from.w) / 2, y: to.y + (to.h - from.h) / 2, w: from.w, h: from.h } : to, s);
    copy.style.setProperty('transform', turn ? `rotate(${turn}deg)` : 'none');
    return copy;
  };
  const same = (a, b) => ['x', 'y', 'width', 'height'].every((k) => a[k] === b[k]) && (a.rotation || 0) === (b.rotation || 0) && textOf(a) === textOf(b);
  const sync = () => {
    if (!pictured) return;
    const s = view.scale;
    const now = paintOrder(ed.elements()).filter(isVisible).map(shown);
    const ids = new Set(now.map((el) => el.id));
    const moved = now.filter((el) => { const old = pictured.get(el.id); return !old || !same(el, old); });
    const veils = [...moved.map((el) => pictured.get(el.id)), ...[...pictured.values()].filter((old) => !ids.has(old.id))].filter(Boolean);
    ghosts.replaceChildren(...veils.map((old) => { const n = h('div', { class: 'pages-schleier' }); boxStyle(n, bounds(old), s); return n; }), ...moved.map((el) => ghostOf(el, pictured.get(el.id), s)));
  };

  /* --- Zeiger --- */
  const reach = () => 7 / view.scale;
  const keepsRatio = (el) => kindOf(el) === 'image' && !['cover', 'contain', 'free', 'crop'].includes(el.properties?.resizeMode);
  const begin = (event, type, ids) => {
    const list = ed.elements().filter((el) => ids.has(el.id) && !el.locked);
    if (!list.length && type !== 'rahmen') return;
    const others = ed.elements().filter((el) => !ids.has(el.id) && isVisible(el));
    action = { type, from: view.toPanel(event.clientX, event.clientY), start: new Map(list.map((el) => [el.id, el])), preview: new Map(), guides: guidesFor(others, ed.canvas()), pointer: event.pointerId, moved: false };
    scroller.setPointerCapture(event.pointerId);
  };
  const threshold = (event) => (event.pointerType === 'mouse' ? 3 : 6) / view.scale;

  let downOnElement = false; // nach setPointerCapture zeigt click auf die Rolle, nicht auf das Element
  scroller.addEventListener('pointerdown', (event) => {
    if (event.button || action) return;
    downOnElement = !!event.target.closest('.pages-griff, .pages-treffer-feld');
    const grip = event.target.closest('.pages-griff');
    if (grip) { event.preventDefault(); begin(event, grip.dataset.griff, ed.selection); return; }
    const hit = event.target.closest('.pages-treffer-feld');
    const add = event.shiftKey || event.ctrlKey || event.metaKey || ed.multi();
    if (hit) {
      const { id } = hit.dataset;
      const was = ed.selection.has(id);
      // Mit dem Finger erst antippen, dann ziehen: So bleibt Blättern über der Seite möglich.
      if (event.pointerType !== 'mouse' && !was) return;
      if (add && !was) return; // der Klick nimmt es dazu
      if (!was) ed.select([id]);
      begin(event, 'schieben', ed.selection);
      if (action) Object.assign(action, { id, toggle: add });
      return;
    }
    if (event.pointerType === 'mouse' && event.target.closest('.panel')) begin(event, 'rahmen', new Set());
  });

  scroller.addEventListener('pointermove', (event) => {
    if (!action || event.pointerId !== action.pointer) return;
    const p = view.toPanel(event.clientX, event.clientY);
    const dx = p.x - action.from.x; const dy = p.y - action.from.y;
    if (!action.moved) { if (Math.hypot(dx, dy) < threshold(event)) return; action.moved = true; }
    const free = event.altKey;
    const step = ed.grid() ? 20 : 0;
    if (action.type === 'rahmen') {
      const area = { x: Math.min(p.x, action.from.x), y: Math.min(p.y, action.from.y), w: Math.abs(dx), h: Math.abs(dy) };
      const n = h('span', { class: 'pages-gummi' }); boxStyle(n, area, view.scale); fill(lines, n);
      action.area = area;
      return;
    }
    if (action.type === 'schieben') {
      const box = union([...action.start.values()].map(bounds));
      const only = event.shiftKey ? (Math.abs(dx) > Math.abs(dy) ? 'x' : 'y') : null;
      const mx = only === 'y' ? 0 : dx; const my = only === 'x' ? 0 : dy;
      const snap = free ? { dx: 0, dy: 0, lines: {} } : snapMove({ ...box, x: box.x + mx, y: box.y + my }, action.guides, { reach: reach(), grid: step });
      const tx = only === 'y' ? 0 : Math.round(mx + snap.dx); const ty = only === 'x' ? 0 : Math.round(my + snap.dy);
      for (const [id, el] of action.start) action.preview.set(id, move(el, tx, ty));
      showLines(snap.lines, `${Math.round(box.x + tx)} · ${Math.round(box.y + ty)}`, { x: box.x + tx, y: box.y + ty + box.h });
    } else {
      const [id, el] = [...action.start][0];
      if (action.type === 'drehen') {
        const turnedDown = frame.querySelector('.pages-griffe--unten') || action.flipped;
        if (turnedDown) action.flipped = true;
        const next = rotateTo(el, pointerAngle(el, p, { free }) + (turnedDown ? 180 : 0));
        action.preview.set(id, next);
        showLines({}, `${next.rotation}°`, p);
      } else {
        const ratio = keepsRatio(el) || event.shiftKey;
        let next = resize(el, action.type, dx, dy, { ratio });
        let snap = { lines: {} };
        if (!free && !el.rotation && !ratio) { snap = snapEdge(bounds(next), action.type, action.guides, { reach: reach(), grid: step }); next = resize(el, action.type, dx + snap.dx, dy + snap.dy, { ratio }); }
        action.preview.set(id, next);
        showLines(snap.lines, `${next.width} × ${next.height}`, { x: next.x, y: next.y + next.height });
      }
    }
    sync();
    drawFrame();
  });

  let lastTap = null; let lastTime = 0;
  const end = (event, cancelled) => {
    if (!action || (event && event.pointerId !== action.pointer)) return;
    const done = action;
    action = null;
    fill(lines);
    if (done.type === 'rahmen') {
      if (cancelled) return;
      if (!done.moved) { if (!ed.multi()) ed.select([]); return; }
      ed.select(ed.elements().filter((el) => isVisible(el) && !el.locked && overlaps(bounds(el), done.area)).map((el) => el.id), { add: event.shiftKey });
      return;
    }
    if (cancelled || !done.moved) {
      sync();
      if (!cancelled && done.toggle) ed.select([done.id], { toggle: true });
      else if (!cancelled && done.id && ed.selection.size > 1) ed.select([done.id]);
      else if (!cancelled && done.id && done.id === lastTap && event.timeStamp - lastTime < 500) ed.editText(done.id);
      else draw();
      if (done.id) { lastTap = done.id; lastTime = event?.timeStamp ?? 0; }
      return;
    }
    ed.commit([...done.preview.values()]);
  };
  scroller.addEventListener('pointerup', (event) => end(event));
  scroller.addEventListener('pointercancel', (event) => end(event, true));
  scroller.addEventListener('click', (event) => {
    const hit = event.target.closest('.pages-treffer-feld');
    if (hit) {
      const add = event.shiftKey || event.ctrlKey || event.metaKey || ed.multi();
      if (add) ed.select([hit.dataset.id], { toggle: true }); else if (!ed.selection.has(hit.dataset.id)) ed.select([hit.dataset.id]);
      return;
    }
    // Finger auf leerer Stelle hebt die Auswahl auf.
    if (event.pointerType !== 'mouse' && !downOnElement && event.target.closest('.panel') && !ed.multi()) ed.select([]);
  });
  // Bleibt das Ereignis aus, weil die Trefferflächen dazwischen neu entstanden sind, erkennt end() den zweiten Klick.
  scroller.addEventListener('dblclick', () => { if (lastTap && ed.selection.size === 1 && ed.selection.has(lastTap)) ed.editText(lastTap); });
  scroller.addEventListener('keydown', (event) => { const hit = event.target.closest('.pages-treffer-feld'); if (hit && (event.key === 'Enter' || event.key === ' ')) { event.preventDefault(); ed.select([hit.dataset.id], { toggle: event.shiftKey || ed.multi() }); } });

  return {
    el: scroller, view, draw,
    /** Das gezeigte Bild entspricht jetzt diesen Elementen. */
    pictured(elements) { pictured = new Map(elements.filter(isVisible).map((el) => [el.id, el])); copies.clear(); sync(); },
    get busy() { return !!action; },
    cancel() { if (action) end({ pointerId: action.pointer }, true); },
    toggleZoom() { zoomed = !zoomed; scroller.classList.toggle('pages-flaeche__rolle--gross', zoomed); fit(); const on = frame.querySelector('.pages-rahmen'); on?.scrollIntoView({ block: 'nearest', inline: 'center' }); return zoomed; },
    focus(id) { hits.querySelector(`[data-id="${CSS.escape(id)}"]`)?.focus({ preventScroll: true }); },
    dispose() { watch.disconnect(); },
  };
}
