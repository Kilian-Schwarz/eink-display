// Entwurf: Kopie eines gespeicherten Stands, an der gearbeitet wird.
// Solange ein Entwurf ungespeichert ist, fragt jeder Wechsel (Menü, Zurück, Neuladen) nach.
import { isAborted } from './api.js';
import { key } from './basis.js';
import { randomId } from './dom.js';
import { renewMarks } from './marken.js';
import { t } from './sprache.js';

const open = new Set();
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const copy = (value) => (value === undefined ? undefined : JSON.parse(JSON.stringify(value)));
const plain = (value) => !!value && typeof value === 'object' && !Array.isArray(value);
/** Der Zeitstempel des Rahmens ist keine Eingabe: Er allein zählt nicht als Unterschied. */
const content = (value) => { if (!plain(value)) return value; const { updated_at: _, ...rest } = value; return rest; };
/**
 * Setzt die Änderungen von base nach mine auf den neueren Stand theirs. Wer dasselbe Feld geändert hat, behält mine.
 * clash meldet, wenn beide Seiten dasselbe geändert haben.
 */
export function rebase(base, mine, theirs, clash = () => {}) {
  if (same(mine, base) || same(mine, theirs)) return theirs;
  if (same(theirs, base)) return mine;
  if (![base, mine, theirs].every(plain)) { clash(); return mine; }
  const out = {};
  for (const k of new Set([...Object.keys(theirs), ...Object.keys(mine)])) {
    const value = rebase(base[k], mine[k], theirs[k], clash);
    if (value !== undefined) out[k] = value;
  }
  return out;
}
/** Nach einem Neustart hat der Rahmen neue Marken; die alten im gemerkten Entwurf kennt er nicht mehr. */
const marked = (value, now) => (Array.isArray(value?.elements) && Array.isArray(now?.elements) ? { ...value, elements: renewMarks(value.elements, now.elements, { keep: true }).elements } : value);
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
  let newer = null; // Stand am Rahmen, wenn er dem zurückgeholten Entwurf widerspricht. Verwerfen führt dorthin.
  let thrown = null; // verworfen trotz Widerspruch: Zurückgeholt gilt wieder der alte Ausgangsstand, sonst überschriebe er Neueres ohne Frage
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
      const old = current;
      thrown = newer && { value: old, saved };
      if (newer) saved = newer;
      newer = null;
      current = copy(saved);
      draft.error = null;
      emit();
      events.dispatchEvent(new Event('reset'));
      return old;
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
      if (thrown?.value === old) { newer = saved; saved = thrown.saved; }
      thrown = null;
      current = copy(old);
      emit();
      events.dispatchEvent(new Event('reset'));
    },
    /** true = wirklich gespeichert. false = Fehler, steht in draft.error; die Änderungen bleiben. */
    save() {
      // Wer während des Speicherns weiterschreibt und noch einmal speichert, meint auch das Neue.
      if (running) return running.then((ok) => (ok && draft.dirty ? draft.save() : ok));
      running = (async () => {
        const sent = copy(current);
        draft.error = null;
        emit();
        try {
          const result = await save(sent);
          // Der Rahmen darf Felder ergänzen. Was während des Speicherns getippt wurde, bleibt ungespeichert.
          const next = result && typeof result === 'object' ? copy(result) : sent;
          const untouched = same(current, sent);
          saved = next;
          newer = null;
          current = copy(rebase(sent, current, next));
          draft.savedAt = new Date();
          if (untouched && !same(content(next), content(sent))) events.dispatchEvent(new Event('reset'));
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
    dispose() { open.delete(draft); clearTimeout(timer); remember(); },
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
    if (old) {
      Object.assign(old, { saved: marked(old.saved, saved), current: marked(old.current, saved) });
      // Der Ausgangsstand kann inzwischen neuer sein: anderes Gerät, neues Foto als Vorschlag, oder das Speichern kam doch an.
      let clash = false;
      const merged = rebase(old.saved, old.current, saved, () => { clash = true; });
      if (same(content(old.current), content(saved)) || same(merged, saved)) forget();
      else {
        // Haben beide Seiten dasselbe geändert, gilt es wie auf einer Seite, die offen geblieben ist: Beim Speichern wird gefragt.
        if (clash) { newer = saved; saved = old.saved; }
        current = clash ? old.current : merged;
        draft.restored = true;
      }
    }
  } catch { /* unlesbar */ }
  open.add(draft);
  return draft;
}

/** Ungespeicherte Entwürfe, die ein Wechsel zu dieser Adresse verlieren würde. */
export function unsavedFor(path) {
  return [...open].filter((d) => (d.dirty || d.saving) && !(path !== undefined && d.scope && (path === d.scope || path.startsWith(`${d.scope}/`))));
}

globalThis.addEventListener?.('beforeunload', (event) => {
  for (const d of open) d.flush();
  if (unsavedFor().length) { event.preventDefault(); event.returnValue = ''; }
});
const flushAll = () => { for (const d of open) d.flush(); };
globalThis.addEventListener?.('pagehide', flushAll);
// iOS verwirft verdeckte Seiten ohne pagehide und hält dort auch die 300 ms an.
globalThis.document?.addEventListener?.('visibilitychange', () => { if (document.hidden) flushAll(); });
