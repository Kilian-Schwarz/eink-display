// Unterwegs kommt jede Antwort von einem Rahmen, der auch manipuliert sein kann. Hier wird sie auf das gebracht, womit die
// Oberfläche rechnet: Felder mit falschem Typ fallen auf ihre Vorgabe, unbrauchbare Einträge fallen weg, unbekannte Felder auch.
// Passt eine Antwort im Ganzen nicht, wirft check(), und der Bereich zeigt eine Fehlermeldung. Zu Hause läuft das nicht.
// Neues Feld in der Schnittstelle, das die Oberfläche unterwegs liest? Dann hier eintragen (Test: eink-web/dev/shape-pruefung.mjs).
import { t } from './sprache.js';

class Unfit extends Error {}
const bad = () => { throw new Unfit(); };

/** Steuerzeichen und Umschalter der Schreibrichtung: Damit ließe sich ein Name anders lesen, als er ist. */
export const clean = (text) => text.replace(/[\u0000-\u0008\u000B-\u001F\u007F-\u009F\u061C\u200B\u200E\u200F\u2028-\u202E\u2060\u2066-\u2069\uFEFF]/g, '');
const text = (max) => (v) => (typeof v === 'string' ? clean(v.slice(0, max * 2)).slice(0, max) : bad());
const name = text(200);
/** Kennung oder Dateiname. Landet in Adressen, darum streng. */
const id = (v) => (typeof v === 'string' && v.length <= 200 && v !== '.' && v !== '..' && v.trim() && clean(v) === v && !/[/\\]/.test(v) && !Object.hasOwn(Object.prototype, v) ? v : bad());
const flag = (v) => (typeof v === 'boolean' ? v : bad());
const num = (min, max) => (v) => (typeof v === 'number' && v >= min && v <= max ? v : bad());
const count = num(0, 1e9);
const when = (v) => { const t = typeof v === 'string' && v.length < 40 ? Date.parse(v) : NaN; return t > -2e12 && t < 5e12 ? v : bad(); }; // 1906 bis 2128
const like = (pattern) => (v) => (typeof v === 'string' && pattern.test(v) ? v : bad());
const one = (...all) => (v) => (all.includes(v) ? v : bad());
/** Fehlt das Feld oder passt es nicht, gilt die Vorgabe, sonst null. Ausdrücklich undefined heißt: Das Feld fehlt auch danach. */
const or = (shape, ...rest) => (v) => { try { return shape(v); } catch { const [fallback] = rest.length ? rest : [null]; return typeof fallback === 'function' ? fallback() : fallback; } };
/** Darf fehlen oder null sein. Falsch darf es nicht sein. */
const maybe = (shape) => (v) => (v === undefined || v === null ? v : shape(v));
const isObject = (v) => !!v && typeof v === 'object' && !Array.isArray(v);
const object = (fields, { rest = false } = {}) => (v) => {
  if (!isObject(v)) bad();
  const out = rest ? { ...v } : {};
  for (const [key, shape] of Object.entries(fields)) {
    const value = shape(Object.hasOwn(v, key) ? v[key] : undefined);
    if (value !== undefined) out[key] = value;
  }
  return out;
};
/** Unbrauchbare Einträge fallen weg. key: Feld, das nur einmal vorkommen darf. */
const list = (shape, max, key) => (v) => {
  if (!Array.isArray(v)) bad();
  const out = []; const seen = new Set();
  for (const x of v) {
    if (out.length >= max) break;
    try { const y = shape(x); if (key) { if (seen.has(y[key])) continue; seen.add(y[key]); } out.push(y); } catch { /* weg damit */ }
  }
  return out;
};
/** Ganz oder gar nicht: für alles, was die Oberfläche wieder zurückschreibt. */
const strict = (shape, max) => (v) => (Array.isArray(v) && v.length <= max ? v.map(shape) : bad());

const page = (v) => {
  if (v === 'builtin') return v;
  const { design, photo } = object({ design: maybe(id), photo: maybe(id) })(v);
  return design ? { design } : photo ? { photo } : bad();
};
const reason = object({ kind: one('override', 'occasion', 'weekly', 'default', 'fallback'), entry: or(id, undefined) });
const label = or(name, undefined);

const forecast = or(object({
  used_percent: or(num(0, 1e6)), age_percent: or(num(0, 1e6)), per_day_full: or(count, 0), per_day_partial: or(count, 0),
  years_left: or(num(0, 1000)), limited_by: or(one('age', 'refreshes')), level: or(one('ok', 'pace', 'near', 'reached'), 'ok'),
}), () => ({ used_percent: null, age_percent: null, per_day_full: 0, per_day_partial: 0, years_left: null, limited_by: null, level: 'ok' }));
const strikes = object({ voll: count, grau: count, schnell: count, teil: count });
const status = object({
  language: or(one('de', 'en'), 'de'),
  shown: or(object({ hash: id, page, reason: or(reason), since: when, label })),
  next: or(object({ at: when, page, reason: or(reason), label })),
  following: or(object({ id, name, title: or(name, ''), since: or(when), waits: or(flag, false), ended: or(flag, false) }), undefined),
  override: or(object({ show: object({ type: or(name, undefined), id: or(id, undefined), name: or(id, undefined), hold: or(flag, undefined) }), until: or(when) })),
  panel: object({ mode: or(one('mono', 'gray4', 'color6'), 'mono'), state: or(one('idle', 'refreshing', 'error'), 'idle'), last_full: or(when), last_partial: or(when), next_full_allowed_s: or(count, 0) }),
  wear: or(object({ full: or(count, 0), partial: or(count, 0), at_least: or(flag, false), forecast }), undefined),
  clock: object({
    synced: or(flag, true), time: or(when, undefined), timezone: or(like(/^[A-Za-z][\w+/-]{0,60}$/), undefined), tick_s: or(num(1, 86400), 300), design: or(id), seconds: or(flag, false),
    possible: or(flag, false), why: (v) => (v ? t('You can see why at home under “Settings”. They wait until the frame allows them again.') : null), per_day: or(count), days_left: or(count), rated: or(count), left: or(count), fastest_s: or(num(1, 86400), 60), actual_s: or(num(1, 86400)), until: or(when), plain: or(flag, false),
    options: or(list(object({ step: num(1, 86400), per_day: count, days_left: or(count), extra_wh_day: or(count, 0) }), 20), () => []),
  }),
  sources: or(list(object({ key_label: name, fetched_at: or(when), failing_since: or(when) }), 30), () => []),
  net: or(object({ name: or(name), mode: or(one('online', 'unmanaged'), 'online') }), () => ({ mode: 'online' })),
  storage: or(object({ free_mb: count }), () => ({})),
  uptime_s: or(count, 0), version: or(name), offline: or(flag, false),
});

const extra = {
  focus: or(object({ x: num(0, 1), y: num(0, 1) })), fit: or(one('cover', 'contain'), 'cover'), hidden: or(flag, false), no_memory: or(flag, false),
  adjust: or(object({ auto: or(flag, true), brightness: or(num(-128, 127), 0), contrast: or(num(-128, 127), 0), sharpness: or(num(-128, 127), 0), lift: or(num(0, 255), 50) })),
  taken_at: or(when), caption: or(text(2000), ''), title: or(name, undefined), rotate: or(num(0, 270), 0),
};
const photo = object({
  filename: id, original_name: or(name, ''), uploaded_at: or(when), size: or(count, 0), width: or(num(1, 1e6), 800), height: or(num(1, 1e6), 480),
  mime_type: or(name, ''), has_thumb: or(flag, false), ...extra, albums: or(list(id, 1000), () => []),
});
const album = object({ id, name, photos: or(list(id, 50000), () => []) });
const names = or(list(name, 1000), () => []);
const trashed = object({
  name: id, deleted_at: when, size: or(count, 0), extra: or(object(extra), () => ({})), albums: or(list(id, 1000), () => []),
  uses: or(object({ pages: names, versions: or(count, 0), version_pages: names, plan: or(flag, false) })),
});
/** Verschachtelte Angaben, die unverändert zurückgehen: Größe und Tiefe begrenzt, sonst nichts daran geändert. */
const tree = (max = 60000) => (v) => {
  let left = max;
  const walk = (x, deep) => {
    if ((left -= 1) < 0 || deep > 14) bad();
    if (typeof x === 'string') return x.length <= 200000 ? x : bad();
    if (x === null || ['number', 'boolean'].includes(typeof x)) return x;
    if (Array.isArray(x)) return x.map((y) => walk(y, deep + 1));
    return isObject(x) ? Object.fromEntries(Object.entries(x).filter(([k]) => !Object.hasOwn(Object.prototype, k)).map(([k, y]) => [k, walk(y, deep + 1)])) : bad();
  };
  return walk(v, 0);
};
const both = (first, then) => (v) => then(first(v));
const element = object({ id, type: like(/^[a-z_]{1,40}$/), x: num(-1e5, 1e5), y: num(-1e5, 1e5), width: num(0, 1e5), height: num(0, 1e5), properties: (v) => (isObject(v) ? v : bad()) }, { rest: true });
// Eine Seite geht beim Speichern ganz zurück. Darum fällt nichts still weg.
const fullPage = both(tree(), object({ id, name, canvas: (v) => (isObject(v) ? v : bad()), elements: strict(element, 2000), nur_zuhause: or(flag, false) }, { rest: true }));
const template = both(tree(), object({ id, name, elements: or(strict(element, 2000), undefined) }, { rest: true }));
const past = or(like(/^\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d[\w-]*$/));
const versions = object({ items: list(object({ timestamp: (v) => past(v) ?? bad(), description: or(name, '') }, { rest: true }), 500), total: or(count, 0), next: past, damaged: or(count, 0) });
/** Die Ortssuche liefert die Koordinaten als Text. */
const grad = (max) => (v) => num(-max, max)(typeof v === 'string' && /^-?\d{1,3}(\.\d+)?$/.test(v) ? Number(v) : v);
const place = or(object({ name, lat: or(num(-90, 90), undefined), lon: or(num(-180, 180), undefined) }));
const prefs = both(tree(), object({ place, people: or(list(object({ name, day: (v) => day(v) }, { rest: true }), 1000), () => []), device_name: or(name, ''), holiday_state: or(name, '') }, { rest: true }));
const settings = both(tree(2000), object({ sleep_start: or(text(5)), sleep_end: or(text(5)) }, { rest: true }));
/** Nur angesehen, nichts davon wird zu einer Adresse. */
const facts = both(tree(), (v) => (isObject(v) ? v : bad()));
const drawn = object({
  hash: or(name, ''), width: num(1, 5000), height: num(1, 5000), mode: one('mono', 'gray4', 'color6'), png: like(/^[A-Za-z0-9+/=]{20,}$/),
  boxes: or(list(object({ id, state: or(name, 'ok') }, { rest: true }), 2000), () => []), loading: or(flag, false), nur_zuhause: or(flag, false),
});
const design = object({ id, name, nur_zuhause: or(flag, undefined), active: or(flag, false), created_at: or(when), updated_at: or(when), element_count: or(count, 0), folder: or(id), damaged: or(flag, undefined) });

const show = (v) => object({ type: one('design', 'album', 'photo', 'playlist'), ...(v?.type === 'photo' ? { name: id } : { id }) }, { rest: true })(v);
const clock = like(/^([01]\d|2[0-3]):[0-5]\d$|^24:00$/);
const day = like(/^(\d{4}-)?(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])$/);
const dates = (v) => { const d = object({ from: day, to: day, yearly: maybe(flag) }, { rest: true })(v); return (d.from.length === 5) === !!d.yearly && d.from.length === d.to.length ? d : bad(); };
const span = object({ from: clock, to: clock }, { rest: true });
// Der Plan geht beim Speichern ganz zurück an den Rahmen. Darum bleibt Unbekanntes stehen, und nichts fällt still weg.
const plan = object({
  default: maybe(show),
  playlists: strict(object({ id, name, every_minutes: num(1, 1e6), order: maybe(one('listed', 'shuffle', 'date')), items: strict(show, 5000) }, { rest: true }), 500),
  entries: strict(object({ id, name, enabled: flag, show, when: object({ dates: maybe(dates), weekdays: maybe(strict(one('mo', 'tu', 'we', 'th', 'fr', 'sa', 'su'), 7)), time: maybe(span) }, { rest: true }) }, { rest: true }), 500),
}, { rest: true });
const planAnswer = object({ plan, rev: (v) => (typeof v === 'number' ? num(0, 2 ** 53)(v) : text(100)(v)) });

const thumbs = (v) => {
  const items = isObject(v) && isObject(v.items) ? v.items : bad();
  const one = object({ v: like(/^[\w.-]{1,80}$/), fresh: or(flag, false) });
  const out = {};
  for (const [key, x] of Object.entries(items).slice(0, 5000)) if (/^(builtin$|design:|photo:|version:)/.test(key) && key.length < 300) try { out[key] = one(x); } catch { /* weg damit */ }
  return { items: out };
};
const photosOf = (max) => object({ photos: list(photo, max, 'filename'), total: count, page: or(count, 1), limit: or(count, max), own: or(count), bundled_missing: or(count, 0) });

/** Weg ohne Kennung im Pfad ({f}) -> Form der Antwort. Eine Route, die hier fehlt, liefert nichts, worauf die Oberfläche baut. */
const share = one('all', 'lead', 'follow');
const frameCard = object({ id, name, addr: () => '', panel: object({ model: or(id, ''), mode: or(one('mono', 'gray4', 'color6'), 'mono') }) });
const linkState = (v) => (isObject(v) ? object({ needs_update: object({ who: id }) })(v) : one('same', 'transferring', 'unreachable', 'unknown', 'low_space')(v));
const frames = object({
  me: frameCard, lost: () => [], pairing: () => null, may_look: or(flag, null), ask_look: () => false,
  peers: list(object({
    card: frameCard, state: linkState, last_ok: or(when), waiting: or(count, 0), done: or(count, 0), total: or(count, 0), showing: or(name),
    held: or(count, 0),
    mode: or(share, 'all'), switching: or(share, undefined), kept: or(one('wifi', 'hidden', 'missing', 'too_big'), undefined), paused: or(flag, false), ended: or(flag, false),
    apart: or(flag, false), way: or(one('wifi', 'internet')), shelf: or(one('open', 'closed', 'needs_update'), undefined),
  }), 10),
});
const picture = (v) => (typeof v === 'string' && v.length < 6e5 && /^data:image\/(png|jpeg);base64,[A-Za-z0-9+/]+=*$/.test(v) ? v : bad());
const gap = one('calendar', 'hass', 'devices', 'place', 'feed', 'url', 'date', 'wifi', 'photo');
const part = object({ kind: one('page', 'photo', 'album', 'all'), id: (v) => (v === '' ? '' : name(v)), title: or(text(200), ''), size: or(num(0, 1e15), 0), count: or(count, 0), memory: or(flag, undefined), gaps: or(list(gap, 9), []), lacks: or(one('hidden', 'gone'), undefined) });
const clockSpan = object({ from: text(10), to: text(10) });
const foreign = object({ id: text(40), name: text(200), enabled: flag, every_minutes: or(num(1, 1e6), undefined), order: or(one('listed', 'shuffle', 'date'), 'listed'), parts: list(part, 60),
  when: object({ dates: or(object({ from: text(10), to: text(10), yearly: flag }), null), weekdays: list(one('mo', 'tu', 'we', 'th', 'fr', 'sa', 'su'), 7), time: or(clockSpan, null) }) });
const shelf = object({ entries: or(list(foreign, 500), undefined), id, name, total: count, page: count, pages: count, room: num(0, 1e15),
  list: list(object({ id: name, title: or(text(200), ''), width: count, height: count, size: num(0, 1e15), count: or(count, undefined), added: when, here: flag, template: or(flag, undefined), gaps: or(list(gap, 9), undefined) }), 200) });
const take = object({ what: or(one('', 'photos', 'pages', 'albums', 'plan'), ''), gaps: or(list(gap, 9), []), nr: count, state: one('none', 'running', 'done', 'stopped', 'broken', 'undone'), id: or(id, ''), name: or(name, ''),
  total: count, done: count, fresh: or(count, 0), open: or((v) => (v === '' ? '' : name(v)), ''), added: list(name, 200), here: count, failed: count, shown: flag,
  error: or(object({ code: text(40), message: text(300) }), undefined) });
const SHAPES = {
  'GET /api/status': status,
  'GET /api/panel': object({ state: one('ready', 'checking', 'confirm', 'choose', 'unsupported', 'no_hardware'), display_type: or(id, undefined) }),
  'GET /api/leben': object({ zaehler: strikes, frueher: strikes, summe: strikes, seit: or(num(0, 5e9)), stunden: count, starts: count, display: or(id), prognose: forecast, sichern: object({ an: flag }) }),
  'GET /api/thumbs': thumbs,
  'GET /api/photos': (v, limit) => photosOf(limit)(v),
  'GET /api/albums': list(album, 2000, 'id'),
  'GET /api/trash': list(trashed, 5000, 'name'),
  'GET /api/designs': object({ designs: list(design, 2000, 'id') }),
  'GET /api/page-folders': list(object({ id, name, count: or(count, 0) }), 500, 'id'),
  'GET /api/plan': planAnswer,
  'PUT /api/plan': planAnswer,
  'GET /api/plan/timeline': object({ segments: list(object({ from: when, to: when, target: page, reason: or(reason), label }), 2000) }),
  'POST /api/photos': object({ filename: id, warnings: or(list(one('dark', 'small', 'duplicate'), 20), () => []), duplicate_of: or(id) }),
  'PATCH /api/photos/{f}': photo,
  'POST /api/photos/bulk': object({ ok: list(id, 50000), failed: list(object({ name: or(name, ''), message: () => t('The frame did not do this. Reload the page and check.') }), 50000) }),
  'POST /api/albums': album,
  'PATCH /api/albums/{f}': album,
  'POST /api/show_now': object({ accepted: or(flag, true), starts_in_s: or(num(0, 3600), 0), takes_s: or(num(0, 300), 5) }),
};
Object.assign(SHAPES, {
  'GET /api/prefs': prefs, 'PATCH /api/prefs': prefs, 'GET /settings': settings, 'POST /update_settings': facts,
  'POST /api/designs': fullPage, 'GET /api/designs/{f}': fullPage, 'PUT /api/designs/{f}': fullPage, 'PATCH /api/designs/{f}': facts,
  'POST /api/designs/{f}/duplicate': fullPage, 'GET /api/designs/{f}/history': versions, 'POST /api/designs/{f}/history/{f}/restore': facts,
  'GET /api/designs/{f}/history/{f}': object({ saved_at: when, design: fullPage }),
  'GET /api/gone-designs': list(object({ id, name, deleted_at: or(when) }, { rest: true }), 5000, 'id'), 'POST /api/gone-designs/{f}/restore': facts,
  'GET /api/gone-templates': list(object({ id, name, deleted_at: or(when) }, { rest: true }), 5000, 'id'), 'POST /api/gone-templates/{f}/restore': facts,
  'GET /api/templates/{f}': template, 'POST /api/templates': template, 'PATCH /api/templates/{f}': template, 'POST /api/templates/{f}/duplicate': template,
  'GET /api/templates': both(tree(), (v) => (Array.isArray(v) ? list(template, 1000, 'id')(v) : object({ templates: list(template, 1000, 'id') }, { rest: true })(v))),
  'POST /api/page-folders': object({ id, name }, { rest: true }), 'PATCH /api/page-folders/{f}': facts,
  'POST /api/render': drawn, 'POST /api/widget_content': object({ content: or(text(20000), '') }), 'GET /api/widget_layouts/{f}': facts,
  'GET /location_search': list(object({ name, lat: grad(90), lon: grad(180) }, { rest: true }), 50),
  'GET /api/plan/history': versions, 'GET /api/plan/history/{f}': both(tree(), object({ plan }, { rest: true })),
  'GET /api/photos/{f}/history': facts, 'GET /api/media/images': facts,
  'GET /api/media/fonts': object({ fonts: list(both(tree(200), facts), 1000) }, { rest: true }),
  'GET /api/device/energy': facts, 'PATCH /api/device/energy': facts, 'GET /api/device/storage': facts, 'GET /api/device/update': facts,
  'POST /api/device/update/check': facts, 'POST /api/device/update/install': facts,
});
Object.assign(SHAPES, {
  'POST /api/media/images/upload': facts, 'POST /api/trigger_refresh': facts, 'POST /api/clock/seconds': facts, 'DELETE /api/clock/seconds': facts,
  'POST /api/pickups': facts, 'GET /api/frames': frames, 'POST /api/frames/{f}/mirror': object({}),
  'GET /api/frames/{f}/shelf/{f}': shelf, 'GET /api/frames/{f}/shelf/{f}/images': object({ images: list(object({ id: name, src: picture }), 12) }),
  'POST /api/frames/{f}/take': take, 'GET /api/frames/take': take, 'DELETE /api/frames/take': take,
  'GET /api/malen': facts, 'POST /api/malen': facts,
  'POST /api/frames/take/resume': take, 'POST /api/frames/take/undo': take,
});
SHAPES['DELETE /api/show_now'] = SHAPES['POST /api/show_now'];

const pattern = (path) => path.replace(/^(\/api\/(?:photos|albums|designs|templates|gone-designs|gone-templates|page-folders|widget_layouts|frames|plan\/history))\/(?!bulk$)[^/]+/, '$1/{f}').replace(/(\/history|\/shelf)\/(?!\{f\})[^/]+/, '$1/{f}');
/** Antwort eines Rahmens in brauchbarer Form; wirft, wenn sie im Ganzen nicht passt. Unbekannte Wege ergeben null. */
export function check(method, path, data) {
  const at = new URL(path, 'http://rahmen');
  const shape = SHAPES[`${method} ${at.pathname}`] || SHAPES[`${method} ${pattern(at.pathname)}`];
  if (!shape) return null;
  return shape(data, Math.min(500, Number(at.searchParams.get('limit')) || 500));
}

const code = or(like(/^\w{1,40}$/), '');
/** Was zu einer abgelehnten Anfrage kommt: nur die Codes und zwei Zahlen. Der Satz des Rahmens geht nicht weiter, api.js hat eigene. */
export function checkError(v) {
  if (!isObject(v)) return null;
  const said = [v.message, v.text].map((t) => (typeof t === 'string' ? /höchstens (\d{1,3})-mal in der Stunde.{0,200}In (einer|\d{1,2}) Minuten? geht/.exec(t.slice(0, 400)) : null)).find(Boolean);
  return { code: code(v.code), rahmen: code(v.rahmen), grenze: said ? { mal: Number(said[1]), minuten: said[2] === 'einer' ? 1 : Number(said[2]) } : null };
}
