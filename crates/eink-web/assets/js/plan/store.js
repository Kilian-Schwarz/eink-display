// Plan und alles, was er benennt, laden und speichern.
import { api, ApiError, url } from '../core/api.js';
import { frame, refreshStatus } from '../core/status.js';
import { loadPeople, peopleHere } from '../core/people.js';
import { randomId } from '../core/dom.js';
import { allPhotos } from '../photos/common.js';
import { t } from '../core/sprache.js';

export const newId = (prefix) => `${prefix}-${randomId().slice(0, 8)}`;
/** Ansichten hören darauf und laden neu, auch wenn "Rückgängig" von einer anderen Seite kommt. */
export const planChanged = new EventTarget();

export async function loadData(signal) {
  const [plan, designs, albums, photos, folders, people] = await Promise.all([
    api.get('/api/plan', { signal }), api.get('/api/designs', { signal }), api.get('/api/albums', { signal }), allPhotos(signal), api.get('/api/page-folders', { signal }),
    // Nur zu Hause; ohne die Liste fehlen Vorschläge, sonst nichts.
    peopleHere() ? loadPeople(signal).catch((error) => { if (signal?.aborted) throw error; return []; }) : [],
  ]);
  // Ohne Zustand fehlt nur die Zeile "Gerade"; der Plan lässt sich trotzdem bearbeiten.
  if (!frame.status) await refreshStatus({ signal }).catch((error) => { if (signal?.aborted) throw error; });
  const data = {
    plan: plan.plan, rev: plan.rev,
    catalog: { designs: designs.designs, folders, albums, photos },
    people,
    zone: frame.status?.clock?.timezone || 'Europe/Berlin',
    // Nacheinander: Wer schnell zweimal tippt, überholt sich sonst selbst.
    save: (mutate) => {
      const done = queue.then(() => save(data, mutate));
      queue = done.catch(() => {});
      return done;
    },
  };
  let queue = Promise.resolve();
  return data;
}

async function put(data, mutate) {
  const next = mutate(data.plan);
  try {
    const answer = await api.put('/api/plan', { plan: next, rev: data.rev });
    data.plan = answer.plan;
    data.rev = answer.rev;
  } catch (error) {
    const problems = error.data?.problems?.map((p) => p.message);
    if (problems?.length) throw new ApiError('rejected', problems.join(' '), error);
    throw error;
  }
}
/** mutate(plan) liefert den neuen Plan. War jemand schneller, wird die Änderung auf dessen Stand angewandt. */
async function save(data, mutate) {
  try {
    await put(data, mutate);
  } catch (error) {
    if (error.status !== 409) throw error;
    const fresh = await api.get('/api/plan');
    data.plan = fresh.plan;
    data.rev = fresh.rev;
    await put(data, mutate);
  }
  planChanged.dispatchEvent(new CustomEvent('change', { detail: data }));
  return data.plan;
}

const gone = () => new ApiError('conflict', t('This was changed on another device in the meantime. Reload the page and check what’s there now.'));
/** Ersetzt einen Eintrag (oder eine Abfolge), aber nur, wenn er noch so ist wie beim Öffnen. */
export function replaceIn(list, before, after) {
  const at = list.findIndex((x) => x.id === before.id);
  if (at < 0 || JSON.stringify(list[at]) !== JSON.stringify(before)) throw gone();
  return list.with(at, after);
}
export const withPlaylist = (plan, playlist) => (playlist && !plan.playlists.some((p) => p.id === playlist.id) ? [...plan.playlists, playlist] : plan.playlists);

/** Album mit Wechsel und Reihenfolge als Ziel für den Plan; eine passende Abfolge wird wiederverwendet. */
export function albumShow(data, { album, every, order, name }) {
  const kind = order === 'name' ? 'listed' : order;
  if (every === 180 && kind === 'listed') return { show: { type: 'album', id: album } };
  const old = data.plan.playlists.find((p) => p.items.length === 1 && p.items[0].type === 'album' && p.items[0].id === album && p.every_minutes === every && p.order === kind);
  if (old) return { show: { type: 'playlist', id: old.id } };
  const playlist = { id: newId('p'), name, every_minutes: every, order: kind, items: [{ type: 'album', id: album }] };
  return { show: { type: 'playlist', id: playlist.id }, playlist };
}

/** Standard ändern. Seiten werden zusätzlich "aktiv", damit die frühere Programmversion dasselbe zeigt (Vertrag 4.1). */
export async function setDefault(data, show, playlist) {
  if (show.type === 'design') await api.post(url`/api/designs/${show.id}/activate`);
  await data.save((plan) => ({ ...plan, playlists: withPlaylist(plan, playlist), default: show.type === 'design' ? null : show }));
  if (show.type === 'design') data.catalog.designs = data.catalog.designs.map((d) => ({ ...d, active: d.id === show.id }));
}
export const defaultShow = (data) => {
  if (data.plan.default) return data.plan.default;
  const active = data.catalog.designs.find((d) => d.active);
  return active ? { type: 'design', id: active.id } : null;
};
