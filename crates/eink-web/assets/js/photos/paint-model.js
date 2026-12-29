// Live malen ohne Oberfläche: was gemalt ist und wie es zum Rahmen kommt.
export const WIDTH = 800;
export const HEIGHT = 480;
/** Wie im Rahmen (eink-app/src/malen.rs): Nur so viele Schritte lassen sich zurücknehmen. */
export const UNDO = 50;
/** Lange Striche werden vorher geteilt, sonst täte es der Rahmen und Rückgängig träfe Verschiedenes. */
const LONGEST = { way: 30000, points: 3000 };
/** Je Nachricht; der Rahmen nimmt 64 Schritte, 2000 Zahlen je Stück und 60000 Punkte Weg. */
const PACK = { steps: 48, numbers: 1200, way: 40000 };

const span = (ax, ay, bx, by) => Math.max(Math.abs(ax - bx), Math.abs(ay - by));

/** Was auf dem Blatt ist. bake(op) zeichnet einen Schritt fest ins Grundbild. */
export function sheet({ bake }) {
  const ops = [];
  const add = (op) => {
    ops.push(op);
    if (ops.length > UNDO) bake(ops.shift());
    return op;
  };
  return {
    ops,
    begin: (color, size) => add({ color, size, points: [], way: 0 }),
    clear: () => add({ clear: true }),
    undo: () => ops.pop(),
    forget: () => { ops.length = 0; },
  };
}
export const full = (op) => op.way > LONGEST.way || op.points.length / 2 > LONGEST.points;

/** Hängt einen Punkt an; Zittern unter 2 Punkten zählt nicht. false: nichts Neues. */
export function extend(op, x, y) {
  const p = op.points;
  const [px, py] = [Math.round(Math.min(WIDTH + 40, Math.max(-40, x))), Math.round(Math.min(HEIGHT + 40, Math.max(-40, y)))];
  if (p.length) {
    const far = span(p.at(-2), p.at(-1), px, py);
    if (far < 2) return false;
    op.way += far;
  }
  p.push(px, py);
  return true;
}

/**
 * Bringt Schritte zum Rahmen: immer nur eine Nachricht unterwegs, alles Neue sammelt sich und geht zusammen hinaus.
 * Kommt keine Antwort, geht dieselbe Nachricht mit derselben Nummer noch einmal. Der Rahmen zählt sie nur einmal.
 */
export function line({ send, every = 150, retry = 1000, onState = () => {}, onGap = () => {}, onEnd = () => {}, wait = (ms) => new Promise((r) => { setTimeout(r, ms); }) }) {
  let queue = [];
  let nr = 0;
  let running = null;
  let stopped = false;
  function pack() {
    const out = [];
    let way = 0;
    let numbers = 0;
    while (queue.length && out.length < PACK.steps && way < PACK.way && numbers < PACK.numbers) {
      const step = queue[0];
      if (step.t !== 's') { out.push(queue.shift()); continue; }
      // Von einem langen Stück nur den Anfang; der Rest schließt daran an.
      let n = 0;
      while (n < step.p.length && numbers < PACK.numbers && way < PACK.way) {
        if (n) way += span(step.p[n - 2], step.p[n - 1], step.p[n], step.p[n + 1]);
        n += 2; numbers += 2;
      }
      if (n >= step.p.length) out.push(queue.shift());
      else {
        out.push({ ...step, p: step.p.slice(0, n), e: false });
        queue[0] = { ...step, neu: false, p: step.p.slice(n) };
      }
    }
    return out;
  }
  async function run() {
    while (queue.length && !stopped) {
      const batch = pack();
      nr += 1;
      for (;;) {
        try {
          onState(await send({ nr, schritte: batch }), false);
          break;
        } catch (error) {
          if (stopped) return;
          if (error.code === 'malen_vorbei') { stopped = true; onEnd(); return; }
          if (error.code === 'malen_luecke' || error.status === 400) { queue = []; await onGap(); return; }
          onState(null, true);
          await wait(retry);
          if (stopped) return;
        }
      }
      await wait(every);
    }
  }
  const go = () => { running ??= run().finally(() => { running = null; if (queue.length && !stopped) go(); }); };
  return {
    /** Neue Punkte eines Strichs; hängt an das letzte wartende Stück desselben Strichs an. */
    points(op, points, { first = false, end = false } = {}) {
      const last = queue.at(-1);
      if (!first && last?.op === op.id && !last.e) { last.p.push(...points); last.e = end; } else {
        const step = { t: 's', neu: first, f: op.color, d: op.size, p: [...points], e: end };
        Object.defineProperty(step, 'op', { value: op.id });
        queue.push(step);
      }
      go();
    },
    step(t) { queue.push({ t }); go(); },
    /** Wartet, bis alles angekommen ist. */
    async empty() { while (running && !stopped) await running; },
    restart(from) { queue = []; nr = from; },
    stop() { stopped = true; queue = []; },
    waiting: () => queue.length,
  };
}
