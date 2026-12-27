// Vorschau von unterwegs: eine nach der anderen, mit Pause dazwischen. Der Rahmen zeichnet langsam, und die Leitung teilen sich alle.
const PAUSE = 700;
const AGAIN = [2000, 4000, 8000, 15000, 15000]; // nach „zu schnell“ still noch einmal

/** Liefert run(fn, signal). Wer während der Pause verdrängt wird, fragt gar nicht erst; darum hilft dieselbe Pause beim Tippen. */
export function createGate({ pause = PAUSE, again = AGAIN, aborted = () => Object.assign(new Error('Abgebrochen.'), { kind: 'aborted', name: 'AbortError' }) } = {}) {
  let last = -Infinity;
  let busy = Promise.resolve();
  const sleep = (ms, signal) => new Promise((done, fail) => {
    if (signal?.aborted) { fail(aborted()); return; }
    const stop = () => { clearTimeout(timer); fail(aborted()); };
    const timer = setTimeout(() => { signal?.removeEventListener('abort', stop); done(); }, ms);
    signal?.addEventListener('abort', stop, { once: true });
  });
  return async function run(fn, signal) {
    const wait = last + pause - Date.now();
    last = Date.now();
    if (wait > 0) await sleep(pause, signal);
    const before = busy;
    let free;
    busy = new Promise((r) => { free = r; });
    try {
      await before;
      for (let i = 0; ; i++) {
        if (signal?.aborted) throw aborted();
        try { return await fn(); } catch (error) { if (error?.status !== 429 || i >= again.length) throw error; await sleep(again[i], signal); }
      }
    } finally { before.then(free); }
  };
}
