// Fotos, Alben und Papierkorb mit Gedächtnis (bis zum Neustart), Antworten wie Vertrag 3.5.
// GET /dev/fotos?reset=1 setzt zurück.
let photos; let albums; let trash; let files; let count;
const missing = [404, { code: 'not_found', message: 'Dieses Foto gibt es nicht mehr.' }];

export function reset() { photos = null; albums = [{ id: 'a-urlaub', name: 'Urlaub', photos: [] }]; trash = []; files = new Map(); count = 0; }
reset();

let seeding;
const seed = (initial) => (photos ? null : (seeding ||= load(initial).finally(() => { seeding = null; })));
async function load(initial) {
  const list = (await initial()).photos;
  photos = list.map(({ albums: of, ...p }) => { if (of.includes('a-urlaub')) albums[0].photos.push(p.filename); return p; });
}
const view = (p) => ({ ...p, albums: albums.filter((a) => a.photos.includes(p.filename)).map((a) => a.id) });
const find = (name) => photos.find((p) => p.filename === name);
function toTrash(name) {
  const p = find(name);
  if (!p) return false;
  trash.push({ name, deleted_at: new Date().toISOString(), extra: { rotate: p.rotate, focus: p.focus, fit: p.fit, hidden: p.hidden, adjust: p.adjust, taken_at: p.taken_at, title: p.title, caption: p.caption }, albums: albums.filter((a) => a.photos.includes(name)).map((a) => a.id), photo: p });
  photos = photos.filter((x) => x !== p);
  for (const a of albums) a.photos = a.photos.filter((x) => x !== name);
  return true;
}
/** Vorschaubild eines gedrehten Fotos: wie der Rahmen, hier als SVG um das Bild herum. */
export function turned(name, buffer, type) {
  const degrees = find(name)?.rotate;
  if (!degrees) return null;
  const [width, height] = size(buffer);
  const [w, h] = degrees % 180 ? [height, width] : [width, height];
  return Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><image href="data:${type};base64,${buffer.toString('base64')}" width="${width}" height="${height}" transform="translate(${w / 2} ${h / 2}) rotate(${degrees}) translate(${-width / 2} ${-height / 2})"/></svg>`);
}
function size(buffer) {
  if (buffer.readUInt32BE(0) === 0x89504e47) return [buffer.readUInt32BE(16), buffer.readUInt32BE(20), 'image/png'];
  for (let i = 2; i + 9 < buffer.length;) {
    const marker = buffer[i + 1];
    if (marker >= 0xc0 && marker <= 0xc3) return [buffer.readUInt16BE(i + 7), buffer.readUInt16BE(i + 5), 'image/jpeg'];
    i += 2 + buffer.readUInt16BE(i + 2);
  }
  return null;
}
async function upload(data) {
  const form = await new Response(data.multipart, { headers: { 'Content-Type': data.type } }).formData();
  const file = form.get('file');
  const buffer = Buffer.from(await file.arrayBuffer());
  const found = buffer.length > 24 && size(buffer);
  if (!found) return [400, { code: 'invalid', message: 'Das ist kein JPEG oder PNG.' }];
  const [width, height, mime] = found;
  const filename = file.name.replace(/(\.\w+)$/, `-${(++count).toString(16).padStart(8, '0')}$1`);
  const warnings = [];
  if (width < 800 && height < 480) warnings.push('small');
  if ([...files.values()].some((f) => f.buffer.equals(buffer))) warnings.push('duplicate');
  files.set(filename, { buffer, type: mime });
  const meta = { filename, original_name: file.name, uploaded_at: new Date().toISOString(), size: buffer.length, width, height, mime_type: mime, has_thumb: true };
  const extra = { rotate: 0, focus: null, fit: 'cover', hidden: false, adjust: null, taken_at: form.get('taken_at') || null, title: '', caption: '' };
  photos.unshift({ ...meta, ...extra });
  albums.find((a) => a.id === form.get('album'))?.photos.push(filename);
  return { filename, meta, extra, warnings };
}
function bulk({ names, action, album }) {
  const ok = []; const failed = [];
  const target = albums.find((a) => a.id === album);
  if (action.endsWith('_album') && !target) return [404, { code: 'not_found', message: 'Dieses Album gibt es nicht mehr.' }];
  for (const name of names) {
    const p = find(name);
    if (!p) { failed.push({ name, message: 'Dieses Foto gibt es nicht mehr.' }); continue; }
    if (action === 'trash') toTrash(name);
    if (action === 'hide' || action === 'show') p.hidden = action === 'hide';
    if (action === 'add_album') target.photos.push(name);
    if (action === 'remove_album') target.photos = target.photos.filter((x) => x !== name);
    ok.push(name);
  }
  return { ok, failed };
}

/** Liefert undefined, wenn die Anfrage nicht zu den Fotos gehört. */
export async function fotos(method, path, query, data, mode, initial) {
  const image = /^\/(?:api\/media\/images\/thumb|image)\/([^/]+)$/.exec(path);
  if (method === 'GET' && image) return files.get(decodeURIComponent(image[1]));
  if (!/^\/api\/(photos|albums|trash|media\/images)(\/|$)/.test(path)) return undefined;
  await seed(initial);
  const [, , what, raw, action] = path.split('/');
  const id = raw && decodeURIComponent(raw);
  if (what === 'photos') {
    if (method === 'GET' && !id) {
      const album = albums.find((a) => a.id === query.get('album'));
      const needle = (query.get('search') || '').toLowerCase();
      const list = mode === 'leer' ? [] : photos.filter((p) => (!album || album.photos.includes(p.filename)) && (query.get('hidden') !== 'true' || p.hidden)
        && [p.filename, p.original_name, p.title || '', p.caption].some((t) => t.toLowerCase().includes(needle)));
      const page = Number(query.get('page') || 1); const limit = Math.min(500, Number(query.get('limit') || 20));
      return { photos: list.slice((page - 1) * limit, page * limit).map(view), total: list.length, page, limit };
    }
    if (method === 'POST' && id === 'bulk') return bulk(data);
    if (method === 'POST' && !id) return upload(data);
    if (method === 'PATCH') {
      const p = find(id);
      if (!p) return missing;
      if (![undefined, 0, 90, 180, 270].includes(data.rotate)) return [400, { code: 'invalid', message: 'Drehen geht nur in Vierteln.' }];
      Object.assign(p, data);
      return view(p);
    }
  }
  if (what === 'albums') {
    const a = albums.find((x) => x.id === id);
    if (method === 'GET') return mode === 'leer' ? [] : albums;
    if (method === 'POST') { const made = { id: `a-${Date.now().toString(16)}`, name: data.name, photos: data.photos || [] }; albums.push(made); return made; }
    if (!a) return [404, { code: 'not_found', message: 'Dieses Album gibt es nicht mehr.' }];
    if (method === 'PATCH') { Object.assign(a, data); return a; }
    if (method === 'DELETE') {
      if (a.id === 'a-urlaub' && query.get('force') !== 'true') return [409, { code: 'in_use', message: 'Dieses Album ist eingeplant: „Fotos und Kalender“.', used_by: [{ type: 'playlist', id: 'p-abend', name: 'Fotos und Kalender' }] }];
      albums = albums.filter((x) => x !== a);
      return { message: 'Album gelöscht, die Fotos bleiben.' };
    }
  }
  if (what === 'trash') {
    if (method === 'GET') return trash.map(({ photo, ...t }) => t);
    if (method === 'DELETE') { trash = []; return { message: 'Der Papierkorb ist leer.' }; }
    if (action === 'restore') {
      const t = trash.find((x) => x.name === id);
      if (!t) return missing;
      trash = trash.filter((x) => x !== t);
      photos.unshift(t.photo);
      for (const a of albums) if (t.albums.includes(a.id)) a.photos.push(t.name);
      return view(t.photo);
    }
  }
  if (what === 'media' && method === 'DELETE') { toTrash(decodeURIComponent(path.split('/')[4])); return { message: 'Image deleted' }; }
  return undefined;
}
