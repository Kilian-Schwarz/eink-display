// Verzeichnis der Vorlagen: laden, ordnen, suchen. Eine Vorlage selbst kommt erst, wenn sie gewählt ist.
import { api, url } from '../../core/api.js';
import { t, tDisplay } from '../../core/sprache.js';

const base = new URL('../../../templates/', import.meta.url).pathname;
/** Reihenfolge der Filter. Schlüssel stehen in `purposes` der Vorlagen. */
export const PURPOSES = { persoenlich: t('Personal'), paar: t('For two'), fotos: t('Photos'), familie: t('Family'), kueche: t('Kitchen'), anlass: t('Occasions'), wetter: t('Weather'), buero: t('Office'), gaeste: t('Guests'), spruch: t('Quotes'), schlicht: t('Plain') };
/** Weitere Suchwörter eines Themas, ohne Umlaute. */
const ALSO = { paar: t('couple couples partner love relationship dating') };
/** Richtung: genau eine je Vorlage, Schlüssel in `style`. */
export const LOOKS = { handgemacht: t('Handmade|look'), verspielt: t('Playful'), natur: t('Nature'), retro: 'Retro', edel: t('Elegant'), modern: 'Modern', plakat: t('Poster'), schlicht: t('Understated') };
/** Vorlagen mit Feld für eigene Termine. */
const DATES = ['altes-radio', 'familienkalender', 'foto-kalender', 'kuehlschrank', 'tagesticket', 'tagesuebersicht', 'titelseite', 'tournee', 'wal-termine', 'woche'];
/** Pages are made in the language of the frame, so the gallery shows them in it, whatever the interface speaks. */
const spoken = () => tDisplay('en|language of the frame');
/** A template file in one language. English is the block `en`: by element, whatever differs from German. */
export function written({ en, ...file }, lang) {
  if (lang !== 'en' || !en) return file;
  return { ...file, name: en.name, about: en.about, elements: file.elements.map((el) => (en.elements[el.id] ? { ...el, properties: { ...el.properties, ...en.elements[el.id] } } : el)) };
}
const lists = {};
export async function catalog(signal) { const lang = spoken(); return (lists[lang] ||= await api.get(`${base}${lang === 'en' ? 'index.en.json' : 'index.json'}`, { signal })); }
const kept = new Map();
export async function template(id, signal) {
  // Eigene Vorlagen ändern sich, darum jedes Mal frisch.
  if (id.startsWith('eigene-')) { try { return { ...await api.get(url`/api/templates/${id}`, { signal }), own: true }; } catch (error) { if (error.status === 404) return null; throw error; } }
  const lang = spoken(); const key = `${lang}/${id}`;
  if (kept.has(key)) return kept.get(key);
  const entry = (await catalog(signal)).find((tpl) => tpl.id === id);
  if (!entry) return null;
  const file = written(await api.get(`${base}${entry.dir ? `${entry.dir}/` : ''}${id}.json`, { signal }), lang);
  const tpl = { ...file, ...entry, canvas: file.canvas, elements: file.elements };
  kept.set(key, tpl);
  return tpl;
}
export const preload = (id) => { template(id).catch(() => {}); };

const plain = (s) => String(s).toLowerCase().replaceAll('ä', 'ae').replaceAll('ö', 'oe').replaceAll('ü', 'ue').replaceAll('ß', 'ss');
/** filter: { purpose, look, photo: '' | 'mit' | 'ohne', words }. Alle Wörter müssen vorkommen: in Name, Beschreibung, Thema oder Stil. */
export function search(templates, { purpose = '', look = '', photo = '', words = '' } = {}) {
  const need = plain(words).split(/\s+/).filter(Boolean);
  return templates.filter((tpl) => (!purpose || tpl.purposes?.includes(purpose)) && (!look || tpl.style === look) && (!photo || !!tpl.photo === (photo === 'mit')) && need.every((w) => plain([tpl.name, tpl.about, DATES.includes(tpl.id) ? t('events calendar appointments|search words') : '', LOOKS[tpl.style] || '', ...(tpl.purposes || []).map((p) => `${PURPOSES[p] || p} ${ALSO[p] || ''}`)].join(' ')).includes(w)));
}
/** Auswahl eines Filters mit Anzahl. Es zählt, was mit den übrigen Filtern übrig bleibt. */
export const options = (templates, filter, key, names) => Object.entries(names).map(([id, label]) => ({ id, label, count: search(templates, { ...filter, [key]: id }).length }));
/** Passt nichts, dann je ein Filter weniger: { key, count }, das meiste zuerst. */
export const nearest = (templates, filter) => ['words', 'purpose', 'look', 'photo'].filter((key) => filter[key]).map((key) => ({ key, count: search(templates, { ...filter, [key]: '' }).length })).filter((x) => x.count).sort((x, y) => y.count - x.count);
/** Mischt die Zwecke, damit am Anfang Verschiedenes steht statt zehnmal dasselbe Thema. rank kommt zuerst. */
export function mixed(templates) {
  const first = templates.filter((tpl) => tpl.rank); const groups = new Map();
  for (const tpl of templates) if (!tpl.rank) { const key = tpl.purposes?.[0] || ''; groups.set(key, [...(groups.get(key) || []), tpl]); }
  const order = Object.keys(PURPOSES); const lists = [...groups].sort(([a], [b]) => order.indexOf(a) - order.indexOf(b)).map(([, l]) => [...l]);
  const out = [...first];
  while (lists.some((l) => l.length)) for (const l of lists) if (l.length) out.push(l.shift());
  return out;
}
