// Unterwegs kommt jede Antwort von einem Rahmen, der auch manipuliert sein kann. Hier wird sie auf das gebracht, womit die
// Oberfläche rechnet: Felder mit falschem Typ fallen auf ihre Vorgabe, unbrauchbare Einträge fallen weg, unbekannte Felder auch.
// Passt eine Antwort im Ganzen nicht, wirft check(), und der Bereich zeigt eine Fehlermeldung. Zu Hause läuft das nicht.
// Neues Feld in der Schnittstelle, das die Oberfläche unterwegs liest? Dann hier eintragen (Test: eink-web/dev/shape-pruefung.mjs).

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
/** Fehlt das Feld oder passt es nicht, gilt die Vorgabe. */
const or = (shape, fallback = null) => (v) => { try { return shape(v); } catch { return typeof fallback === 'function' ? fallback() : fallback; } };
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

const status = object({
  shown: or(object({ hash: id, page, reason: or(reason), since: when, label })),
  next: or(object({ at: when, page, reason: or(reason), label })),
  override: or(object({ show: object({ type: or(name, undefined), id: or(id, undefined), name: or(id, undefined), hold: or(flag, undefined) }), until: or(when) })),
  panel: object({ mode: or(one('mono', 'gray4', 'color6'), 'mono'), state: or(one('idle', 'refreshing', 'error'), 'idle'), last_full: or(when), last_partial: or(when), next_full_allowed_s: or(count, 0) }),
  wear: or(object({ full: or(count, 0), partial: or(count, 0), at_least: or(flag, false) }), undefined),
  clock: object({
    synced: or(flag, true), time: or(when, undefined), timezone: or(like(/^[A-Za-z][\w+/-]{0,60}$/), undefined), tick_s: or(num(1, 86400), 300), design: or(id), seconds: or(flag, false),
    possible: or(flag, false), why: (v) => (v ? 'Warum, steht zu Hause unter „Gerät“. Sie warten, bis der Rahmen sie wieder zulässt.' : null), per_day: or(count), days_left: or(count), rated: or(count), left: or(count), fastest_s: or(num(1, 86400), 60), actual_s: or(num(1, 86400)), until: or(when), plain: or(flag, false),
    options: or(list(object({ step: num(1, 86400), per_day: count, days_left: or(count), extra_wh_day: or(count, 0) }), 20), () => []),
  }),
  sources: or(list(object({ key_label: name, fetched_at: or(when), failing_since: or(when) }), 30), () => []),
  net: or(object({ name: or(name) }), () => ({})),
  storage: or(object({ free_mb: count }), () => ({})),
  version: or(name), offline: or(flag, false),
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
const design = object({ id, name, active: or(flag, false), created_at: or(when), updated_at: or(when), element_count: or(count, 0), folder: or(id), damaged: or(flag, undefined) });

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
const photosOf = (max) => object({ photos: list(photo, max, 'filename'), total: count, page: or(count, 1), limit: or(count, max) });

/** Weg ohne Kennung im Pfad ({f}) -> Form der Antwort. Eine Route, die hier fehlt, liefert nichts, worauf die Oberfläche baut. */
const SHAPES = {
  'GET /api/status': status,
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
  'POST /api/photos/bulk': object({ ok: list(id, 50000), failed: list(object({ name: or(name, ''), message: () => 'Der Rahmen hat das nicht ausgeführt. Lade die Seite neu und sieh nach.' }), 50000) }),
  'POST /api/albums': album,
  'PATCH /api/albums/{f}': album,
  'POST /api/show_now': object({ accepted: or(flag, true), starts_in_s: or(num(0, 3600), 0), takes_s: or(num(0, 300), 5) }),
};
SHAPES['DELETE /api/show_now'] = SHAPES['POST /api/show_now'];

/** Antwort eines Rahmens in brauchbarer Form; wirft, wenn sie im Ganzen nicht passt. Unbekannte Wege ergeben null. */
export function check(method, path, data) {
  const at = new URL(path, 'http://rahmen');
  const shape = SHAPES[`${method} ${at.pathname}`] || SHAPES[`${method} ${at.pathname.replace(/^(\/api\/(?:photos|albums))\/[^/]+$/, '$1/{f}')}`];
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
