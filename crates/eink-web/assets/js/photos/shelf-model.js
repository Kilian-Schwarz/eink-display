// Auswahl und Auftrag beim Übernehmen vom anderen Rahmen, ohne Oberfläche und ohne Netz.

export const MOST = 200; // so viele Fotos nimmt ein Auftrag
export const PACK = 12; // so viele Vorschaubilder gibt es je Anfrage

/** Kommt drüben beim Blättern ein Foto dazu, rutscht eines auf die nächste Seite: doppelte weg, Neues ersetzt Altes. */
export function merge(list, more) {
  const all = new Map(list.map((p) => [p.id, p]));
  for (const p of more) all.set(p.id, p);
  return [...all.values()];
}

/** Wie viele dieser Fotos passen der Reihe nach in den freien Platz? */
export function fitting(photos, room) {
  let left = room;
  let n = 0;
  for (const p of photos) { left -= p.size; if (left < 0) break; n++; }
  return n;
}

/** „Alle auswählen“: ohne Vorhandenes, höchstens ein Auftrag, höchstens der freie Platz. why: warum es nicht alle sind. */
export function pickAll(list, room, complete = true) {
  const free = list.filter((p) => !p.here);
  const some = free.slice(0, MOST);
  const n = fitting(some, room);
  return { ids: some.slice(0, n).map((p) => p.id), why: n < some.length ? 'room' : free.length > MOST || (!complete && free.length === MOST) ? 'most' : null };
}

/** Was gegen die Auswahl spricht: { why: 'most' | 'room', fits } oder null. */
export function trouble(list, chosen, room) {
  if (chosen.size > MOST) return { why: 'most', fits: MOST };
  const photos = list.filter((p) => chosen.has(p.id));
  const fits = fitting(photos, room);
  return fits < photos.length ? { why: 'room', fits } : null;
}

/** Nach dem Neuladen bleibt nur ausgewählt, was es noch gibt und was hier noch fehlt. */
export const keepChosen = (list, chosen) => new Set(list.filter((p) => chosen.has(p.id) && !p.here).map((p) => p.id));

/** Namen für das nächste Paket Vorschaubilder: zuletzt Sichtbares zuerst, jedes höchstens zweimal. */
export const nextPack = (visible, tries) => [...visible].reverse().filter((id) => (tries.get(id) || 0) < 2).slice(0, PACK);

/** Zu Hause legt der Rahmen den Code offen hin, über das Internet steht er neben „rahmen“. */
export const codeOf = (error) => (error?.code === 'rahmen' ? error.data?.rahmen : error?.code) || '';

/** Ein Auftrag, unabhängig von seinem Fortschritt. Nach einem Neustart zählt der Rahmen wieder ab 1, darum mehr als die Nummer. */
export const jobKey = (job) => [job.nr, job.id, job.total, job.state, job.added[0] || ''].join('/');

/** Was die Anzeige zu einem Auftrag sagt und anbietet. seen: schon gesehene Aufträge werden nicht noch einmal gemeldet. */
export function tell(job, seen = '') {
  if (!job || job.state === 'none' || (job.state !== 'running' && jobKey(job) === seen)) return null;
  const added = job.added.length;
  const undo = (added > 0 || job.fresh > 0) && ['done', 'stopped', 'broken'].includes(job.state);
  if (job.state === 'running') return { say: 'running', cancel: true };
  if (job.state === 'undone') return { say: 'undone', kind: 'info' };
  if (job.state !== 'done') return { say: 'part', kind: job.state === 'broken' ? 'warning' : 'info', resume: true, undo, why: job.state === 'broken' ? job.error?.code || 'unknown' : null };
  if (job.failed > 0) return { say: added ? 'some' : 'nothing', kind: 'warning', undo };
  if (!added) return { say: 'here', kind: 'info', ...(undo && { undo }) };
  return { say: 'done', kind: 'success', undo, show: added === 1 ? job.added[0] : null };
}
