// Verzeichnis der Vorlagen: laden, ordnen, suchen. Eine Vorlage selbst kommt erst, wenn sie gewählt ist.
import { api, url } from '../../core/api.js';

const base = new URL('../../../templates/', import.meta.url).pathname;
/** Reihenfolge der Filter. Schlüssel stehen in `purposes` der Vorlagen. */
export const PURPOSES = { persoenlich: 'Persönlich', paar: 'Zu zweit', fotos: 'Fotos', familie: 'Familie', kueche: 'Küche', anlass: 'Anlässe', wetter: 'Wetter', buero: 'Büro', gaeste: 'Gäste', spruch: 'Sprüche', schlicht: 'Schlicht' };
/** Weitere Suchwörter eines Themas, ohne Umlaute. */
const ALSO = { paar: 'paar paare paerchen partner partnerin liebe verliebt beziehung' };
/** Richtung: genau eine je Vorlage, Schlüssel in `style`. */
export const LOOKS = { handgemacht: 'Handgemacht', verspielt: 'Verspielt', natur: 'Natur', retro: 'Retro', edel: 'Edel', modern: 'Modern', plakat: 'Plakativ', schlicht: 'Zurückhaltend' };
/** Vorlagen mit Feld für eigene Termine. */
const DATES = ['altes-radio', 'familienkalender', 'foto-kalender', 'kuehlschrank', 'tagesticket', 'tagesuebersicht', 'titelseite', 'tournee', 'wal-termine', 'woche'];
let list = null;
export async function catalog(signal) { list ||= await api.get(`${base}index.json`, { signal }); return list; }
const kept = new Map();
export async function template(id, signal) {
  // Eigene Vorlagen ändern sich, darum jedes Mal frisch.
  if (id.startsWith('eigene-')) { try { return { ...await api.get(url`/api/templates/${id}`, { signal }), own: true }; } catch (error) { if (error.status === 404) return null; throw error; } }
  if (kept.has(id)) return kept.get(id);
  const entry = (await catalog(signal)).find((t) => t.id === id);
  if (!entry) return null;
  const file = await api.get(`${base}${entry.dir ? `${entry.dir}/` : ''}${id}.json`, { signal });
  const t = { ...file, ...entry, canvas: file.canvas, elements: file.elements };
  kept.set(id, t);
  return t;
}
export const preload = (id) => { template(id).catch(() => {}); };

const plain = (s) => String(s).toLowerCase().replaceAll('ä', 'ae').replaceAll('ö', 'oe').replaceAll('ü', 'ue').replaceAll('ß', 'ss');
/** filter: { purpose, look, photo: '' | 'mit' | 'ohne', words }. Alle Wörter müssen vorkommen: in Name, Beschreibung, Thema oder Stil. */
export function search(templates, { purpose = '', look = '', photo = '', words = '' } = {}) {
  const need = plain(words).split(/\s+/).filter(Boolean);
  return templates.filter((t) => (!purpose || t.purposes?.includes(purpose)) && (!look || t.style === look) && (!photo || !!t.photo === (photo === 'mit')) && need.every((w) => plain([t.name, t.about, DATES.includes(t.id) ? 'termine kalender' : '', LOOKS[t.style] || '', ...(t.purposes || []).map((p) => `${PURPOSES[p] || p} ${ALSO[p] || ''}`)].join(' ')).includes(w)));
}
/** Auswahl eines Filters mit Anzahl. Es zählt, was mit den übrigen Filtern übrig bleibt. */
export const options = (templates, filter, key, names) => Object.entries(names).map(([id, label]) => ({ id, label, count: search(templates, { ...filter, [key]: id }).length }));
/** Passt nichts, dann je ein Filter weniger: { key, count }, das meiste zuerst. */
export const nearest = (templates, filter) => ['words', 'purpose', 'look', 'photo'].filter((key) => filter[key]).map((key) => ({ key, count: search(templates, { ...filter, [key]: '' }).length })).filter((x) => x.count).sort((x, y) => y.count - x.count);
/** Mischt die Zwecke, damit am Anfang Verschiedenes steht statt zehnmal dasselbe Thema. rank kommt zuerst. */
export function mixed(templates) {
  const first = templates.filter((t) => t.rank); const groups = new Map();
  for (const t of templates) if (!t.rank) { const key = t.purposes?.[0] || ''; groups.set(key, [...(groups.get(key) || []), t]); }
  const order = Object.keys(PURPOSES); const lists = [...groups].sort(([a], [b]) => order.indexOf(a) - order.indexOf(b)).map(([, l]) => [...l]);
  const out = [...first];
  while (lists.some((l) => l.length)) for (const l of lists) if (l.length) out.push(l.shift());
  return out;
}
