// "Von unterwegs erreichbar": VPN einrichten, Adresse zeigen, trennen, entfernen.
// Fragt den Rahmen erst, wenn der Abschnitt offen ist.
import { h, fill, uid } from '../core/dom.js';
import { api, isAborted } from '../core/api.js';
import { choiceField, filePicker, form, passwordField, switchField, textField } from '../core/fields.js';
import { button, buttonRow, confirmDialog, notice, problem, spinner } from '../core/ui.js';
import { date } from '../core/format.js';

const PROVIDERS = {
  netbird: {
    name: 'NetBird', text: 'Für die meisten. Deutscher Anbieter, kostenlos bis 5 Personen und 100 Geräte.',
    size: 'etwa 16 MB geladen und 40 MB Speicher belegt', site: 'https://app.netbird.io', free: 200,
    keyHint: 'In NetBird unter „Setup Keys“ einen Schlüssel für eine Verwendung erstellen und hier einfügen.',
    keyText: 'Bleibt dauerhaft verbunden. Am besten für Rahmen, die woanders hängen.',
    linkText: 'Schneller, NetBird meldet den Rahmen aber nach 24 Stunden wieder ab, bis du das in deinem Konto ausschaltest.',
  },
  tailscale: {
    name: 'Tailscale', text: 'Sehr verbreitet. Für private Nutzung kostenlos, bis 6 Personen.',
    size: 'etwa 37 MB geladen und 70 MB Speicher belegt', site: 'https://login.tailscale.com', free: 300,
    keyHint: 'In Tailscale unter „Settings“, „Keys“ einen „Auth key“ erstellen. Er beginnt mit tskey-auth-.',
    keyText: 'Praktisch, wenn du mehrere Rahmen einrichtest.',
    linkText: 'Du öffnest einen Link und meldest dich an. Am einfachsten.',
  },
  wireguard: { name: 'WireGuard', text: 'Für FRITZ!Box oder eigenen Server. Ohne Konto, du brauchst eine Datei daraus.' },
};
const STEPS = {
  loading: 'Das Programm wird geladen.', installing: 'Das Programm wird eingerichtet.', connecting: 'Der Rahmen verbindet sich.',
  checking: 'Der Rahmen prüft, ob zu Hause noch alles geht. Das dauert eine halbe Minute.', disconnecting: 'Der Fernzugriff wird getrennt.', removing: 'Der Fernzugriff wird entfernt.',
};
const EVERY = 10000;
const BUSY = ['working', 'login', 'connecting'];
const port = () => (location.port && location.port !== '80' ? `:${location.port}` : '');
const link = (href, text) => h('a', { href, target: '_blank', rel: 'noopener noreferrer' }, text);

/** Kopiert auch über http, wo es keine Zwischenablage gibt. */
function copyRow(label, text) {
  const id = uid('fern');
  const input = h('input', { id, class: 'eingabe', readonly: true, value: text, on: { focus: () => input.select() } });
  const told = h('p', { class: 'feld__hinweis', role: 'status' });
  const go = button({ label: 'Kopieren', icon: 'copy', onClick: () => {
    input.focus(); input.select();
    told.textContent = document.execCommand('copy') ? 'Kopiert.' : 'Das ging nicht. Der Text ist markiert, kopiere ihn von Hand.';
  } });
  return h('div', { class: 'feld' }, h('label', { class: 'feld__name', for: id }, label), h('div', { class: 'eingabe-reihe' }, input, go), told);
}
const qr = (what, alt) => h('img', { class: 'device-qr', src: `/api/remote/qr/${what}?${Date.now()}`, alt, width: '176', height: '176' });

function about() {
  return h('div', { class: 'stapel' },
    h('p', null, 'Damit stellst du den Rahmen auch ein, wenn du nicht in seinem WLAN bist, zum Beispiel den bei deinen Eltern. Rahmen und Handy bekommen dafür eine eigene, verschlüsselte Verbindung (VPN).'),
    h('ul', { class: 'device-punkte' },
      h('li', null, 'Der Rahmen steht nicht offen im Internet. Nur Geräte, die du selbst dazunimmst, erreichen ihn, und dein Passwort bleibt nötig.'),
      h('li', null, 'Andere Geräte im Heimnetz werden dadurch nicht erreichbar.'),
      h('li', null, 'Es hilft nicht, wenn der Rahmen aus ist oder kein WLAN hat.'),
      h('li', null, 'Die Verbindung bleibt ständig offen. Das braucht etwas mehr Strom und Arbeitsspeicher.')));
}

function setupForm(state, run) {
  let config = '';
  const box = h('div', { class: 'stapel' });
  const draw = (id) => {
    const p = PROVIDERS[id];
    if (id === 'wireguard') {
      const chosen = h('p', { class: 'feld__hinweis', role: 'status' }, config ? 'Datei ausgewählt.' : 'Noch keine Datei ausgewählt.');
      const error = h('p', { class: 'feld__fehler', role: 'alert', hidden: true });
      const file = filePicker({
        label: 'WireGuard-Datei wählen', accept: '.conf,text/plain', kind: 'plain', icon: 'upload',
        onFiles: async ([f]) => {
          config = f.size > 8192 ? '' : await f.text();
          error.hidden = !!config;
          error.textContent = config ? '' : 'Das ist keine WireGuard-Datei. Sie endet auf .conf und ist sehr klein.';
          chosen.textContent = config ? `Ausgewählt: ${f.name}` : 'Noch keine Datei ausgewählt.';
        },
      });
      fill(box,
        h('p', null, 'In der FRITZ!Box: „Internet“, „Freigaben“, „VPN (WireGuard)“, dort ein einzelnes Gerät hinzufügen und die Datei herunterladen. Nimm für jeden Rahmen eine eigene Datei.'),
        h('p', { class: 'feld__hinweis' }, 'Der Rahmen übernimmt nur die Verbindung. Befehle und Umleitungen des ganzen Internetverkehrs aus der Datei lässt er weg.'),
        file, chosen, error,
        buttonRow(button({ label: 'WireGuard einrichten', kind: 'main', busy: 'Einen Moment', onClick: async () => {
          if (!config) { error.hidden = false; error.textContent = 'Bitte wähle zuerst die Datei.'; return; }
          await run({ provider: id, config });
        } })));
      return;
    }
    const key = passwordField({ label: 'Schlüssel', autocomplete: 'off', hint: p.keyHint });
    const server = textField({ label: 'Adresse des Servers', type: 'url', inputmode: 'url', hint: `Beginnt mit https://${id === 'tailscale' ? ', zum Beispiel dein Headscale' : ''}.` });
    const how = choiceField({
      label: 'Wie möchtest du den Rahmen anmelden?', layout: 'liste', value: id === 'netbird' ? 'key' : 'link',
      options: (id === 'netbird' ? ['key', 'link'] : ['link', 'key']).map((v) => ({ value: v, label: v === 'key' ? 'Mit einem Schlüssel' : 'Per Link', text: v === 'key' ? p.keyText : p.linkText })),
      onChange: () => sync(),
    });
    const own = switchField({ label: 'Eigenen Server benutzen', hint: `Nur, wenn du oder jemand für dich ${id === 'tailscale' ? 'Headscale' : 'NetBird'} selbst betreibt.`, value: false, onChange: () => sync() });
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
      h('p', null, 'Du brauchst ein Konto: ', link(p.site, `${p.name} öffnen`), '. Installiere dort auch die App auf deinem Handy.'),
      form({
        fields: [how, key, own, server], submit: `${p.name} einrichten`, busy: 'Einen Moment',
        check: () => [
          own.value && !/^https:\/\/[^\s/]+/.test(server.value.trim()) && [server, 'Die Adresse beginnt mit https://.'],
          how.value === 'key' && !key.value.trim() && [key, 'Bitte füge den Schlüssel ein.'],
        ],
        onSubmit: () => run({ provider: id, server: own.value ? server.value.trim() : '', key: how.value === 'key' ? key.value.trim() : '' }),
      }),
      state.provider !== id && h('p', { class: 'feld__hinweis' }, `Beim Einrichten werden ${p.size}. Es müssen ${p.free} MB frei sein. Auf kleinen Rahmen dauert das einige Minuten.`));
  };
  if (state.provider) {
    draw(state.provider);
    return box;
  }
  const choice = choiceField({ label: 'Anbieter', layout: 'liste', value: 'netbird', options: Object.entries(PROVIDERS).map(([value, p]) => ({ value, label: p.name, text: p.text })), onChange: draw });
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
  const stop = (label, kind) => button({ label, kind, busy: 'Einen Moment', onClick: act('/api/remote/disconnect') });
  const ask = (s, remove) => {
    const name = PROVIDERS[s.provider].name;
    const here = s.here ? ' Du bist gerade über diese Verbindung hier: Danach erreichst du den Rahmen erst wieder in seinem WLAN.' : ' In seinem WLAN erreichst du den Rahmen weiter wie gewohnt.';
    confirmDialog({
      title: remove ? 'Fernzugriff entfernen?' : 'Fernzugriff trennen?', danger: remove,
      text: (remove ? `Der Rahmen löscht seine Anmeldung bei ${name}${s.provider === 'wireguard' ? '' : ' und das Programm'}. Zum Wiedereinrichten musst du ihn neu anmelden.` : 'Du kannst ihn später ohne neue Anmeldung wieder einschalten.') + here,
      confirm: remove ? 'Fernzugriff entfernen' : 'Fernzugriff trennen', busy: 'Einen Moment',
      onConfirm: act(remove ? '/api/remote/remove' : '/api/remote/disconnect'),
    });
  };
  const off = (s) => button({ label: 'Trennen', icon: 'pause', onClick: () => ask(s, false) });
  const gone = (s) => button({ label: 'Entfernen', icon: 'trash-2', onClick: () => ask(s, true) });
  const run = async (request) => { await api.post('/api/remote/connect', request); shown = ''; await refresh(); root.scrollIntoView({ block: 'nearest' }); };

  const connected = (s) => {
    const name = PROVIDERS[s.provider].name;
    const address = s.address && `http://${s.address}${port()}`;
    return [
      s.answered === false
        ? notice({ kind: 'warning', title: 'Die Gegenstelle antwortet noch nicht', text: 'Prüfe in ein paar Minuten noch einmal. Bleibt es dabei, stimmt die Datei nicht oder der andere Router ist nicht erreichbar.' })
        : notice({ kind: 'success', title: 'Von unterwegs erreichbar', text: `Der Rahmen ist über ${name} verbunden.` }),
      address && h('div', { class: 'device-fern' },
        h('div', { class: 'stapel' }, copyRow('Adresse von unterwegs', address), s.name && copyRow('Oder mit Namen', `http://${s.name}${port()}`)),
        qr('address', 'QR-Code mit der Adresse von unterwegs')),
      h('p', null, s.provider === 'wireguard'
        ? 'Schalte unterwegs auf deinem Handy zuerst das VPN ein und öffne dann diese Adresse.'
        : `Installiere ${name} auf deinem Handy, melde dich mit demselben Konto an und öffne dann diese Adresse. Speichere sie als Lesezeichen.`),
      s.expires && s.managed && notice({ kind: 'info', title: `Die Anmeldung gilt bis ${date(s.expires)}`, text: s.provider === 'tailscale'
        ? 'Danach musst du den Rahmen neu anmelden. Damit das nie nötig ist: in Tailscale unter „Machines“ beim Rahmen „Disable key expiry“ wählen.'
        : 'Danach musst du den Rahmen neu anmelden. Damit das nie nötig ist: in NetBird beim Rahmen das Ablaufen der Sitzung ausschalten.' }),
      s.managed ? buttonRow(off(s), gone(s)) : h('p', { class: 'feld__hinweis' }, 'Dieser Zugang wurde von Hand eingerichtet. Der Rahmen zeigt ihn nur an und ändert nichts daran.'),
    ];
  };

  const view = (s) => {
    const p = PROVIDERS[s.provider];
    const failed = s.problem && notice({ kind: 'error', title: 'Das hat nicht geklappt', text: s.problem.message });
    if (s.state === 'login') return [
      h('p', null, `Melde den Rahmen jetzt bei ${p.name} an. Der Link gilt 10 Minuten.`),
      buttonRow(button({ label: 'Anmeldeseite öffnen', kind: 'main', onClick: () => { window.open(s.login_url, '_blank', 'noopener,noreferrer'); } }), stop('Abbrechen')),
      h('p', { class: 'feld__hinweis' }, 'Oder mit einem anderen Handy scannen:'), qr('login', 'QR-Code zur Anmeldeseite'),
      spinner('Wartet auf deine Anmeldung.')];
    if (s.state === 'working' || s.state === 'connecting') return [
      spinner(STEPS[s.step] || 'Einen Moment.'),
      h('p', { class: 'feld__hinweis' }, 'Lass den Stecker drin. Du kannst diese Seite verlassen.'),
      s.step === 'connecting' && buttonRow(stop('Abbrechen'))];
    if (s.state === 'connected') return connected(s);
    if (s.state === 'approval') return [
      notice({ kind: 'warning', title: 'Noch eine Freigabe nötig', text: `Gib den Rahmen in deinem Konto bei ${p.name} frei. Danach geht es hier von selbst weiter.` }), buttonRow(off(s), gone(s))];
    if (s.provider && !s.managed) return [notice({ kind: 'info', title: `${p.name} ist da, aber nicht verbunden`, text: 'Dieser Zugang wurde von Hand eingerichtet. Der Rahmen zeigt ihn nur an und ändert nichts daran.' })];
    if (!s.available) return [about(), notice({ kind: 'info', text: 'Dieser Rahmen kann das noch nicht selbst einrichten. Dafür braucht er das fertige Speicherkarten-Abbild.' })];
    if (!s.password_set) return [about(), notice({ kind: 'warning', title: 'Zuerst ein Passwort festlegen', text: 'Ohne Passwort gibt es keinen Zugriff von unterwegs.', actions: button({ label: 'Zum Passwort', small: true, href: '#geraet/passwort' }) })];
    if (s.state === 'off') {
      // Mit falschem Schlüssel hilft kein Wiederverbinden, nur eine neue Anmeldung.
      const again = s.problem && ['bad_key', 'key_expired', 'login_timeout', 'bad_config'].includes(s.problem.code);
      return [
        failed || notice({ kind: 'info', title: 'Ausgeschaltet', text: `${p.name} ist eingerichtet, aber gerade nicht verbunden.` }),
        again ? [setupForm(s, run), buttonRow(gone(s))] : buttonRow(button({ label: 'Wieder verbinden', kind: 'main', busy: 'Einen Moment', onClick: () => run({ provider: s.provider }) }), gone(s))];
    }
    if (s.state === 'expired') return [
      failed || notice({ kind: 'warning', title: 'Die Anmeldung ist abgelaufen', text: `Melde den Rahmen bei ${p.name} neu an.` }), setupForm(s, run), buttonRow(gone(s))];
    return [failed, about(), setupForm(s, run)];
  };

  const brief = (s) => {
    if (s.state === 'connected') return `Verbunden über ${PROVIDERS[s.provider].name}`;
    if (BUSY.includes(s.state)) return 'Wird eingerichtet';
    return s.provider ? 'Ausgeschaltet' : 'Den Rahmen einstellen, ohne in seinem WLAN zu sein';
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
    if (!shown) { fill(root, spinner('Wird geprüft')); refresh(); return; }
    wait ||= EVERY;
    plan();
  };
  return root;
}
