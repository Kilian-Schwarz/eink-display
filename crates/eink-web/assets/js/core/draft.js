// Entwurf: Kopie eines gespeicherten Stands, an der gearbeitet wird.
// Solange ein Entwurf ungespeichert ist, fragt jeder Wechsel (Menü, Zurück, Neuladen) nach.
import { isAborted } from './api.js';
import { key } from './basis.js';
import { randomId } from './dom.js';
import { t } from './sprache.js';

const open = new Set();
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const copy = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(value)));
const storageKey = (name) => key(`entwurf:${name}`);

/**
 * createDraft({
 *   key: 'seite:abc',            // eindeutig; damit überlebt der Entwurf ein Neuladen
 *   label: 'Seite „Küche“',      // steht in der Rückfrage
 *   value,                       // zuletzt gespeicherter Stand (reines JSON)
 *   save: async (value) => api.put(…),   // MUSS bei Misserfolg werfen; darf den neuen Stand zurückgeben
 *   scope: 'seiten/abc',         // optional: Wechsel innerhalb dieser Adresse fragt nicht nach
 * })
 */
export function createDraft({ key = randomId(), label = t('Your changes'), value, save, scope }) {
  const events = new EventTarget();
  let saved = copy(value);
  let current = copy(value);
  let running = null;
  let timer;
  const draft = {
    label, scope, restored: false, savedAt: null, error: null,
    get value() { return current; },
    get saved() { return saved; },
    get dirty() { return !same(saved, current); },
    get saving() { return !!running; },
    /** set({ name: 'x' }) ergänzt Felder, set((alt) => neu) ersetzt den ganzen Stand. */
    set(change) {
      current = copy(typeof change === 'function' ? change(copy(current)) : { ...current, ...change });
      draft.error = null;
      emit();
    },
    /** Verwirft und kehrt zum gespeicherten Stand zurück. Liefert den verworfenen Stand (für Rückgängig). */
    discard() {
      const thrown = current;
      current = copy(saved);
      draft.error = null;
      emit();
      events.dispatchEvent(new Event('reset'));
      return thrown;
    },
    /** Der Rahmen hat inzwischen einen neueren Stand. Nur, solange hier nichts geändert ist; liefert true, wenn übernommen. */
    adopt(next) {
      if (running || !same(saved, current)) return false;
      saved = copy(next);
      current = copy(next);
      emit();
      events.dispatchEvent(new Event('reset'));
      return true;
    },
    /** Holt einen verworfenen Stand zurück und befüllt die Felder neu. */
    restore(old) {
      current = copy(old);
      emit();
      events.dispatchEvent(new Event('reset'));
    },
    /** true = wirklich gespeichert. false = Fehler, steht in draft.error; die Änderungen bleiben. */
    save() {
      running ||= (async () => {
        const sent = copy(current);
        draft.error = null;
        emit();
        try {
          const result = await save(sent);
          // Der Rahmen darf Felder ergänzen. Was während des Speicherns getippt wurde, bleibt ungespeichert.
          const next = result && typeof result === 'object' ? copy(result) : sent;
          const untouched = same(current, sent);
          saved = next;
          if (untouched) current = copy(next);
          draft.savedAt = new Date();
          if (untouched && !same(next, sent)) events.dispatchEvent(new Event('reset'));
          return true;
        } catch (error) {
          if (!isAborted(error)) draft.error = error;
          return false;
        } finally {
          running = null;
          emit();
        }
      })();
      return running;
    },
    /** fn(draft) nach jeder Änderung; liefert die Abmeldefunktion. */
    onChange(fn) { return listen('change', fn); },
    /** fn(draft), wenn Felder neu befüllt werden müssen (Verwerfen, Zurückholen, vom Rahmen ergänzte Werte). */
    onReset(fn) { return listen('reset', fn); },
    /** Für einen Abstecher: Der Entwurf bleibt gemerkt, der nächste Wechsel fragt nicht nach. */
    park() { clearTimeout(timer); remember(); open.delete(draft); },
    /** Beim Verlassen der Ansicht aufrufen (ctx.draft() macht das selbst). */
    dispose() { open.delete(draft); clearTimeout(timer); if (!draft.dirty) forget(); },
  };
  function listen(name, fn) {
    const run = () => fn(draft);
    events.addEventListener(name, run);
    return () => events.removeEventListener(name, run);
  }
  function emit() {
    clearTimeout(timer);
    timer = setTimeout(remember, 300);
    events.dispatchEvent(new Event('change'));
  }
  // Handys werfen Seiten im Hintergrund ohne Rückfrage weg. Darum liegt der Entwurf im Tab-Speicher.
  function remember() {
    try {
      if (draft.dirty) sessionStorage.setItem(storageKey(key), JSON.stringify({ saved, current }));
      else forget();
    } catch { /* Speicher voll oder gesperrt: dann schützt nur die Rückfrage */ }
  }
  function forget() { try { sessionStorage.removeItem(storageKey(key)); } catch { /* gesperrt */ } }
  draft.flush = remember;
  draft.forget = forget;
  try {
    const old = JSON.parse(sessionStorage.getItem(storageKey(key)) || 'null');
    // Nur zurückholen, wenn der gespeicherte Stand noch derselbe ist, sonst würde Neueres überschrieben.
    if (old && same(old.saved, saved) && !same(old.current, saved)) { current = old.current; draft.restored = true; } else if (old) forget();
  } catch { /* unlesbar */ }
  open.add(draft);
  return draft;
}

/** Ungespeicherte Entwürfe, die ein Wechsel zu dieser Adresse verlieren würde. */
export function unsavedFor(path) {
  return [...open].filter((d) => (d.dirty || d.saving) && !(path !== undefined && d.scope && (path === d.scope || path.startsWith(`${d.scope}/`))));
}

addEventListener('beforeunload', (event) => {
  for (const d of open) d.flush();
  if (unsavedFor().length) { event.preventDefault(); event.returnValue = ''; }
});
addEventListener('pagehide', () => { for (const d of open) d.flush(); });
