// Adressen im Hash: #fotos, #fotos/album/urlaub, #plan?tag=2026-12-24
// Jede Adresse ist verlinkbar, Zurück und Vor funktionieren.

export function parse(hash) {
  const [path, search = ''] = hash.replace(/^#\/?/, '').split('?');
  const segments = path.split('/').filter(Boolean).map((s) => { try { return decodeURIComponent(s); } catch { return s; } });
  return { area: segments[0] || 'start', path: segments.slice(1), query: Object.fromEntries(new URLSearchParams(search)), full: segments.map(encodeURIComponent).join('/') || 'start' };
}

/** link('fotos', 'album', id) -> "#fotos/album/…"; letztes Argument darf ein Objekt mit Suchwerten sein. */
export function link(...parts) {
  const search = typeof parts.at(-1) === 'object' ? parts.pop() : null;
  const text = search ? `?${new URLSearchParams(search)}` : '';
  return `#${parts.map(encodeURIComponent).join('/')}${text}`;
}

/** Wechselt die Adresse. replace ersetzt den Verlaufseintrag (für Filter und Reiter). */
export function navigate(hash, { replace = false } = {}) {
  if (hash === location.hash) return;
  if (replace) {
    history.replaceState(history.state, '', hash);
    dispatchEvent(new HashChangeEvent('hashchange'));
  } else location.hash = hash;
}

/**
 * onRoute(route) zeigt die Ansicht.
 * mayLeave(route) entscheidet vorher: true oder ein Promise darauf. Bei false bleibt die Adresse stehen.
 */
export function startRouter({ onRoute, mayLeave }) {
  let index = history.state?.i ?? 0;
  let current = location.hash;
  let ignore = false;
  let asking = false;
  history.replaceState({ i: index }, '');

  addEventListener('hashchange', async () => {
    if (ignore) { ignore = false; return; }
    const target = location.hash;
    const known = history.state?.i;
    const next = known ?? index + 1;
    if (known === undefined) history.replaceState({ i: next }, '');
    const verdict = asking ? false : mayLeave(parse(target));
    if (verdict === true) { index = next; current = target; onRoute(parse(target)); return; }
    // Erst zurück zur alten Adresse, dann fragen: So stimmt die Adresszeile, solange die Rückfrage offen ist.
    const delta = next - index;
    if (delta !== 0) { ignore = true; history.go(-delta); } else history.replaceState({ i: index }, '', current);
    if (asking) return;
    asking = true;
    const go = await Promise.resolve(verdict).catch(() => false);
    asking = false;
    if (!go) return;
    if (known !== undefined && delta !== 0) history.go(delta);
    else location.hash = target;
  });
  onRoute(parse(location.hash));
}
