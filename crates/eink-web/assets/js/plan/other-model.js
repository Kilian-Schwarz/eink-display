// Einträge aus dem Plan eines anderen Rahmens, ohne Dokument und Netz. Test: dev/shelf.test.mjs
import { t, tn } from '../core/sprache.js';
import { conflicts, insertEntry } from './model.js';

/** Ein Teil in Klartext. Ohne Titel nur die Art. */
export function partText(p) {
  if (p.lacks) return p.lacks === 'hidden' ? t('Hidden there') : t('Deleted there');
  if (p.memory !== undefined && p.memory !== null) return t('Memories');
  const name = { name: p.title };
  switch (p.kind) {
    case 'page': return p.title ? t('Page “{name}”', name) : t('A page');
    case 'album': return p.title ? t('Album “{name}”', name) : t('An album');
    case 'photo': return p.title ? t('Photo “{p}”', { p: p.title }) : t('A photo');
    default: return t('All photos in turn');
  }
}
export const showsText = (e) => (e.parts.length === 1 ? partText(e.parts[0]) : tn(e.parts.length, '{n} part', '{n} parts'));

/** Was beim Übernehmen mitkommt und was nicht. */
export function needs(e) {
  const there = e.parts.filter((p) => !p.lacks);
  return { size: there.reduce((n, p) => n + p.size, 0), lacks: e.parts.length - there.length, none: !there.length, all: there.some((p) => p.kind === 'all'), gaps: [...new Set(there.flatMap((p) => p.gaps || []))] };
}

/** Überschneidungen mit eigenen Einträgen, so als stünde der neue schon im Plan. */
export function clashes(entries, e, today) {
  const fresh = { ...e, id: '\u0000neu', enabled: true, name: e.name || showsText(e) };
  return conflicts(insertEntry(entries, fresh, today), today).filter((c) => c.winner === fresh || c.loser === fresh);
}
