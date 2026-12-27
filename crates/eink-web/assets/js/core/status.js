// Zustand des Rahmens und "Jetzt anzeigen" mit ehrlicher Rückmeldung.
import { api, ApiError, errorText, isAborted } from './api.js';

const events = new EventTarget();
/** Letzter bekannter Zustand aus /api/status, null vor dem ersten Laden. */
export const frame = { status: null };

export async function refreshStatus(options) {
  return setStatus(await api.get('/api/status', options));
}
/** Übernimmt einen schon geladenen Zustand und benachrichtigt alle. */
export function setStatus(status) {
  frame.status = status;
  events.dispatchEvent(new Event('change'));
  return frame.status;
}
/** fn(status) bei jeder Aktualisierung; liefert die Abmeldefunktion. */
export function onStatus(fn) {
  const run = () => fn(frame.status);
  events.addEventListener('change', run);
  return () => events.removeEventListener('change', run);
}

const visible = () => new Promise((resolve) => {
  if (!document.hidden) return resolve();
  const check = () => { if (!document.hidden) { document.removeEventListener('visibilitychange', check); resolve(); } };
  document.addEventListener('visibilitychange', check);
});
const wait = (ms, signal) => new Promise((resolve, reject) => {
  const stop = () => { clearTimeout(timer); reject(new ApiError('aborted', 'Abgebrochen.')); };
  const timer = setTimeout(() => { signal?.removeEventListener('abort', stop); resolve(); }, ms);
  if (signal?.aborted) stop(); else signal?.addEventListener('abort', stop, { once: true });
});

/** Steht das Gewünschte wirklich am Display? Bei Alben sucht der Rahmen das Foto aus, dort zählt nur, dass die Auswahl gilt. */
export function isShowing(status, override) {
  const { page, reason } = status.shown || {};
  if (!page) return false;
  const show = override?.show;
  if (!show || show.hold) return true;
  if (reason?.kind !== 'override') return false;
  if (show.type === 'photo') return page.photo === show.name;
  if (show.type === 'design') return page.design === show.id;
  return true;
}

/**
 * Zeigt etwas auf dem Rahmen und begleitet den Wechsel bis zur Bestätigung vom Display.
 *   override: { show: { type: 'photo', name } | { type: 'design', id } | { type: 'album', id } | { hold: true }, until? }
 *             null hebt die Auswahl auf, der Plan läuft weiter.
 *   onState({ phase: 'sending' | 'waiting' | 'refreshing' | 'done' | 'error', text, error? })
 * Liefert true erst, wenn das Display fertig ist. Fragt nur ab, solange der Wechsel läuft und der Tab sichtbar ist.
 */
export async function showNow(override, onState = () => {}, { signal } = {}) {
  const say = (phase, text, more) => onState({ phase, text, ...more });
  try {
    say('sending', 'Wird an den Rahmen geschickt');
    const first = await refreshStatus({ signal });
    const before = first.shown;
    // Mit Sekunden ist das Bild ohnehin jedes Mal ein anderes.
    const moving = !!first.clock?.seconds;
    const ack = override ? await api.post('/api/show_now', override, { signal }) : await api.delete('/api/show_now', { signal });
    if (ack.accepted === false) throw new ApiError('rejected', 'Der Rahmen kann das gerade nicht anzeigen. Versuche es in einer Minute noch einmal.');
    const holding = !!override?.show?.hold;
    const started = Date.now();
    const due = started + (ack.starts_in_s || 0) * 1000;
    const settle = due + ((ack.takes_s || 5) + 4) * 1000;
    const limit = due + ((ack.takes_s || 5) + 90) * 1000;
    let refreshing = false;
    for (;;) {
      const left = Math.ceil((due - Date.now()) / 1000);
      if (holding) { await refreshStatus({ signal }); say('done', 'Angehalten. Dieses Bild bleibt stehen.'); return true; }
      if (refreshing) say('refreshing', 'Das Bild wird gerade gewechselt. Der Rahmen flackert dabei kurz.');
      else if (left > 1) say('waiting', `Das Display braucht noch eine Pause. Es geht in ${left} Sekunden los.`);
      else say('waiting', 'Der Rahmen bereitet das Bild vor');
      await wait(2000, signal);
      await visible();
      const now = await refreshStatus({ signal });
      if (now.panel.state === 'error') throw new ApiError('server', 'Das Display meldet einen Fehler. Der Rahmen versucht es von selbst noch einmal.');
      if (now.panel.state === 'refreshing') {
        refreshing = true;
        if (Date.now() > limit) throw new ApiError('timeout', 'Der Rahmen hat den Wechsel nicht bestätigt. Sieh nach, ob das neue Bild zu sehen ist.');
        continue;
      }
      // Nur melden, was das Display bestätigt: Dazwischen kann auch bloß die Uhr weitergesprungen sein.
      const there = isShowing(now, override);
      if (there && (refreshing || (!moving && now.shown?.hash !== before?.hash) || now.shown?.since !== before?.since)) { say('done', 'Ist jetzt auf dem Rahmen zu sehen.'); return true; }
      if (there && Date.now() > settle) { say('done', 'Der Rahmen zeigt dieses Bild schon.'); return true; }
      refreshing = false;
      if (Date.now() > limit) throw new ApiError('timeout', 'Der Rahmen hat das Bild nicht gewechselt. Tippe noch einmal auf „Jetzt anzeigen“. Hilft das nicht, zieh kurz den Stecker und warte zwei Minuten.');
    }
  } catch (error) {
    if (isAborted(error)) return false;
    say('error', errorText(error), { error });
    return false;
  }
}
