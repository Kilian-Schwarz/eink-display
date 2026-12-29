// "Über ein VPN verbinden": VPN einrichten, Adresse zeigen, trennen, entfernen.
// Fragt den Rahmen erst, wenn der Abschnitt offen ist.
import { h, fill } from '../core/dom.js';
import { api, isAborted } from '../core/api.js';
import { t, tx } from '../core/sprache.js';
import { choiceField, filePicker, form, passwordField, switchField, textField } from '../core/fields.js';
import { button, buttonRow, confirmDialog, copyRow, disclosure, notice, problem, spinner } from '../core/ui.js';
import { date } from '../core/format.js';

const PROVIDERS = {
  netbird: {
    name: 'NetBird', text: t('For most people. Free for up to 5 people.'),
    site: 'https://app.netbird.io', free: 200,
    keyHint: t('Create it in NetBird under “Setup Keys”.'),
    keyText: t('Stays connected for good.'),
    linkText: t('Faster, but signed out after 24 hours.'),
  },
  tailscale: {
    name: 'Tailscale', text: t('Free for up to 6 people.'),
    site: 'https://login.tailscale.com', free: 300,
    keyHint: t('Create an “Auth key” in Tailscale under “Settings”, “Keys”.'),
    keyText: t('Handy for several frames.'),
    linkText: t('The easiest way.'),
  },
  wireguard: { name: 'WireGuard', text: t('For FRITZ!Box or your own server.') },
};
const STEPS = {
  loading: t('Loading the program.'), installing: t('Installing the program.'), connecting: t('The frame is connecting.'),
  checking: t('Checking that everything still works at home.'), disconnecting: t('Disconnecting remote access.'), removing: t('Removing remote access.'),
};
const EVERY = 10000;
const BUSY = ['working', 'login', 'connecting'];
const port = () => (location.port && location.port !== '80' ? `:${location.port}` : '');
const link = (href, text) => h('a', { href, target: '_blank', rel: 'noopener noreferrer' }, text);

const qr = (what, alt) => h('img', { class: 'device-qr', src: `/api/remote/qr/${what}?${Date.now()}`, alt, width: '176', height: '176' });

const about = () => h('p', null, t('Access through your own VPN, only for devices you add yourself.'));

/** kept: zuletzt Abgeschicktes. Schlägt das Einrichten fehl, steht es wieder im Formular (nur im Speicher dieser Seite). */
function setupForm(state, run, kept) {
  let config = kept.config || '';
  const box = h('div', { class: 'stapel' });
  const draw = (id) => {
    const p = PROVIDERS[id];
    if (id === 'wireguard') {
      const chosen = h('p', { class: 'feld__hinweis', role: 'status' }, config ? t('File selected.') : t('No file selected yet.'));
      const error = h('p', { class: 'feld__fehler', role: 'alert', hidden: true });
      const file = filePicker({
        label: t('Choose WireGuard file'), accept: '.conf,text/plain', kind: 'plain', icon: 'upload',
        onFiles: async ([f]) => {
          config = f.size > 8192 ? '' : await f.text();
          error.hidden = !!config;
          error.textContent = config ? '' : t('This isn’t a WireGuard file. It ends in .conf and is very small.');
          chosen.textContent = config ? t('Selected: {name}', { name: f.name }) : t('No file selected yet.');
        },
      });
      fill(box,
        file, chosen, error,
        buttonRow(button({ label: t('Set up WireGuard'), kind: 'main', busy: t('One moment'), onClick: async () => {
          if (!config) { error.hidden = false; error.textContent = t('Please choose the file first.'); return; }
          Object.assign(kept, { provider: id, config });
          await run({ provider: id, config });
        } })),
        disclosure({ title: t('Where to find the file on a FRITZ!Box'), children: h('p', null, t('“Internet”, “Permit Access”, “VPN (WireGuard)”, “Connect a single device”, “Download Settings”. Use a separate file for each frame.')) }));
      return;
    }
    const key = passwordField({ label: t('Key'), autocomplete: 'off', hint: p.keyHint });
    const server = textField({ label: t('Server address'), type: 'url', inputmode: 'url', hint: t('Starts with https://.') });
    const how = choiceField({
      label: t('How do you want to sign the frame in?'), layout: 'liste', value: id === 'netbird' ? 'key' : 'link',
      options: (id === 'netbird' ? ['key', 'link'] : ['link', 'key']).map((v) => ({ value: v, label: v === 'key' ? t('With a key') : t('With a link'), text: v === 'key' ? p.keyText : p.linkText })),
      onChange: () => sync(),
    });
    const own = switchField({ label: t('Use your own server'), hint: id === 'tailscale' ? 'Headscale' : undefined, value: false, onChange: () => sync() });
    const sync = () => {
      // Headscale kennt keine Anmeldeseite für Laien, dort geht nur der Schlüssel.
      const only = own.value && id === 'tailscale';
      if (only) how.value = 'key';
      how.hidden = only;
      key.hidden = how.value !== 'key';
      server.hidden = !own.value;
    };
    if (kept.provider === id && kept.how) {
      how.value = kept.how; key.value = kept.key || ''; server.value = kept.server || ''; own.value = !!kept.server;
    }
    sync();
    fill(box,
      h('p', null, tx('You need an account and the app on your phone: {link}', { link: link(p.site, t('Open {name}', { name: p.name })) })),
      form({
        fields: [how, key, disclosure({ children: h('div', { class: 'felder' }, own, server) })], submit: t('Set up {name}', { name: p.name }), busy: t('One moment'),
        check: () => [
          own.value && !/^https:\/\/[^\s/]+/.test(server.value.trim()) && [server, t('The address starts with https://.')],
          how.value === 'key' && !key.value.trim() && [key, t('Please paste the key.')],
        ],
        onSubmit: () => {
          const request = { provider: id, server: own.value ? server.value.trim() : '', key: how.value === 'key' ? key.value.trim() : '' };
          Object.assign(kept, request, { how: how.value });
          return run(request);
        },
      }),
      state.provider !== id && h('p', { class: 'feld__hinweis' }, t('Needs {free} MB of free space and takes a few minutes.', { free: p.free })));
  };
  if (state.provider) {
    draw(state.provider);
    return box;
  }
  const choice = choiceField({ label: t('Provider'), layout: 'liste', value: kept.provider || 'netbird', options: Object.entries(PROVIDERS).map(([value, p]) => ({ value, label: p.name, text: p.text })), onChange: draw });
  draw(kept.provider || 'netbird');
  return h('div', { class: 'stapel' }, choice, box);
}

/** Der ganze Abschnitt. summary(text) ändert die Zeile unter der Überschrift. */
export function remoteBody({ signal, summary }) {
  const root = h('div', { class: 'stapel' });
  let timer;
  let shown = '';
  let asked = 0;
  let wait = 0;
  let kept = {};
  signal.addEventListener('abort', () => clearTimeout(timer));

  const act = (path, body) => async () => { await api.post(path, body); shown = ''; await refresh(); };
  const stop = (label, kind) => button({ label, kind, busy: t('One moment'), onClick: act('/api/remote/disconnect') });
  const ask = (s, remove) => {
    const here = s.here ? t(' You are using this connection right now: afterwards you can only reach the frame on its Wi-Fi.') : '';
    confirmDialog({
      title: remove ? t('Remove remote access?') : t('Disconnect remote access?'), danger: remove,
      text: (remove ? t('To use it again, you have to set it up from scratch.') : t('You can switch it on again at any time.')) + here,
      confirm: remove ? t('Remove remote access') : t('Disconnect remote access'), busy: t('One moment'),
      onConfirm: act(remove ? '/api/remote/remove' : '/api/remote/disconnect'),
    });
  };
  const off = (s) => button({ label: t('Disconnect'), icon: 'pause', onClick: () => ask(s, false) });
  const gone = (s) => button({ label: t('Remove'), icon: 'trash-2', onClick: () => ask(s, true) });
  const run = async (request) => { await api.post('/api/remote/connect', request); shown = ''; await refresh(); root.scrollIntoView({ block: 'nearest' }); };

  const connected = (s) => {
    const name = PROVIDERS[s.provider].name;
    const address = s.address && `http://${s.address}${port()}`;
    return [
      s.answered === false
        ? notice({ kind: 'warning', title: t('The other side isn’t answering yet'), text: t('If it stays like this for a few minutes, check the file and the other router.') })
        : notice({ kind: 'success', title: t('Reachable away from home'), text: t('The frame is connected via {name}.', { name }) }),
      address && h('div', { class: 'device-fern' },
        h('div', { class: 'stapel' }, copyRow(t('Address for away from home'), address), s.name && copyRow(t('Or by name'), `http://${s.name}${port()}`)),
        qr('address', t('QR code with the address for away from home'))),
      h('p', null, s.provider === 'wireguard'
        ? t('Turn on the VPN on your phone first, then open this address.')
        : t('Sign in to {name} on your phone with the same account, then open this address.', { name })),
      s.expires && s.managed && notice({ kind: 'info', title: t('The sign-in is valid until {expires}', { expires: date(s.expires) }), text: s.provider === 'tailscale'
        ? t('To keep it from expiring, choose “Disable key expiry” for the frame in Tailscale under “Machines”.')
        : t('To keep it from expiring, turn off session expiry for the frame in NetBird.') }),
      s.managed ? buttonRow(off(s), gone(s)) : h('p', { class: 'feld__hinweis' }, t('Set up by hand. The frame only shows this access.')),
    ];
  };

  const view = (s) => {
    const p = PROVIDERS[s.provider];
    const failed = s.problem && notice({ kind: 'error', title: t('That didn’t work'), text: s.problem.message });
    if (s.state === 'login') return [
      h('p', null, t('Now sign the frame in at {name}. The link is valid for 10 minutes.', { name: p.name })),
      buttonRow(button({ label: t('Open sign-in page'), kind: 'main', onClick: () => { window.open(s.login_url, '_blank', 'noopener,noreferrer'); } }), stop(t('Cancel'))),
      h('p', { class: 'feld__hinweis' }, t('Or scan with another phone:')), qr('login', t('QR code for the sign-in page')),
      spinner(t('Waiting for you to sign in.'))];
    if (s.state === 'working' || s.state === 'connecting') return [
      spinner(STEPS[s.step] || t('One moment.')),
      h('p', { class: 'feld__hinweis' }, t('Keep the plug in. You can leave this page.')),
      s.step === 'connecting' && buttonRow(stop(t('Cancel')))];
    if (s.state === 'connected') return connected(s);
    if (s.state === 'approval') return [
      notice({ kind: 'warning', title: t('One more approval needed'), text: t('Approve the frame in your {name} account. It then continues here on its own.', { name: p.name }) }), buttonRow(off(s), gone(s))];
    if (s.provider && !s.managed) return [notice({ kind: 'info', title: t('{name} is there, but not connected', { name: p.name }), text: t('Set up by hand. The frame only shows this access.') })];
    if (!s.available) return [notice({ kind: 'info', text: t('This only works with the ready-made memory card image.') })];
    if (!s.password_set) return [notice({ kind: 'warning', title: t('Set a password first'), text: t('Without a password there is no access away from home.'), actions: button({ label: t('Go to password'), small: true, href: '#geraet/passwort' }) })];
    if (s.state === 'off') {
      // Mit falschem Schlüssel hilft kein Wiederverbinden, nur eine neue Anmeldung.
      const again = s.problem && ['bad_key', 'key_expired', 'login_timeout', 'bad_config'].includes(s.problem.code);
      return [
        failed || notice({ kind: 'info', title: t('Switched off'), text: t('{name} is set up, but not connected right now.', { name: p.name }) }),
        again ? [setupForm(s, run, kept), buttonRow(gone(s))] : buttonRow(button({ label: t('Reconnect'), kind: 'main', busy: t('One moment'), onClick: () => run({ provider: s.provider }) }), gone(s))];
    }
    if (s.state === 'expired') return [
      failed || notice({ kind: 'warning', title: t('The sign-in has expired'), text: t('Sign the frame in again at {name}.', { name: p.name }) }), setupForm(s, run, kept), buttonRow(gone(s))];
    return [failed, about(), setupForm(s, run, kept)];
  };

  const brief = (s) => {
    if (s.state === 'connected') return t('Connected via {name}', { name: PROVIDERS[s.provider].name });
    if (BUSY.includes(s.state)) return t('Being set up');
    return s.provider ? t('Switched off') : t('For advanced users, with a separate app');
  };

  // Jede Frage weckt auf dem Rahmen einige Dienste: höchstens alle zehn Sekunden und nur,
  // solange jemand den Abschnitt sieht. Was der Nutzer selbst auslöst, fragt sofort.
  const visible = () => !document.hidden && !!root.closest('details')?.open;
  const plan = () => {
    clearTimeout(timer);
    if (!wait || signal.aborted || !visible()) return;
    timer = setTimeout(() => { if (visible()) refresh(); }, Math.max(0, asked + wait - Date.now()));
  };
  document.addEventListener('visibilitychange', plan, { signal });

  async function refresh() {
    clearTimeout(timer);
    asked = Date.now();
    try {
      const s = await api.get('/api/remote', { signal });
      // Eingaben im Formular nicht wegwerfen: nur bei echter Änderung neu zeichnen.
      const now = JSON.stringify(s);
      if (s.state === 'connected') kept = {};
      if (now !== shown) { shown = now; fill(root, view(s)); summary(brief(s)); }
      wait = BUSY.includes(s.state) ? EVERY : s.state === 'connected' || s.state === 'approval' ? 3 * EVERY : 0;
    } catch (error) {
      if (isAborted(error) || signal.aborted) return;
      if (!shown) { wait = 0; fill(root, problem(error, { retry: refresh })); return; }
      wait = EVERY;
    }
    plan();
  }
  root.start = () => {
    if (!shown) { fill(root, spinner(t('Checking'))); refresh(); return; }
    wait ||= EVERY;
    plan();
  };
  return root;
}
