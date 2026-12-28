// "Über ein VPN verbinden": VPN einrichten, Adresse zeigen, trennen, entfernen.
// Fragt den Rahmen erst, wenn der Abschnitt offen ist.
import { h, fill } from '../core/dom.js';
import { api, isAborted } from '../core/api.js';
import { t, tx } from '../core/sprache.js';
import { choiceField, filePicker, form, passwordField, switchField, textField } from '../core/fields.js';
import { button, buttonRow, confirmDialog, copyRow, notice, problem, spinner } from '../core/ui.js';
import { date } from '../core/format.js';

const PROVIDERS = {
  netbird: {
    name: 'NetBird', text: t('For most people. German provider, free for up to 5 people and 100 devices.'),
    size: t('about 16 MB to download and 40 MB of space used'), site: 'https://app.netbird.io', free: 200,
    keyHint: t('In NetBird, create a one-time key under “Setup Keys” and paste it here.'),
    keyText: t('Stays connected for good. Best for frames that hang somewhere else.'),
    linkText: t('Faster, but NetBird signs the frame out again after 24 hours until you turn that off in your account.'),
  },
  tailscale: {
    name: 'Tailscale', text: t('Very popular. Free for personal use, up to 6 people.'),
    size: t('about 37 MB to download and 70 MB of space used'), site: 'https://login.tailscale.com', free: 300,
    keyHint: t('In Tailscale, create an “Auth key” under “Settings”, “Keys”. It starts with tskey-auth-.'),
    keyText: t('Handy if you set up several frames.'),
    linkText: t('You open a link and sign in. The easiest way.'),
  },
  wireguard: { name: 'WireGuard', text: t('For FRITZ!Box or your own server. No account, but you need a file from it.') },
};
const STEPS = {
  loading: t('Loading the program.'), installing: t('Installing the program.'), connecting: t('The frame is connecting.'),
  checking: t('The frame is checking that everything still works at home. This takes half a minute.'), disconnecting: t('Disconnecting remote access.'), removing: t('Removing remote access.'),
};
const EVERY = 10000;
const BUSY = ['working', 'login', 'connecting'];
const port = () => (location.port && location.port !== '80' ? `:${location.port}` : '');
const link = (href, text) => h('a', { href, target: '_blank', rel: 'noopener noreferrer' }, text);

const qr = (what, alt) => h('img', { class: 'device-qr', src: `/api/remote/qr/${what}?${Date.now()}`, alt, width: '176', height: '176' });

function about() {
  return h('div', { class: 'stapel' },
    h('p', null, t('This lets you set up the frame even when you’re not on its Wi-Fi, for example the one at your parents’ place. The frame and your phone get their own encrypted connection (VPN) for this.')),
    h('ul', { class: 'device-punkte' },
      h('li', null, t('The frame isn’t open to the internet. Only devices you add yourself can reach it, and your password is still required.')),
      h('li', null, t('This does not make other devices on your home network reachable.')),
      h('li', null, t('It doesn’t help when the frame is off or has no Wi-Fi.')),
      h('li', null, t('The connection stays open all the time. That uses a bit more power and memory.'))));
}

function setupForm(state, run) {
  let config = '';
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
        h('p', null, t('In the FRITZ!Box: “Internet”, “Permit Access”, “VPN (WireGuard)”, choose “Connect a single device” there, then “Download Settings”. Use a separate file for each frame.')),
        h('p', { class: 'feld__hinweis' }, t('The frame only takes over the connection. It leaves out commands and any rerouting of all internet traffic from the file.')),
        file, chosen, error,
        buttonRow(button({ label: t('Set up WireGuard'), kind: 'main', busy: t('One moment'), onClick: async () => {
          if (!config) { error.hidden = false; error.textContent = t('Please choose the file first.'); return; }
          await run({ provider: id, config });
        } })));
      return;
    }
    const key = passwordField({ label: t('Key'), autocomplete: 'off', hint: p.keyHint });
    const server = textField({ label: t('Server address'), type: 'url', inputmode: 'url', hint: id === 'tailscale' ? t('Starts with https://, for example your Headscale.') : t('Starts with https://.') });
    const how = choiceField({
      label: t('How do you want to sign the frame in?'), layout: 'liste', value: id === 'netbird' ? 'key' : 'link',
      options: (id === 'netbird' ? ['key', 'link'] : ['link', 'key']).map((v) => ({ value: v, label: v === 'key' ? t('With a key') : t('With a link'), text: v === 'key' ? p.keyText : p.linkText })),
      onChange: () => sync(),
    });
    const own = switchField({ label: t('Use your own server'), hint: t('Only if you or someone you know runs {server} yourselves.', { server: id === 'tailscale' ? 'Headscale' : 'NetBird' }), value: false, onChange: () => sync() });
    const sync = () => {
      // Headscale kennt keine Anmeldeseite für Laien, dort geht nur der Schlüssel.
      const only = own.value && id === 'tailscale';
      if (only) how.value = 'key';
      how.hidden = only;
      key.hidden = how.value !== 'key';
      server.hidden = !own.value;
    };
    sync();
    fill(box,
      h('p', null, tx('You need an account: {link}. Also install their app on your phone.', { link: link(p.site, t('Open {name}', { name: p.name })) })),
      form({
        fields: [how, key, own, server], submit: t('Set up {name}', { name: p.name }), busy: t('One moment'),
        check: () => [
          own.value && !/^https:\/\/[^\s/]+/.test(server.value.trim()) && [server, t('The address starts with https://.')],
          how.value === 'key' && !key.value.trim() && [key, t('Please paste the key.')],
        ],
        onSubmit: () => run({ provider: id, server: own.value ? server.value.trim() : '', key: how.value === 'key' ? key.value.trim() : '' }),
      }),
      state.provider !== id && h('p', { class: 'feld__hinweis' }, t('Setting up means {size}. {free} MB need to be free. On small frames this takes a few minutes.', { size: p.size, free: p.free })));
  };
  if (state.provider) {
    draw(state.provider);
    return box;
  }
  const choice = choiceField({ label: t('Provider'), layout: 'liste', value: 'netbird', options: Object.entries(PROVIDERS).map(([value, p]) => ({ value, label: p.name, text: p.text })), onChange: draw });
  draw('netbird');
  return h('div', { class: 'stapel' }, choice, box);
}

/** Der ganze Abschnitt. summary(text) ändert die Zeile unter der Überschrift. */
export function remoteBody({ signal, summary }) {
  const root = h('div', { class: 'stapel' });
  let timer;
  let shown = '';
  let asked = 0;
  let wait = 0;
  signal.addEventListener('abort', () => clearTimeout(timer));

  const act = (path, body) => async () => { await api.post(path, body); shown = ''; await refresh(); };
  const stop = (label, kind) => button({ label, kind, busy: t('One moment'), onClick: act('/api/remote/disconnect') });
  const ask = (s, remove) => {
    const name = PROVIDERS[s.provider].name;
    const here = s.here ? t(' You are using this connection right now: afterwards you can only reach the frame on its Wi-Fi.') : t(' On its Wi-Fi you can reach the frame as usual.');
    confirmDialog({
      title: remove ? t('Remove remote access?') : t('Disconnect remote access?'), danger: remove,
      text: (!remove ? t('You can switch it on again later without signing in again.')
        : s.provider === 'wireguard' ? t('The frame deletes its sign-in with {name}. To set it up again, you have to sign it in again.', { name })
          : t('The frame deletes its sign-in with {name} and the program. To set it up again, you have to sign it in again.', { name })) + here,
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
        ? notice({ kind: 'warning', title: t('The other side isn’t answering yet'), text: t('Check again in a few minutes. If it stays like this, the file is wrong or the other router can’t be reached.') })
        : notice({ kind: 'success', title: t('Reachable away from home'), text: t('The frame is connected via {name}.', { name }) }),
      address && h('div', { class: 'device-fern' },
        h('div', { class: 'stapel' }, copyRow(t('Address for away from home'), address), s.name && copyRow(t('Or by name'), `http://${s.name}${port()}`)),
        qr('address', t('QR code with the address for away from home'))),
      h('p', null, s.provider === 'wireguard'
        ? t('Away from home, turn on the VPN on your phone first, then open this address.')
        : t('Install {name} on your phone, sign in with the same account and open this address. Save it as a bookmark.', { name })),
      s.expires && s.managed && notice({ kind: 'info', title: t('The sign-in is valid until {expires}', { expires: date(s.expires) }), text: s.provider === 'tailscale'
        ? t('After that you have to sign the frame in again. To avoid that for good: in Tailscale under “Machines”, choose “Disable key expiry” for the frame.')
        : t('After that you have to sign the frame in again. To avoid that for good: in NetBird, turn off session expiry for the frame.') }),
      s.managed ? buttonRow(off(s), gone(s)) : h('p', { class: 'feld__hinweis' }, t('This access was set up by hand. The frame only shows it and changes nothing.')),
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
    if (s.provider && !s.managed) return [notice({ kind: 'info', title: t('{name} is there, but not connected', { name: p.name }), text: t('This access was set up by hand. The frame only shows it and changes nothing.') })];
    if (!s.available) return [about(), notice({ kind: 'info', text: t('This frame can’t set this up on its own yet. It needs the ready-made memory card image for that.') })];
    if (!s.password_set) return [about(), notice({ kind: 'warning', title: t('Set a password first'), text: t('Without a password there is no access away from home.'), actions: button({ label: t('Go to password'), small: true, href: '#geraet/passwort' }) })];
    if (s.state === 'off') {
      // Mit falschem Schlüssel hilft kein Wiederverbinden, nur eine neue Anmeldung.
      const again = s.problem && ['bad_key', 'key_expired', 'login_timeout', 'bad_config'].includes(s.problem.code);
      return [
        failed || notice({ kind: 'info', title: t('Switched off'), text: t('{name} is set up, but not connected right now.', { name: p.name }) }),
        again ? [setupForm(s, run), buttonRow(gone(s))] : buttonRow(button({ label: t('Reconnect'), kind: 'main', busy: t('One moment'), onClick: () => run({ provider: s.provider }) }), gone(s))];
    }
    if (s.state === 'expired') return [
      failed || notice({ kind: 'warning', title: t('The sign-in has expired'), text: t('Sign the frame in again at {name}.', { name: p.name }) }), setupForm(s, run), buttonRow(gone(s))];
    return [failed, about(), setupForm(s, run)];
  };

  const brief = (s) => {
    if (s.state === 'connected') return t('Connected via {name}', { name: PROVIDERS[s.provider].name });
    if (BUSY.includes(s.state)) return t('Being set up');
    return s.provider ? t('Switched off') : t('Set up the frame without being on its Wi-Fi');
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
