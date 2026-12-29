// Malen auf dem Rahmen: #fotos/malen. Schwarz-Weiß erscheint jeder Strich gleich auf dem Display, in Farbe erst mit einem Knopf.
import { api, errorText, isAborted } from '../core/api.js';
import { can, key, remote } from '../core/basis.js';
import { announce, fill, h, icon } from '../core/dom.js';
import { button, buttonRow, card, load, notice, openDialog, problem } from '../core/ui.js';
import { t } from '../core/sprache.js';
import { extend, full, HEIGHT, line, sheet, WIDTH } from './paint-model.js';

const WAY = '/api/malen';
const MEMORY = key('malen');
const BEAT = 20000;
/** Farbnummer wie im Rahmen, dazu die Farbe, wie das Display sie zeigt. */
const COLORS = [[0, t('Black'), '#191e21'], [3, t('Red'), '#b21318'], [4, t('Blue'), '#1f5dc1'], [5, t('Green'), '#306446'], [2, t('Yellow'), '#efde44']];
const WHITE = 1;
const SIZES = [[4, t('Thin')], [10, t('Medium')], [22, t('Thick')], [44, t('Very thick')]];

const remember = (id) => { try { if (id) sessionStorage.setItem(MEMORY, id); else sessionStorage.removeItem(MEMORY); } catch { /* Dann endet das Malen beim Neuladen, das Bild kommt trotzdem ins Album. */ } };
const remembered = () => { try { return sessionStorage.getItem(MEMORY) || ''; } catch { return ''; } };
const ask = (was, rest, options) => api.post(WAY, { was, ...rest }, options);
const look = (id, signal) => api.get(id ? `${WAY}?sitzung=${encodeURIComponent(id)}` : WAY, { signal });

/** Einstieg in der Übersicht der Fotos. */
export const paintTile = () => can(`POST ${WAY}`) && h('a', { class: 'photos-malkachel', href: '#fotos/malen' },
  icon('pencil', { size: 26 }), h('strong', null, t('Paint a picture')), icon('chevron-right', { size: 20 }));

export async function paintView(root, ctx) {
  ctx.setHeader({ title: t('Paint'), back: { label: t('All photos'), href: '#fotos' } });
  if (!can(`POST ${WAY}`)) { fill(root, notice({ text: t('You can’t paint on this frame.') })); return; }
  const area = h('div', { class: 'photos-malen' });
  fill(root, area);
  await load(area, (signal) => look(remembered(), signal), {
    signal: ctx.signal,
    render: (state) => {
      const host = h('div');
      if (state.sitzung) resume(host, ctx, state.sitzung); else begin(host, ctx, state);
      return host;
    },
  });
}

async function resume(host, ctx, id) {
  try { paint(host, ctx, await ask('laden', { sitzung: id })); } catch (error) {
    if (isAborted(error)) return;
    begin(host, ctx, await look('', ctx.signal).catch(() => ({})));
  }
}

function begin(host, ctx, state) {
  remember('');
  const color = state.mode === 'color6';
  if (state.aktiv) {
    fill(host, notice({ title: t('Someone is painting right now'), text: t('You can start as soon as they’re done.') }));
    const timer = setInterval(async () => {
      const now = await look('', ctx.signal).catch(() => null);
      if (now && !now.aktiv && !ctx.signal.aborted) { clearInterval(timer); begin(host, ctx, now); }
    }, 10000);
    ctx.signal.addEventListener('abort', () => clearInterval(timer), { once: true });
    return;
  }
  const trouble = h('div');
  const start = (auf) => async () => {
    fill(trouble);
    try { paint(host, ctx, await ask('anfangen', { auf }, { timeout: 60000 })); } catch (error) {
      if (error.code === 'malt_schon') begin(host, ctx, { ...state, aktiv: true });
      else fill(trouble, problem(error));
    }
  };
  fill(host, card(h('div', { class: 'photos-malstart' },
    h('p', null, color ? t('Paint here first. The display then needs about half a minute to show it.') : t('What you paint here appears on the display right away.')),
    buttonRow(button({ label: t('Start with a blank canvas'), icon: 'pencil', kind: 'main', busy: t('Getting ready …'), onClick: start('leer') }),
      button({ label: t('Paint on the current picture'), icon: 'image', busy: t('Getting ready …'), onClick: start('bild') })),
    trouble)));
}

const picture = (base64) => new Promise((resolve) => {
  const img = new Image();
  img.onload = () => resolve(img);
  img.onerror = () => resolve(null);
  img.src = `data:image/png;base64,${base64}`;
});

function draw(g, op, from = 0) {
  if (op.clear) { g.fillStyle = shade(WHITE, g.colored); g.fillRect(0, 0, WIDTH, HEIGHT); return; }
  const p = op.points;
  if (!p.length) return;
  g.strokeStyle = shade(op.color, g.colored);
  g.lineWidth = op.size;
  g.lineCap = 'round';
  g.lineJoin = 'round';
  g.beginPath();
  g.moveTo(p[from], p[from + 1]);
  // Ein einzelner Punkt ist ein Strich ohne Länge.
  if (p.length === from + 2) g.lineTo(p[from], p[from + 1]);
  for (let i = from + 2; i < p.length; i += 2) g.lineTo(p[i], p[i + 1]);
  g.stroke();
}
const shade = (color, colored) => (color === WHITE ? (colored ? '#e8e8e8' : '#fff') : colored || color ? COLORS.find((c) => c[0] === color)[2] : '#000');

/** Knöpfe, von denen genau einer gilt. */
function choice(label, items, chosen, onPick) {
  const el = h('div', { class: 'photos-malwahl', role: 'group', aria: { label } });
  const buttons = items.map(([value, name, content]) => h('button', {
    type: 'button', class: 'photos-malknopf', title: name, aria: { label: name, pressed: String(value === chosen) },
    onclick: (e) => { for (const b of buttons) b.setAttribute('aria-pressed', String(b === e.currentTarget)); onPick(value); },
  }, content));
  el.append(...buttons);
  return el;
}

function paint(host, ctx, first) {
  const id = first.sitzung;
  remember(id);
  const colored = first.mode === 'color6';
  const surface = () => { const c = h('canvas', { width: WIDTH, height: HEIGHT }); const g = c.getContext('2d'); g.colored = colored; return [c, g]; };
  const [base, ground] = surface();
  const [canvas, g] = surface();
  canvas.className = 'photos-malflaeche';
  canvas.setAttribute('role', 'img');
  canvas.setAttribute('aria-label', t('Painting area'));
  const page = sheet({ bake: (op) => draw(ground, op) });
  let [pen, size, state, over, painted, lost] = [0, SIZES[1][0], first, false, first.nr > 0, false];
  let stroke = null;
  let pointer = null;
  let count = 0;
  let closing = false;

  const says = h('p', { class: 'photos-malstand', role: 'status' });
  const redraw = () => { g.drawImage(base, 0, 0); for (const op of page.ops) draw(g, op); };
  const show = async (data) => {
    const img = data && await picture(data);
    ground.fillStyle = shade(WHITE, colored);
    ground.fillRect(0, 0, WIDTH, HEIGHT);
    if (img) ground.drawImage(img, 0, 0);
    page.forget();
    redraw();
  };
  const buttons = {
    undo: button({ label: t('Undo'), icon: 'history', onClick: () => { if (!page.undo()) return; finish(); redraw(); way.step('z'); refresh(); } }),
    clear: button({ label: t('Clear all'), icon: 'square', onClick: () => { finish(); page.clear(); redraw(); way.step('l'); announce(t('Everything cleared. “Undo” brings it back.')); refresh(); } }),
    show: button({ label: t('Show on the display'), icon: 'monitor', onClick: async () => {
      try { await way.empty(); update(await ask('zeigen', { sitzung: id })); } catch (error) { failed(error); }
    } }),
  };
  const failed = (error) => { if (error.code === 'malen_vorbei') ended(null); else if (!isAborted(error)) says.textContent = errorText(error); };
  function refresh() {
    buttons.undo.disabled = !page.ops.length;
    buttons.show.hidden = state.live;
    let text = '';
    if (lost) text = t('No connection right now. Your strokes will follow.');
    else if (state.zeichnet) text = colored ? t('The display is drawing. That takes about half a minute.') : t('The display is drawing. Your strokes will follow.');
    else if (state.pause) text = t('The display needs a rest. Keep painting and show the picture at the end.');
    else if (colored && state.offen) text = t('It will be on the display in a moment.');
    if (says.textContent !== text) says.textContent = text;
  }
  function update(next, gone = false) {
    lost = gone;
    if (next) state = next;
    refresh();
  }

  const way = line({
    every: remote ? 600 : 150,
    send: (body) => ask('schritte', { sitzung: id, ...body }),
    onState: update,
    onEnd: () => ended(null),
    // Hier fehlt etwas: Der Stand des Rahmens gilt.
    onGap: async () => {
      try {
        const now = await ask('laden', { sitzung: id });
        finish(); await show(now.bild); way.restart(now.nr); update(now);
      } catch (error) { failed(error); }
    },
  });

  way.restart(first.nr);

  function open(x, y) {
    stroke = page.begin(pen, size);
    stroke.id = ++count;
    extend(stroke, x, y);
    draw(g, stroke);
    painted = true;
    way.points(stroke, stroke.points, { first: true });
  }
  /** Stift ab. */
  function finish() {
    if (!stroke) return;
    way.points(stroke, [], { end: true });
    stroke = null;
    pointer = null;
  }
  // Lage beim Ansetzen: Schiebt eine Meldung über dem Blatt es mitten im Strich nach unten, spränge der Strich sonst.
  let r = null;
  const place = (e) => [(e.clientX - r.left) * WIDTH / r.width, (e.clientY - r.top) * HEIGHT / r.height];
  canvas.addEventListener('pointerdown', (e) => {
    if (stroke || over || e.button) return;
    e.preventDefault();
    pointer = e.pointerId;
    r = canvas.getBoundingClientRect();
    canvas.setPointerCapture?.(pointer);
    open(...place(e));
    refresh();
  });
  canvas.addEventListener('pointermove', (e) => {
    if (!stroke || e.pointerId !== pointer) return;
    const from = stroke.points.length;
    const all = e.getCoalescedEvents?.() || [];
    for (const one of all.length ? all : [e]) extend(stroke, ...place(one));
    if (stroke.points.length === from) return;
    draw(g, stroke, from - 2);
    way.points(stroke, stroke.points.slice(from));
    if (full(stroke)) {
      const [x, y, held] = [stroke.points.at(-2), stroke.points.at(-1), pointer];
      finish(); open(x, y); pointer = held;
    }
  });
  for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) canvas.addEventListener(type, (e) => { if (e.pointerId === pointer) finish(); });
  // Ältere iPhones scrollen sonst trotz touch-action.
  for (const type of ['touchstart', 'touchmove']) canvas.addEventListener(type, (e) => e.preventDefault(), { passive: false });

  function ended(photo) {
    if (over) return;
    over = true;
    way.stop();
    clearTimeout(timer);
    remember('');
    if (ctx.signal.aborted) return;
    done(host, ctx, photo);
  }
  let timer;
  const beat = async () => {
    try { const now = await look(id, ctx.signal); if (over) return; if (!now.sitzung && !closing) { ended(now.foto || null); return; } if (!way.waiting()) update(now); } catch (error) { if (!isAborted(error) && !over) update(null, true); }
    if (!over && !ctx.signal.aborted) timer = setTimeout(beat, state.zeichnet || state.offen ? 2500 : lost ? 4000 : BEAT);
  };
  timer = setTimeout(beat, 2500);
  ctx.signal.addEventListener('abort', () => { clearTimeout(timer); finish(); }, { once: true });

  async function close(behalten) {
    await way.empty();
    closing = true;
    let now;
    try { now = await ask('ende', { sitzung: id, behalten }, { timeout: 30000 }); } finally { closing = false; }
    ended(behalten ? now.foto || '' : false);
  }
  const ready = () => {
    finish();
    if (!painted) { close(false).catch(failed); return; }
    openDialog({
      title: t('Keep your picture?'), text: t('It goes to your photos, into the album “Painted”. The frame then shows its schedule again.'),
      actions: (d) => {
        const act = (keep) => async () => {
          try { await close(keep); } catch (error) { if (error.code !== 'malen_vorbei') throw error; ended(null); }
          d.close();
        };
        return [button({ label: t('Discard'), onClick: act(false) }), button({ label: t('Keep'), kind: 'main', busy: t('Saving …'), onClick: act(true) })];
      },
    });
  };

  const dot = (d) => h('span', { class: 'photos-malpunkt', style: { '--d': `${Math.max(5, d * .6)}px` } });
  const patch = (c) => h('span', { class: 'photos-malfarbe', style: { '--f': c } });
  const pens = [...(colored ? COLORS : COLORS.slice(0, 1)).map(([value, name, c]) => [value, name, patch(c)]), [WHITE, t('Eraser'), h('span', { class: 'photos-malradierer' }, icon('x', { size: 20 }), h('span', null, t('Eraser')))]];
  fill(host, h('div', { class: 'photos-malbrett' }, canvas, says,
    h('div', { class: 'photos-malleiste' },
      choice(t('Pen'), pens, pen, (v) => { pen = v; }),
      choice(t('Thickness'), SIZES.map(([d, name]) => [d, name, dot(d)]), size, (v) => { size = v; })),
    h('div', { class: 'photos-malleiste' }, buttons.undo, buttons.clear, buttons.show, button({ label: t('Done'), icon: 'check', kind: 'main', onClick: ready }))));
  refresh();
  show(first.bild);
}

/** photo: Name = behalten, false = verworfen, null = von selbst zu Ende. */
function done(host, ctx, photo) {
  const again = button({ label: t('Paint another one'), icon: 'pencil', onClick: async () => begin(host, ctx, await look('', ctx.signal).catch(() => ({}))) });
  const album = button({ label: t('Open photos'), icon: 'images', href: '#fotos' });
  if (photo === false) { fill(host, notice({ title: t('Picture discarded'), text: t('The frame shows its schedule again.'), actions: [again] })); return; }
  if (photo === '') { fill(host, notice({ kind: 'warning', title: t('The picture could not be saved yet'), text: t('It is still on the frame and will be saved at the next restart.'), actions: [again] })); return; }
  const says = h('p', { role: 'status' });
  const now = photo && button({ label: t('Show it on the frame'), icon: 'monitor', kind: 'main', busy: t('Sending …'), onClick: async () => {
    try { await api.post('/api/show_now', { show: { type: 'photo', name: photo } }); says.textContent = t('The frame will show your picture in a moment.'); now.hidden = true; } catch (error) { says.textContent = errorText(error); }
  } });
  fill(host, notice({ kind: 'success', title: photo ? t('Your picture is saved') : t('Painting has ended'), text: t('You’ll find it under Photos in the album “Painted”.'), actions: [now, album, again] }), says);
}
