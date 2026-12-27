// Ein Foto bearbeiten: Ausschnitt, Wirkung, Titel, Text im Bild; dazu Alben, Drehen, Ausblenden, Papierkorb.
import { api, ApiError, isAborted, url } from '../core/api.js';
import { choiceField, sliderField, switchField, textField } from '../core/fields.js';
import { can } from '../core/basis.js';
import { h, fill } from '../core/dom.js';
import { dayTime, shorten } from '../core/format.js';
import { panelView, renderPage } from '../core/panel.js';
import { hint } from '../core/thumbs.js';
import { button, buttonRow, emptyState, load, openDialog, problem, row, saveBar, section, skeleton, undoBar } from '../core/ui.js';
import { stamp } from '../pages/versions.js';
import { albumsOfPhoto } from './albums.js';
import { allPhotos, original, showControl, titleOf } from './common.js';
import { cropRect } from './crop.js';

const PLAIN = { auto: true, brightness: 0, contrast: 0, sharpness: 0, lift: 50 };
const SHAPES = [['Ganzer Bildschirm', 800, 480], ['Hochkant-Feld', 400, 480]];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const signed = (n) => (n > 0 ? `+${n}` : String(n));

/** Was sich hier einstellen lässt, mit den Vorgaben für alles, was fehlt. */
const settings = (p) => ({ rotate: p.rotate || 0, focus: p.focus ?? null, fit: p.fit || 'cover', adjust: { ...PLAIN, ...p.adjust }, title: p.title || '', caption: p.caption || '' });
const NAMES = { brightness: 'Helligkeit', contrast: 'Kontrast', sharpness: 'Schärfe' };
const describe = (v) => [v.fit === 'contain' ? 'Ganzes Foto' : v.focus ? 'Eigener Ausschnitt' : 'Ausschnitt aus der Mitte', v.rotate && `gedreht um ${v.rotate}°`, !v.adjust.auto && 'nicht automatisch verbessert', ...Object.entries(NAMES).map(([k, n]) => v.adjust[k] && `${n} ${signed(v.adjust[k])}`), v.adjust.auto && v.adjust.lift !== PLAIN.lift && `Aufhellen ${v.adjust.lift}`, v.title && `Titel „${shorten(v.title, 30)}“`, v.caption && `Text im Bild „${shorten(v.caption, 30)}“`].filter(Boolean).join(', ');

export async function editView(root, ctx, name) {
  const back = ctx.route.query.album ? { label: 'Zum Album', href: ctx.link('fotos', 'album', ctx.route.query.album) } : { label: 'Alle Fotos', href: '#fotos' };
  const change = can('PATCH /api/photos/{f}');
  ctx.setHeader({ title: change ? 'Foto bearbeiten' : 'Foto ansehen', back });
  const area = h('div');
  fill(root, area);
  await load(area, async (signal) => (await allPhotos(signal, `&${new URLSearchParams({ search: name })}`)).find((p) => p.filename === name) || null, {
    signal: ctx.signal, placeholder: () => skeleton('bild', 1),
    render: (photo) => (photo ? (change ? editor(ctx, photo, back) : onlyLook(ctx, photo)) : emptyState({ icon: 'image', title: 'Dieses Foto gibt es nicht mehr', action: button({ label: 'Alle Fotos', kind: 'main', href: '#fotos' }) })),
  });
}

/** Das gespeicherte Foto, wie der Rahmen es zeigt. Kein neues Zeichnen, darum auch unterwegs. */
const saved = (name, signal) => api.blob(url`/api/photos/${name}/panel.png`, { signal, timeout: 40000 });

/** Für Gäste: ansehen ohne Regler. */
function onlyLook(ctx, photo) {
  const view = panelView({ alt: `So zeigt der Rahmen das Foto „${titleOf(photo)}“` });
  const failed = h('div');
  hint(view, { photo: photo.filename }, { signal: ctx.signal });
  const draw = () => saved(photo.filename, ctx.signal).then((b) => { fill(failed); return view.show(b); }).catch((error) => { if (!isAborted(error)) fill(failed, problem(error, { retry: draw })); });
  draw();
  return h('div', { class: 'photos-vorschau' }, view, failed, h('h2', null, titleOf(photo)),
    photo.taken_at && h('p', { class: 'feld__hinweis' }, `Aufgenommen ${dayTime(photo.taken_at)}`));
}

function editor(ctx, photo, back) {
  const name = photo.filename;
  const patch = (body) => api.patch(url`/api/photos/${name}`, body);
  const draft = ctx.draft({
    key: `foto:${name}`, label: `Foto „${shorten(titleOf(photo), 28)}“`,
    value: settings(photo),
    save: async (v) => { await patch({ ...v, adjust: same(v.adjust, PLAIN) ? null : v.adjust }); },
  });
  const extra = () => ({ ...draft.value, adjust: same(draft.value.adjust, PLAIN) ? null : draft.value.adjust, hidden: photo.hidden, taken_at: photo.taken_at, no_memory: photo.no_memory });

  // --- echtes Panelbild vom Rahmen ---
  const view = panelView({ alt: `So zeigt der Rahmen das Foto „${titleOf(photo)}“` });
  const state = h('p', { class: 'photos-stand', role: 'status' });
  const failed = h('div');
  let timer;
  let asked = '';
  hint(view, { photo: name }, { signal: ctx.signal });
  const draws = can('POST /api/render');
  const preview = (wait = 300) => {
    if (!draws && draft.dirty) { asked = ''; state.textContent = 'Das Bild oben zeigt den gespeicherten Stand. Nach dem Speichern siehst du deine Änderung.'; return; }
    const key = JSON.stringify(extra());
    if (key === asked) return;
    clearTimeout(timer);
    timer = setTimeout(async () => {
      asked = key;
      const slow = setTimeout(() => { state.textContent = 'Wird gezeichnet'; }, 400);
      try {
        const answer = draws ? await renderPage({ photo: { name, extra: extra() } }, { clientId: 'fotos-bearbeiten', signal: ctx.signal }) : await saved(name, ctx.signal);
        if (key !== asked) return;
        await view.show(answer);
        state.textContent = 'So sieht es auf dem Rahmen aus';
        fill(failed);
      } catch (error) {
        // 409: eine neuere Anfrage war schneller.
        if (isAborted(error) || error.kind === 'conflict' || key !== asked) return;
        asked = '';
        state.textContent = 'Die Vorschau ist gerade nicht aktuell';
        fill(failed, problem(error, { retry: () => preview(0) }));
      } finally { clearTimeout(slow); }
    }, wait);
  };
  ctx.signal.addEventListener('abort', () => clearTimeout(timer), { once: true });

  // --- wichtige Stelle antippen, Ausschnitt sofort sehen ---
  // Das Original bleibt auf dem Rahmen ungedreht; die Drehung wird hier nachgezeichnet.
  const source = new Image();
  source.src = original(name);
  const image = h('canvas', { class: 'photos-stelle__bild', width: 1, height: 1, role: 'img', aria: { label: titleOf(photo) } });
  let drawn = null;
  const turnSource = () => {
    const degrees = draft.value.rotate;
    const { naturalWidth: w, naturalHeight: hgt } = source;
    if (!w || drawn === degrees) return;
    drawn = degrees;
    const k = Math.min(1, 1600 / Math.max(w, hgt));
    image.width = Math.round((degrees % 180 ? hgt : w) * k);
    image.height = Math.round((degrees % 180 ? w : hgt) * k);
    const g = image.getContext('2d');
    g.translate(image.width / 2, image.height / 2);
    g.rotate((degrees * Math.PI) / 180);
    g.drawImage(source, (-w * k) / 2, (-hgt * k) / 2, w * k, hgt * k);
  };
  const marker = h('span', { class: 'photos-stelle__punkt', aria: { hidden: 'true' } });
  const frame = h('span', { class: 'photos-stelle__rahmen', aria: { hidden: 'true' } });
  const spot = h('div', { class: 'photos-stelle', tabindex: '0', role: 'group', aria: { label: 'Wichtige Stelle wählen: antippen oder mit den Pfeiltasten verschieben' } }, image, frame, marker);
  const crops = SHAPES.map(([label, w, hgt]) => {
    const canvas = h('canvas', { width: w / 2, height: hgt / 2, role: 'img', aria: { label: `Ausschnitt ${label}` } });
    return { canvas, aspect: w / hgt, el: h('figure', { class: 'photos-ausschnitt', style: { '--anteil': String(w / 800) } }, canvas, h('figcaption', null, label)) };
  });
  const paint = () => {
    const { focus, fit } = draft.value;
    turnSource();
    if (drawn === null) return;
    const { width: nw, height: nh } = image;
    const cover = fit !== 'contain';
    marker.hidden = frame.hidden = !cover;
    spot.classList.toggle('photos-stelle--ganz', !cover);
    const point = focus || { x: 0.5, y: 0.5 };
    marker.style.setProperty('left', `${point.x * 100}%`);
    marker.style.setProperty('top', `${point.y * 100}%`);
    const full = cropRect(nw, nh, SHAPES[0][1] / SHAPES[0][2], focus);
    for (const [prop, v] of Object.entries({ left: full.x / nw, top: full.y / nh, width: full.w / nw, height: full.h / nh })) frame.style.setProperty(prop, `${v * 100}%`);
    for (const c of crops) {
      const g = c.canvas.getContext('2d');
      g.fillStyle = '#fff';
      g.fillRect(0, 0, c.canvas.width, c.canvas.height);
      if (cover) {
        const r = cropRect(nw, nh, c.aspect, focus);
        g.drawImage(image, r.x, r.y, r.w, r.h, 0, 0, c.canvas.width, c.canvas.height);
      } else {
        const k = Math.min(c.canvas.width / nw, c.canvas.height / nh);
        g.drawImage(image, (c.canvas.width - nw * k) / 2, (c.canvas.height - nh * k) / 2, nw * k, nh * k);
      }
    }
  };
  const point = (x, y) => {
    const round = (v) => Math.round(Math.min(1, Math.max(0, v)) * 1000) / 1000;
    draft.set({ focus: { x: round(x), y: round(y) } });
  };
  source.addEventListener('load', paint);
  spot.addEventListener('click', (e) => {
    if (draft.value.fit === 'contain') return;
    const r = image.getBoundingClientRect();
    point((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height);
  });
  spot.addEventListener('keydown', (e) => {
    const move = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!move || draft.value.fit === 'contain') return;
    e.preventDefault();
    const now = draft.value.focus || { x: 0.5, y: 0.5 };
    point(now.x + move[0] * 0.05, now.y + move[1] * 0.05);
  });

  const fit = choiceField({ label: 'Wie soll das Foto den Platz füllen?', options: [{ value: 'cover', label: 'Ganz ausfüllen', text: 'Ränder werden abgeschnitten' }, { value: 'contain', label: 'Ganzes Foto zeigen', text: 'mit weißem Rand' }], value: draft.value.fit, onChange: (v) => draft.set({ fit: v }) });
  const cropHint = h('p', { class: 'feld__hinweis' });
  const center = button({ label: 'Stelle zurück zur Mitte', kind: 'quiet', small: true, onClick: () => draft.set({ focus: null }) });

  const adjust = (key, v) => draft.set((old) => ({ ...old, adjust: { ...old.adjust, [key]: v } }));
  const auto = switchField({ label: 'Automatisch verbessern', hint: 'Passt Helligkeit und Schärfe an das Display an.', value: draft.value.adjust.auto, onChange: (v) => adjust('auto', v) });
  const sliders = [
    ['brightness', sliderField({ label: 'Helligkeit', ends: ['Dunkler', 'Heller'], reset: 0, format: signed, value: draft.value.adjust.brightness, onInput: (v) => adjust('brightness', v) })],
    ['contrast', sliderField({ label: 'Kontrast', ends: ['Weicher', 'Kräftiger'], reset: 0, format: signed, value: draft.value.adjust.contrast, onInput: (v) => adjust('contrast', v) })],
    ['sharpness', sliderField({ label: 'Schärfe', ends: ['Weich', 'Scharf'], reset: 0, format: signed, value: draft.value.adjust.sharpness, onInput: (v) => adjust('sharpness', v) })],
    ['lift', sliderField({ label: 'Dunkle Fotos aufhellen', min: 0, ends: ['Gar nicht', 'Stark'], reset: 50, value: draft.value.adjust.lift, onInput: (v) => adjust('lift', v) })],
  ];
  const lift = sliders[3][1];
  const title = textField({ label: 'Titel', optional: true, maxlength: 120, hint: 'Hilft dir beim Wiederfinden. Erscheint nicht auf dem Display.', value: draft.value.title, onChange: (v) => draft.set({ title: v }) });
  const caption = textField({ label: 'Text im Bild', optional: true, maxlength: 120, hint: 'Steht auf dem Display unten links im Foto.', value: draft.value.caption, onChange: (v) => draft.set({ caption: v }) });

  const sync = () => {
    paint();
    const contain = draft.value.fit === 'contain';
    cropHint.textContent = contain ? 'Es wird nichts abgeschnitten.' : 'Tippe auf das Wichtigste im Foto. Der Ausschnitt richtet sich danach.';
    center.hidden = contain || !draft.value.focus;
    lift.hidden = !draft.value.adjust.auto;
    preview();
  };
  draft.onChange(sync);
  const refill = () => {
    fit.value = draft.value.fit;
    auto.value = draft.value.adjust.auto;
    for (const [key, field] of sliders) field.value = draft.value.adjust[key];
    title.value = draft.value.title;
    caption.value = draft.value.caption;
    sync();
  };
  draft.onReset(refill);

  // --- Aktionen ---
  const hide = button({
    label: photo.hidden ? 'Wieder einblenden' : 'Ausblenden', icon: photo.hidden ? 'eye' : 'eye-off', busy: 'Einen Moment',
    onClick: async () => {
      const set = async (hidden) => {
        await patch({ hidden });
        photo.hidden = hidden;
        hide.setLabel(hidden ? 'Wieder einblenden' : 'Ausblenden');
        note.hidden = !hidden;
      };
      const before = photo.hidden;
      await set(!before);
      undoBar({ text: before ? 'Foto eingeblendet' : 'Foto ausgeblendet. Der Rahmen zeigt es nicht mehr von selbst.', undo: () => set(before) });
    },
  });
  const note = h('p', { class: 'marke', hidden: !photo.hidden }, 'Ausgeblendet: Der Rahmen zeigt dieses Foto nicht von selbst.');
  const noMemory = photo.taken_at && switchField({
    label: 'Nicht als Erinnerung zeigen', hint: 'Dann kommt es nicht bei „Heute vor 3 Jahren“.', value: photo.no_memory,
    onChange: async (v) => {
      try { await patch({ no_memory: v }); photo.no_memory = v; } catch (error) {
        if (isAborted(error)) return;
        noMemory.value = photo.no_memory;
        noMemory.setError('Das wurde nicht gespeichert. Versuch es noch einmal.');
      }
    },
  });
  const turn = button({
    label: 'Nach rechts drehen', icon: 'refresh-cw', busy: 'Wird gedreht',
    onClick: async () => {
      const before = { rotate: draft.value.rotate, focus: draft.value.focus };
      const set = async (next) => {
        if (ctx.signal.aborted) return patch(next);
        draft.set(next);
        if (!(await draft.save())) throw draft.error;
      };
      // Die wichtige Stelle dreht sich mit.
      const spot = before.focus;
      await set({ rotate: (before.rotate + 90) % 360, focus: spot && { x: Math.round((1 - spot.y) * 1000) / 1000, y: spot.x } });
      undoBar({ text: 'Foto gedreht', undo: () => set(before) });
    },
  });
  const earlier = can('GET /api/photos/{f}/history') && button({
    label: 'Frühere Einstellungen', icon: 'history', busy: 'Einen Moment',
    onClick: async () => {
      const list = (await api.get(url`/api/photos/${name}/history`, { signal: ctx.signal })).map((x) => ({ at: stamp(x.timestamp), value: settings(x.extra) }))
        .filter((x, i, all) => !same(x.value, draft.value) && (!i || !same(x.value, all[i - 1].value)));
      const chosen = await openDialog({ title: 'Frühere Einstellungen', body: (d) => (list.length
        ? h('div', { class: 'zeilenliste' }, list.map((x) => row({ title: `Galt bis ${dayTime(x.at)}`, text: describe(x.value), icon: 'history', onClick: () => d.close(x.value) })))
        : h('p', null, 'Für dieses Foto gibt es noch keine anderen Einstellungen.')) }).result;
      if (!chosen) return;
      draft.set(chosen);
      refill();
    },
  });
  const trash = button({
    label: 'In den Papierkorb', icon: 'trash-2', kind: 'danger', busy: 'Einen Moment',
    onClick: async () => {
      const answer = await api.post('/api/photos/bulk', { names: [name], action: 'trash' });
      if (answer.failed.length) throw new ApiError('rejected', answer.failed[0].message);
      draft.discard();
      ctx.navigate(back.href, { replace: true });
      undoBar({ text: 'Foto in den Papierkorb gelegt', undo: async () => { await api.post(url`/api/trash/${name}/restore`); ctx.navigate(ctx.link('fotos', 'bild', name)); } });
    },
  });

  const show = showControl({
    kind: 'plain', signal: ctx.signal,
    before: async () => !draft.dirty || draft.save(),
    override: () => ({ show: { type: 'photo', name }, until: null }),
  });

  const el = h('div', { class: 'photos-editor' },
    show,
    h('div', { class: 'photos-editor__ausschnitt' }, section({ title: 'Ausschnitt', children: h('div', { class: 'stapel' }, note, cropHint, h('div', { class: 'photos-ausschnitte' }, crops.map((c) => c.el)), spot, center, fit) })),
    h('div', { class: 'photos-wirkung' },
      h('div', { class: 'photos-vorschau' }, view, state),
      h('div', { class: 'photos-editor__regler' }, failed, section({ title: 'Wirkung', children: h('div', { class: 'stapel' }, auto, sliders.map(([, f]) => f)) }))),
    h('div', { class: 'photos-editor__rest' },
      section({ title: 'Mehr', children: h('div', { class: 'stapel' }, title, caption,
        photo.taken_at && h('p', { class: 'feld__hinweis' }, `Aufgenommen ${dayTime(photo.taken_at)}`),
        noMemory,
        buttonRow(button({ label: 'Alben wählen', icon: 'folder', onClick: async () => { await albumsOfPhoto(name); } }), hide, turn, earlier, trash)) })),
    saveBar(draft));
  sync();
  return el;
}
