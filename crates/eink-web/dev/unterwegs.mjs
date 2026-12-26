// Fernzugriff: Antworten mit Gedächtnis wie eink_device::remote::fake.
// GET /dev/geraet?unterwegs=none|off|connected|expired|approval|fremd|ohne|ohne-passwort&fehler=<code>&anbieter=…
const TEXT = {
  no_internet: 'Der Anbieter war nicht erreichbar. Prüfe, ob dein Internet geht, und versuche es noch einmal.',
  bad_key: 'Der Schlüssel stimmt nicht. Erstelle beim Anbieter einen neuen und kopiere ihn vollständig.',
  key_expired: 'Der Schlüssel ist abgelaufen oder schon verbraucht. Erstelle beim Anbieter einen neuen.',
  install_failed: 'Die Installation wurde nicht fertig und ist zurückgenommen. Versuche es noch einmal.',
  space: 'Auf der Speicherkarte ist zu wenig Platz. Lösche Fotos, leere den Papierkorb und versuche es noch einmal.',
};
const empty = { available: true, provider: null, managed: false, state: 'none', step: null, login_url: null, address: null, name: null, expires: null, answered: null, problem: null, password_set: true, here: false };
let state = { ...empty };
let fail = null;
let plan = [];
export const log = [];

const on = (provider) => ({ ...empty, provider, managed: true, state: 'connected', address: provider === 'wireguard' ? '10.8.0.2' : '100.90.1.2',
  name: { netbird: 'kueche.netbird.cloud', tailscale: 'kueche.tail1234.ts.net' }[provider] || null, expires: provider === 'tailscale' ? '2027-06-23T10:00:00Z' : null, answered: provider === 'wireguard' ? true : null });
const off = (provider) => ({ ...empty, provider, managed: true, state: 'off' });

export function set(q) {
  const provider = q.get('anbieter') || 'netbird';
  const what = q.get('unterwegs');
  plan = []; fail = q.get('fehler'); log.length = 0;
  state = { none: { ...empty }, off: off(provider), connected: on(provider), expired: { ...off(provider), state: 'expired' }, approval: { ...off(provider), state: 'approval' },
    fremd: { ...on(provider), managed: false }, ohne: { ...empty, available: false }, 'ohne-passwort': { ...empty, password_set: false } }[what];
}
const steps = (...list) => { let at = Date.now(); plan = list.map(([ms, next]) => { const x = [at, next]; at += ms; return x; }); };
const work = (provider, step) => ({ ...empty, provider, managed: true, state: 'working', step });

export function answer(method, path, data) {
  while (plan.length && plan[0][0] <= Date.now()) state = plan.shift()[1];
  if (path === '/api/remote') return state;
  if (path.startsWith('/api/remote/qr/')) {
    let d = '';
    for (let y = 0; y < 25; y++) for (let x = 0; x < 25; x++) if ((x * 7 + y * 13 + x * y) % 3 === 0) d += `M${x + 4} ${y + 4}h1v1h-1z`;
    return { buffer: Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 33 33"><path fill="#fff" d="M0 0h33v33H0z"/><path d="${d}"/></svg>`), type: 'image/svg+xml' };
  }
  const p = data?.provider || state.provider;
  log.push([path, data]);
  if (path === '/api/remote/connect') {
    const bad = fail && { ...(state.provider || !['no_internet', 'install_failed', 'space'].includes(fail) ? off(p) : empty), problem: { code: fail, message: TEXT[fail] } };
    const login = { ...work(p, 'connecting'), state: 'login', login_url: 'https://login.example.org/a/1234' };
    fail = null;
    steps(...(p === 'wireguard' || state.provider ? [] : [[1500, work(p, 'loading')], [1500, work(p, 'installing')]]),
      ...(bad ? [[0, bad]] : [...(data.key || data.config || state.state === 'off' ? [[1500, work(p, 'connecting')]] : [[6000, login]]), [1500, work(p, 'checking')], [0, on(p)]]));
  } else if (path === '/api/remote/disconnect') steps([1000, work(p, 'disconnecting')], [0, off(p)]);
  else if (path === '/api/remote/remove') steps([1000, work(p, 'removing')], [0, { ...empty }]);
  return [202, { message: 'ok' }];
}
