// Zustand des Rahmens und "Jetzt anzeigen" mit ehrlicher Rückmeldung.
import { api, ApiError, errorText, isAborted } from './api.js';
import { setDisplay, t, tn } from './sprache.js';

const events = new EventTarget();
/** Letzter bekannter Zustand aus /api/status, null vor dem ersten Laden. */
export const frame = { status: null };

let asked = 0;
let shownNr = 0;
export async function refreshStatus(options) {
  const nr = ++asked;
  const status = await api.get('/api/status', options);
  if (nr < shownNr) return status; // Eine später gestellte Frage ist schon beantwortet: Älteres überschreibt sie nicht.
  shownNr = nr;
  return setStatus(status);
}
/** Übernimmt einen schon geladenen Zustand und benachrichtigt alle. */
export function setStatus(status) {
  setDisplay(status.language); // missing on older frames, then it stays German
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
  const stop = () => { clearTimeout(timer); reject(new ApiError('aborted', t('Canceled.'))); };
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
    say('sending', t('Sending to the frame'));
    const first = await refreshStatus({ signal });
    const before = first.shown;
    // Mit Sekunden ist das Bild ohnehin jedes Mal ein anderes.
    const moving = !!first.clock?.seconds;
    const ack = override ? await api.post('/api/show_now', override, { signal }) : await api.delete('/api/show_now', { signal });
    if (ack.accepted === false) throw new ApiError('rejected', t('The frame cannot show this right now. Try again in a minute.'));
    const holding = !!override?.show?.hold;
    const started = Date.now();
    const due = started + (ack.starts_in_s || 0) * 1000;
    const settle = due + ((ack.takes_s || 5) + 4) * 1000;
    const limit = due + ((ack.takes_s || 5) + 90) * 1000;
    let refreshing = false;
    for (;;) {
      const left = Math.ceil((due - Date.now()) / 1000);
      if (holding) { await refreshStatus({ signal }); say('done', t('On hold. This picture stays.')); return true; }
      if (refreshing) say('refreshing', t('The picture is changing. The frame flickers briefly.'));
      else if (left > 1) say('waiting', tn(left, 'The display still needs a break. It starts in {n} second.', 'The display still needs a break. It starts in {n} seconds.'));
      else say('waiting', t('The frame is preparing the picture'));
      await wait(2000, signal);
      await visible();
      const now = await refreshStatus({ signal });
      if (now.panel.state === 'error') throw new ApiError('server', t('The display reports an error. The frame tries again by itself.'));
      if (now.panel.state === 'refreshing') {
        refreshing = true;
        if (Date.now() > limit) throw new ApiError('timeout', t('The frame has not confirmed the change. Check whether the new picture is showing.'));
        continue;
      }
      // Nur melden, was das Display bestätigt: Dazwischen kann auch bloß die Uhr weitergesprungen sein.
      const there = isShowing(now, override);
      if (there && (refreshing || (!moving && now.shown?.hash !== before?.hash) || now.shown?.since !== before?.since)) { say('done', t('Now showing on the frame.')); return true; }
      if (there && Date.now() > settle) { say('done', t('The frame already shows this picture.')); return true; }
      refreshing = false;
      if (Date.now() > limit) throw new ApiError('timeout', t('The frame has not changed the picture. Tap “Show now” again. If that does not help, unplug it briefly and wait two minutes.'));
    }
  } catch (error) {
    if (isAborted(error)) return false;
    say('error', errorText(error), { error });
    return false;
  }
}
