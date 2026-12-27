// Eine offene, ruhende Seite unterwegs: Ist der Rahmen noch da?

/**
 * ask() fragt nur das Portal, nie den Rahmen, und liefert, ob alles in Ordnung ist.
 * Wenn nicht, klärt look() den Grund und zeigt ihn an. Verdeckt ruht alles, beim Zurückkommen gilt die Frist weiter.
 */
export function watchFrame({ ask, look, every = 30000 }) {
  let timer;
  let last = Date.now();
  const plan = (ms) => { clearTimeout(timer); if (!document.hidden) timer = setTimeout(run, ms); };
  async function run() {
    last = Date.now();
    if (!await ask().catch(() => false)) await look().catch(() => {});
    plan(every);
  }
  document.addEventListener('visibilitychange', () => plan(Math.max(0, last + every - Date.now())));
  plan(every);
}
