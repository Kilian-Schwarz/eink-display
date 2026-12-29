// Ein Foto bearbeiten: Ausschnitt, Wirkung, Titel, Text im Bild; dazu Alben, Drehen, Ausblenden, Papierkorb.
import { api, ApiError, isAborted, url } from '../core/api.js';
import { choiceField, sliderField, switchField, textField } from '../core/fields.js';
import { can } from '../core/basis.js';
import { h, fill, setImage } from '../core/dom.js';
import { dayTime, shorten } from '../core/format.js';
import { panelView, renderPage } from '../core/panel.js';
import { hint } from '../core/thumbs.js';
import { button, buttonRow, emptyState, load, openDialog, problem, row, saveBar, section, skeleton, undoBar } from '../core/ui.js';
import { stamp } from '../pages/versions.js';
import { albumsOfPhoto } from './albums.js';
import { allPhotos, original, showControl, titleOf } from './common.js';
import { cropRect } from './crop.js';
import { t } from '../core/sprache.js';

const PLAIN = { auto: true, brightness: 0, contrast: 0, sharpness: 0, lift: 50 };
const SHAPES = [[t('Full screen'), 800, 480], [t('Portrait box'), 400, 480]];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const signed = (n) => (n > 0 ? `+${n}` : String(n));

/** Was sich hier einstellen lässt, mit den Vorgaben für alles, was fehlt. */
const settings = (p) => ({ rotate: p.rotate || 0, focus: p.focus ?? null, fit: p.fit || 'cover', adjust: { ...PLAIN, ...p.adjust }, title: p.title || '', caption: p.caption || '' });
const NAMES = { brightness: t('Brightness'), contrast: t('Contrast'), sharpness: t('Sharpness') };
const describe = (v) => [v.fit === 'contain' ? t('Whole photo') : v.focus ? t('Custom crop') : t('Crop from the center'), v.rotate && t('rotated by {rotate}°', { rotate: v.rotate }), !v.adjust.auto && t('not enhanced automatically'), ...Object.entries(NAMES).map(([k, n]) => v.adjust[k] && `${n} ${signed(v.adjust[k])}`), v.adjust.auto && v.adjust.lift !== PLAIN.lift && t('Brighten {lift}', { lift: v.adjust.lift }), v.title && t('Title “{title}”', { title: shorten(v.title, 30) }), v.caption && t('Text on the picture “{caption}”', { caption: shorten(v.caption, 30) })].filter(Boolean).join(', ');

export async function editView(root, ctx, name) {
  const back = ctx.route.query.album ? { label: t('Go to album'), href: ctx.link('fotos', 'album', ctx.route.query.album) } : { label: t('All photos'), href: '#fotos' };
  const change = can('PATCH /api/photos/{f}');
  ctx.setHeader({ title: change ? t('Edit photo') : t('View photo'), back });
  const area = h('div');
  fill(root, area);
  await load(area, async (signal) => (await allPhotos(signal, `&${new URLSearchParams({ search: name })}`)).find((p) => p.filename === name) || null, {
    signal: ctx.signal, placeholder: () => skeleton('bild', 1),
    render: (photo) => (photo ? (change ? editor(ctx, photo, back) : onlyLook(ctx, photo)) : emptyState({ icon: 'image', title: t('This photo doesn’t exist anymore'), action: button({ label: t('All photos'), kind: 'main', href: '#fotos' }) })),
  });
}

/** Das gespeicherte Foto, wie der Rahmen es zeigt. Kein neues Zeichnen, darum auch unterwegs. */
const saved = (name, signal) => api.blob(url`/api/photos/${name}/panel.png`, { signal, timeout: 40000 });

/** Für Gäste: ansehen ohne Regler. */
function onlyLook(ctx, photo) {
  const view = panelView({ alt: t('How the frame shows the photo “{photo}”', { photo: titleOf(photo) }) });
  const failed = h('div');
  hint(view, { photo: photo.filename }, { signal: ctx.signal });
  const draw = () => saved(photo.filename, ctx.signal).then((b) => { fill(failed); return view.show(b); }).catch((error) => { if (!isAborted(error)) fill(failed, problem(error, { retry: draw })); });
  draw();
  return h('div', { class: 'photos-vorschau' }, view, failed, h('h2', null, titleOf(photo)),
    photo.taken_at && h('p', { class: 'feld__hinweis' }, t('Taken {taken_at}', { taken_at: dayTime(photo.taken_at) })));
}

function editor(ctx, photo, back) {
  const name = photo.filename;
  const patch = (body) => api.patch(url`/api/photos/${name}`, body);
  const draft = ctx.draft({
    key: `foto:${name}`, label: t('Photo “{shorten}”', { shorten: shorten(titleOf(photo), 28) }),
    value: settings(photo),
    // Nur Geändertes: Was ein anderes Gerät inzwischen eingestellt hat, bleibt.
    save: async (v) => {
      const change = Object.fromEntries(Object.entries(v).filter(([k, x]) => !same(x, draft.saved[k])));
      if (change.adjust && same(change.adjust, PLAIN)) change.adjust = null;
      await patch(change);
    },
  });
  const extra = () => ({ ...draft.value, adjust: same(draft.value.adjust, PLAIN) ? null : draft.value.adjust, hidden: photo.hidden, taken_at: photo.taken_at, no_memory: photo.no_memory });

  // --- echtes Panelbild vom Rahmen ---
  const view = panelView({ alt: t('How the frame shows the photo “{photo}”', { photo: titleOf(photo) }) });
  const state = h('p', { class: 'photos-stand', role: 'status' });
  const failed = h('div');
  let timer;
  let asked = '';
  hint(view, { photo: name }, { signal: ctx.signal });
  const draws = can('POST /api/render');
  const preview = (wait = 300) => {
    if (!draws && draft.dirty) { asked = ''; state.textContent = t('The picture above shows the saved version. After saving you’ll see your change.'); return; }
    const key = JSON.stringify(extra());
    if (key === asked) return;
    clearTimeout(timer);
    timer = setTimeout(async () => {
      asked = key;
      const slow = setTimeout(() => { state.textContent = t('Drawing'); }, 400);
      try {
        const answer = draws ? await renderPage({ photo: { name, extra: extra() } }, { clientId: 'fotos-bearbeiten', signal: ctx.signal }) : await saved(name, ctx.signal);
        if (key !== asked) return;
        await view.show(answer);
        state.textContent = t('How it looks on the frame');
        fill(failed);
      } catch (error) {
        // 409: eine neuere Anfrage war schneller.
        if (isAborted(error) || error.kind === 'conflict' || key !== asked) return;
        asked = '';
        state.textContent = t('The preview isn’t up to date right now');
        fill(failed, problem(error, { retry: () => preview(0) }));
      } finally { clearTimeout(slow); }
    }, wait);
  };
  ctx.signal.addEventListener('abort', () => clearTimeout(timer), { once: true });

  // --- wichtige Stelle antippen, Ausschnitt sofort sehen ---
  // Das Original bleibt auf dem Rahmen ungedreht; die Drehung wird hier nachgezeichnet.
  const source = new Image();
  setImage(source, original(name));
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
  const spot = h('div', { class: 'photos-stelle', tabindex: '0', role: 'group', aria: { label: t('Choose the important spot: tap or move with the arrow keys') } }, image, frame, marker);
  const crops = SHAPES.map(([label, w, hgt]) => {
    const canvas = h('canvas', { width: w / 2, height: hgt / 2, role: 'img', aria: { label: t('Crop {label}', { label }) } });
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

  const fit = choiceField({ label: t('How should the photo fill the space?'), options: [{ value: 'cover', label: t('Fill completely'), text: t('Edges are cut off') }, { value: 'contain', label: t('Show the whole photo'), text: t('with a white border') }], value: draft.value.fit, onChange: (v) => draft.set({ fit: v }) });
  const cropHint = h('p', { class: 'feld__hinweis' });
  const center = button({ label: t('Spot back to center'), kind: 'quiet', small: true, onClick: () => draft.set({ focus: null }) });

  const adjust = (key, v) => draft.set((old) => ({ ...old, adjust: { ...old.adjust, [key]: v } }));
  const auto = switchField({ label: t('Enhance automatically'), hint: t('Adjusts brightness and sharpness to the display.'), value: draft.value.adjust.auto, onChange: (v) => adjust('auto', v) });
  const sliders = [
    ['brightness', sliderField({ label: t('Brightness'), ends: [t('Darker'), t('Lighter')], reset: 0, format: signed, value: draft.value.adjust.brightness, onInput: (v) => adjust('brightness', v) })],
    ['contrast', sliderField({ label: t('Contrast'), ends: [t('Softer'), t('Stronger')], reset: 0, format: signed, value: draft.value.adjust.contrast, onInput: (v) => adjust('contrast', v) })],
    ['sharpness', sliderField({ label: t('Sharpness'), ends: [t('Soft'), t('Sharp')], reset: 0, format: signed, value: draft.value.adjust.sharpness, onInput: (v) => adjust('sharpness', v) })],
    ['lift', sliderField({ label: t('Brighten dark photos'), min: 0, ends: [t('Not at all'), t('Strongly')], reset: 50, value: draft.value.adjust.lift, onInput: (v) => adjust('lift', v) })],
  ];
  const lift = sliders[3][1];
  const title = textField({ label: t('Title'), optional: true, maxlength: 120, hint: t('Helps you find it again. Doesn’t appear on the display.'), value: draft.value.title, onChange: (v) => draft.set({ title: v }) });
  const caption = textField({ label: t('Text on the picture'), optional: true, maxlength: 120, hint: t('Shown on the display at the bottom left of the photo.'), value: draft.value.caption, onChange: (v) => draft.set({ caption: v }) });

  const sync = () => {
    paint();
    const contain = draft.value.fit === 'contain';
    cropHint.textContent = contain ? t('Nothing is cut off.') : t('Tap the most important part of the photo. The crop follows it.');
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
    label: photo.hidden ? t('Show again') : t('Hide|plan'), icon: photo.hidden ? 'eye' : 'eye-off', busy: t('One moment'),
    onClick: async () => {
      const set = async (hidden) => {
        await patch({ hidden });
        photo.hidden = hidden;
        hide.setLabel(hidden ? t('Show again') : t('Hide|plan'));
        note.hidden = !hidden;
      };
      const before = photo.hidden;
      await set(!before);
      undoBar({ text: before ? t('Photo shown again') : t('Photo hidden. The frame no longer shows it on its own.'), undo: () => set(before) });
    },
  });
  const note = h('p', { class: 'marke', hidden: !photo.hidden }, t('Hidden: the frame doesn’t show this photo on its own.'));
  const noMemory = photo.taken_at && switchField({
    label: t('Don’t show as a memory'), hint: t('Then it won’t appear under “3 years ago today”.'), value: photo.no_memory,
    onChange: async (v) => {
      try { await patch({ no_memory: v }); photo.no_memory = v; } catch (error) {
        if (isAborted(error)) return;
        noMemory.value = photo.no_memory;
        noMemory.setError(t('That wasn’t saved. Please try again.'));
      }
    },
  });
  const turn = button({
    label: t('Rotate right'), icon: 'refresh-cw', busy: t('Rotating'),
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
      undoBar({ text: t('Photo rotated'), undo: () => set(before) });
    },
  });
  const earlier = can('GET /api/photos/{f}/history') && button({
    label: t('Earlier settings'), icon: 'history', busy: t('One moment'),
    onClick: async () => {
      const list = (await api.get(url`/api/photos/${name}/history`, { signal: ctx.signal })).map((x) => ({ at: stamp(x.timestamp), value: settings(x.extra) }))
        .filter((x, i, all) => !same(x.value, draft.value) && (!i || !same(x.value, all[i - 1].value)));
      const chosen = await openDialog({ title: t('Earlier settings'), body: (d) => (list.length
        ? h('div', { class: 'zeilenliste' }, list.map((x) => row({ title: t('In use until {at}', { at: dayTime(x.at) }), text: describe(x.value), icon: 'history', onClick: () => d.close(x.value) })))
        : h('p', null, t('There are no other settings for this photo yet.'))) }).result;
      if (!chosen) return;
      draft.set(chosen);
      refill();
    },
  });
  const trash = button({
    label: t('Move to trash'), icon: 'trash-2', kind: 'danger', busy: t('One moment'),
    onClick: async () => {
      const answer = await api.post('/api/photos/bulk', { names: [name], action: 'trash' });
      if (answer.failed.length) throw new ApiError('rejected', answer.failed[0].message);
      draft.park(); // „Rückgängig“ bringt auch Ungespeichertes zurück
      ctx.navigate(back.href, { replace: true });
      undoBar({ text: t('Photo moved to trash'), undo: async () => { await api.post(url`/api/trash/${name}/restore`); ctx.navigate(ctx.link('fotos', 'bild', name)); } });
    },
  });

  const show = showControl({
    kind: 'plain', signal: ctx.signal,
    before: async () => !draft.dirty || draft.save(),
    override: () => ({ show: { type: 'photo', name }, until: null }),
  });

  const el = h('div', { class: 'photos-editor' },
    show,
    h('div', { class: 'photos-editor__ausschnitt' }, section({ title: t('Crop'), children: h('div', { class: 'stapel' }, note, cropHint, h('div', { class: 'photos-ausschnitte' }, crops.map((c) => c.el)), spot, center, fit) })),
    h('div', { class: 'photos-wirkung' },
      h('div', { class: 'photos-vorschau' }, view, state),
      h('div', { class: 'photos-editor__regler' }, failed, section({ title: t('Look'), children: h('div', { class: 'stapel' }, auto, sliders.map(([, f]) => f)) }))),
    h('div', { class: 'photos-editor__rest' },
      section({ title: t('More'), children: h('div', { class: 'stapel' }, title, caption,
        photo.taken_at && h('p', { class: 'feld__hinweis' }, t('Taken {taken_at}', { taken_at: dayTime(photo.taken_at) })),
        noMemory,
        buttonRow(button({ label: t('Choose albums'), icon: 'folder', onClick: async () => { await albumsOfPhoto(name); } }), hide, turn, earlier, trash)) })),
    saveBar(draft));
  sync();
  return el;
}
