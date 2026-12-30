// "Von unterwegs nutzen": einrichten, wer Zugang hat, aus und an.
// Fragt den Rahmen erst, wenn der Abschnitt offen ist.
import { h, fill } from '../core/dom.js';
import { api, errorText, isAborted } from '../core/api.js';
import { t, tn } from '../core/sprache.js';
import { form, switchField, textField } from '../core/fields.js';
import { date, dayTime } from '../core/format.js';
import { button, buttonRow, confirmDialog, copyRow, disclosure, notice, problem, spinner } from '../core/ui.js';
import { qrImage } from './qr.js';

const PATH = '/api/zentrale';
/** Abstand der Nachfragen je Zustand; 'off' fragt nicht. */
const EVERY = { connecting: 2000, vorraum: 2000, waiting: 10000, connected: 30000, refused: 30000, falsch: 30000, unbekannt: 30000 };
const WARNING = t('Away from home, the server and Cloudflare could technically read along, including photos. No photos or pages are stored there.');
const KEEP = {
  label: t('Keep a record of display use'),
  hint: t('Once a day the frame sends its counters, the display model and a check number of the device, but no photos. The figures then survive a new memory card.'),
};
const DIAGNOSE = {
  label: t('Allow technical diagnostics'),
  hint: t('For seven days, whoever runs the server can see how often problems occurred. No photos, pages or names.'),
};
const EVENTS = { start: t('Started'), update_gelungen: t('New version installed'), speicher_knapp: t('Space was running low'), display_antwortet_nicht: t('Display did not respond'), leitung_abgerissen: t('Connection to the server dropped') };
const SUMMARY = { connected: t('Connected'), connecting: t('Connecting|frame'), vorraum: t('Being set up'), waiting: t('Not connected right now'), refused: t('Not possible right now'), falsch: t('Not connected, for your safety'), unbekannt: t('Set up again') };

/** Zeile unter der Überschrift des Abschnitts. */
export const summaryOf = (s) => (s.personen.some((p) => p.neu) ? t('Someone new has access') : s.an ? SUMMARY[s.zustand] || t('Switched on') : s.umstieg ? t('Set up once more') : s.personen.length ? t('Switched off') : t('Not set up yet'));
const MEHR = { besitzer: t('Change everything, invite others and restart the frame. Only allow this if you agreed on it.'), mitglied: t('Change photos, pages and settings. Only allow this if you agreed on it.') };
/** Von einem Knopf „Einrichten“ anderswo: Der Abschnitt zeigt dann gleich den Link, ohne dass man noch einmal tippt. */
let direct = false;
export const setUpNext = () => { direct = true; };

/** Woran ein Knopf oder Feld nach dem Neuzeichnen wiederzuerkennen ist. */
const nameOf = (el) => el.labels?.[0]?.textContent || el.textContent;

/** Der ganze Abschnitt. summary(text) ändert die Zeile unter der Überschrift. */
export function zentraleBody({ signal, summary }) {
  const root = h('div', { class: 'stapel' });
  let timer;
  let shown = '';
  let asked = 0;
  let wait = 0;
  let turn = 0;
  let typed = false;
  let details = false;
  let warned = false; // der Hinweis aufs Mitlesen steht je Einrichtung nur einmal da
  signal.addEventListener('abort', () => clearTimeout(timer));

  // Ein Feld für alle Zeichnungen, damit Getipptes beim Nachfragen stehen bleibt.
  const server = textField({ label: t('Server address'), inputmode: 'url', spellcheck: false, onChange: () => { typed = true; server.setError(null); } });
  server.input.setAttribute('autocapitalize', 'none');

  // Genau das, was der Server bekäme. Bleibt beim Nachfragen offen stehen.
  const sentList = h('div', { class: 'stapel' });
  const showSent = async () => {
    fill(sentList, spinner(t('Loading')));
    try {
      const d = await api.get(`${PATH}/diagnose`, { signal });
      const days = new Map();
      for (const e of d.eintraege) days.set(e.zeit, [...(days.get(e.zeit) || []), `${EVENTS[e.art] || e.art}: ${e.anzahl}`]);
      fill(sentList,
        h('p', null, t('Program version: {fassung}', { fassung: d.fassung })),
        // Der Tag beginnt in Weltzeit, mittags ist überall noch derselbe.
        days.size ? h('ul', { class: 'device-protokoll' }, [...days].reverse().map(([zeit, what]) => h('li', null, h('strong', null, date((zeit + 43200) * 1000)), h('span', null, what.join(', ')))))
          : h('p', null, t('None of this has happened in the last two weeks.')));
    } catch (error) { if (!isAborted(error)) fill(sentList, problem(error, { retry: showSent })); }
  };
  const sent = disclosure({ title: t('What gets sent'), summary: t('Day, event and count'), children: sentList });
  sent.addEventListener('toggle', () => { if (sent.open && sent.isConnected) showSent(); });

  const act = async (request) => {
    turn++;
    clearTimeout(timer);
    try { apply(await request()); } finally { plan(); }
  };
  const patch = (body) => act(() => api.patch(PATH, body, { signal }));
  const setUp = (neu = false) => act(() => api.post(`${PATH}/einrichten`, { neu }, { signal }));
  const heading = (text) => h('h3', { class: 'device-schritt', tabindex: '-1' }, text);
  const cancel = () => button({ label: t('Cancel'), busy: t('One moment'), onClick: () => act(() => api.delete(`${PATH}/einrichten`, { signal })) });

  const useServer = async (value) => {
    try {
      await patch({ server: value });
      typed = false;
    } catch (error) {
      if (error.code !== 'invalid') throw error;
      server.setError(errorText(error));
      server.input.focus();
    }
  };
  const otherServer = (s) => {
    if (!typed) server.value = s.server === s.vorgabe ? '' : s.server;
    return disclosure({ title: t('Use a different server'), summary: t('Selected: {server}', { server: s.server }), children: h('div', { class: 'stapel' },
      h('p', null, t('Only needed if you run a server yourself.')),
      form({
        fields: [server], submit: t('Use this server'), busy: t('One moment'),
        check: () => [!server.value.trim() && [server, t('Please enter the server address.')]],
        onSubmit: () => useServer(server.value.trim()),
      }),
      s.server !== s.vorgabe && buttonRow(button({ label: t('Back to {vorgabe}', { vorgabe: s.vorgabe }), busy: t('One moment'), onClick: () => useServer('') }))) });
  };

  const start = (s) => {
    warned = true;
    return [
      s.umstieg ? notice({ kind: 'info', title: t('Set up once more'), text: t('Tap “Set up” and access away from home will work again.') })
        : h('p', null, t('View and change the frame even when you’re not at home.')),
      buttonRow(button({ label: t('Set up'), kind: 'main', busy: t('One moment'), onClick: () => setUp() })),
      h('p', { class: 'feld__hinweis' }, WARNING),
      otherServer(s)];
  };

  const linkView = (s) => {
    const ready = s.zustand === 'vorraum' || s.zustand === 'connected';
    if (!ready) return [
      heading(t('Connect')),
      s.zustand === 'connecting' ? spinner(t('The frame is connecting to the server.'))
        : notice({ kind: 'info', title: t('This is taking longer than usual'), text: t('{text} The frame will try again on its own.', { text: s.text || t('The server is not answering.') }) }),
      buttonRow(cancel())];
    const minutes = Math.max(1, Math.ceil(s.link.sekunden / 60));
    // Am Handy ist meist dieses Gerät gemeint, am Computer das Handy mit der Kamera.
    const phone = matchMedia('(pointer: coarse)').matches;
    const open = buttonRow(button({ label: t('Open on this device'), kind: phone ? 'main' : 'plain', href: s.link.adresse }));
    return [
      heading(t('Connect your phone')),
      s.link.art === 'neu' && s.personen.length > 0 && notice({ kind: 'warning', text: t('As soon as the link is used, everyone who had access so far will lose it.') }),
      h('p', null, phone ? t('For another phone, scan the code with its camera.') : t('Scan the code with your phone’s camera.')),
      phone && open,
      h('div', { class: 'device-fern' },
        qrImage(s.link.adresse, t('QR code to connect the phone')),
        h('div', { class: 'stapel' },
          !phone && open,
          copyRow(t('Link to send'), s.link.adresse),
          h('p', { class: 'feld__hinweis' }, tn(minutes, 'Works once, for one more minute. Whoever opens it gets access.', 'Works once, for {n} more minutes. Whoever opens it gets access.')))),
      !s.personen.length && !warned && h('p', { class: 'feld__hinweis' }, WARNING),
      buttonRow(cancel())];
  };

  const remove = (title, text, path, confirm) => confirmDialog({ title, text, confirm, busy: t('One moment'), danger: true, onConfirm: () => act(() => api.delete(path, { signal })) });
  const disconnect = (p, last) => { remove(t('Disconnect {name}?', { name: p.name }),
    [t('{name} can then no longer reach this frame away from home.', { name: p.name }),
      last && t('After that, access away from home is off.'),
      t('If {name} knows the frame’s password, change that too.', { name: p.name })].filter(Boolean).join(' '), `${PATH}/personen/${p.person}`, t('Disconnect')); };
  const personRow = (p, last, server) => h('div', { class: 'device-lost' },
    h('p', null, h('strong', null, p.name), p.rolle === 'gast' && t(' (view only)')),
    p.neu && notice({ kind: 'info', title: t('{name} is now connected', { name: p.name }),
      text: p.per_link ? t('Connected with the link from here. Don’t know {name}? Then disconnect.', { name: p.name }) : t('Joined with an invitation. Don’t know {name}? Then disconnect.', { name: p.name }),
      actions: buttonRow(
        button({ label: t('OK'), small: true, busy: t('One moment'), onClick: () => act(() => api.post(`${PATH}/personen/${p.person}/gesehen`, {}, { signal })) }),
        button({ label: t('Disconnect'), small: true, onClick: () => disconnect(p, last) })) }),
    p.wunsch && notice({ kind: 'info', title: t('{name} wants to do more', { name: p.name }), text: MEHR[p.wunsch] || '', actions: buttonRow(...[true, false].map((ja) => button({ label: ja ? t('Allow') : t('Decline'), small: true, busy: t('One moment'), onClick: () => act(() => api.post(`${PATH}/personen/${p.person}/rolle`, { rolle: p.wunsch, ja }, { signal })) }))) }),
    p.geraete.map((g) => h('div', { class: 'device-codezeile' }, h('p', null, g.geraet),
      button({ label: t('Sign out device'), small: true, onClick: () => { remove(t('Sign out {device}?', { device: g.geraet }), t('This device then has to sign in again. If it is lost, also remove its sign-in method (passkey) in {name}’s account on {server}.', { name: p.name, server }), `${PATH}/geraete/${g.id}`, t('Sign out device')); } }))),
    !p.geraete.length && h('p', { class: 'feld__hinweis' }, t('No device is connected right now.')),
    buttonRow(button({ label: t('Disconnect {name}', { name: p.name }), small: true, icon: 'x', onClick: () => disconnect(p, last) })));

  const stateNotice = (s) => {
    const again = button({ label: t('Try again'), small: true, busy: t('One moment'), onClick: () => patch({ an: true }) });
    if (!s.an) return notice({ kind: 'info', title: t('Switched off'), text: t('Nobody can reach the frame away from home right now.') });
    if (s.zustand === 'connected') return notice({ kind: 'success', title: t('Reachable away from home'), text: t('Away from home, open {server} in your browser.', { server: s.server }) });
    if (s.zustand === 'waiting') return notice({ kind: 'info', title: t('Not connected right now'), text: t('{text} The frame will try again on its own.', { text: s.text }), actions: again });
    if (s.zustand === 'refused') return notice({ kind: 'warning', title: t('Away from home is not possible right now'), text: s.text, actions: again });
    if (s.zustand === 'falsch') return notice({ kind: 'warning', title: t('Not connected, for your safety'), text: s.text, actions: again });
    if (s.zustand === 'unbekannt') return notice({ kind: 'warning', title: t('Set up once more'), text: s.text, actions: button({ label: t('Set up again'), small: true, busy: t('One moment'), onClick: () => setUp(true) }) });
    return spinner(t('Connecting|now'));
  };

  const keepRow = (s) => {
    const field = switchField({ ...KEEP, value: s.sichern.an, onChange: async (an) => {
      try { await patch({ sichern: an }); } catch (error) { if (!isAborted(error)) { field.value = !an; field.setError(errorText(error)); } }
    } });
    return h('div', null, field, s.sichern.an && h('p', { class: 'feld__hinweis' }, s.sichern.gemeldet ? t('Last reported on {date}.', { date: date(s.sichern.gemeldet * 1000) }) : t('Nothing reported yet.')));
  };
  const diagnoseRow = (s) => {
    const { bis, geholt } = s.diagnose;
    const field = switchField({ ...DIAGNOSE, value: !!bis, onChange: async (an) => {
      try { await patch({ diagnose: an }); } catch (error) { if (!isAborted(error)) { field.value = !an; field.setError(errorText(error)); } }
    } });
    return h('div', { class: 'stapel' },
      h('div', null, field,
        bis && h('p', { class: 'feld__hinweis' }, t('Allowed until {dayTime}. After that it switches off on its own.', { dayTime: dayTime(bis * 1000) })),
        h('p', { class: 'feld__hinweis' }, geholt ? t('Last looked up: {dayTime}.', { dayTime: dayTime(geholt * 1000) }) : t('Never looked up.'))),
      sent);
  };
  const nearbyRow = (s) => {
    const field = switchField({ label: t('Show on the cloud page at home'), value: s.finden, onChange: async (an) => {
      try { await patch({ finden: an }); } catch (error) { if (!isAborted(error)) { field.value = !an; field.setError(errorText(error)); } }
    } });
    return field;
  };
  /** Bleibt offen, wenn sich darin etwas ändert. */
  const more = (s, children) => {
    const el = disclosure({ title: t('Details'), summary: s.server, children });
    el.open = details;
    el.addEventListener('toggle', () => { if (el.isConnected) details = el.open; });
    return el;
  };

  /** Hat der Haushalt mehrere Rahmen, gilt der Link von hier für niemand Neues. Dann geht es gleich zur Einladung. */
  const add = (s) => (s.nur_einladung
    ? [button({ label: t('Invite someone new'), href: `https://${s.server}/#personen` }), button({ label: t('Connect your own phone'), busy: t('One moment'), onClick: () => setUp() })]
    : button({ label: t('Add a person or phone'), busy: t('One moment'), onClick: () => setUp() }));
  const people = (s) => [
    stateNotice(s),
    h('div', { class: 'device-rahmen' }, h('h3', { class: 'device-schritt' }, t('Who has access')), s.personen.map((p) => personRow(p, s.personen.length === 1, s.server))),
    buttonRow(
      s.an && s.zustand !== 'unbekannt' && add(s),
      s.an ? button({ label: t('Switch off'), icon: 'power', busy: t('One moment'), onClick: () => patch({ an: false }) })
        : button({ label: t('Switch on'), kind: 'main', busy: t('One moment'), onClick: () => patch({ an: true }) })),
    more(s, h('div', { class: 'stapel' },
      h('p', { class: 'feld__hinweis' }, WARNING),
      s.an && s.finden !== undefined && nearbyRow(s),
      s.an && s.sichern && keepRow(s),
      s.an && s.diagnose && diagnoseRow(s),
      s.merkmal && h('p', null, t('Server fingerprint: {merkmal}', { merkmal: s.merkmal })),
      h('p', null, t('Can nobody get into the account anymore?')),
      buttonRow(button({ label: t('Remove everyone and reconnect'), busy: t('One moment'), onClick: () => setUp(true) }))))];

  const view = (s) => {
    if (!s.password_set) return [
      notice({ kind: 'info', title: t('Set a password first'), text: t('Without a password, anyone on your Wi-Fi could grant access.'), actions: button({ label: t('Go to password'), small: true, href: '#geraet/passwort' }) })];
    if (s.link) return linkView(s);
    return s.personen.length ? people(s) : start(s);
  };

  function apply(s) {
    // Die Restzeit allein ist kein Grund, jede Sekunde neu zu zeichnen.
    const now = JSON.stringify({ ...s, link: s.link && { ...s.link, sekunden: Math.ceil(s.link.sekunden / 60) } });
    if (now !== shown) {
      const spot = root.contains(document.activeElement) && document.activeElement;
      const same = spot && nameOf(spot);
      shown = now;
      fill(root, view(s));
      summary(summaryOf(s));
      // Der Fokus bleibt auf demselben Element, sonst im Abschnitt und landet beim neuen Schritt.
      if (spot) (spot.isConnected ? spot : [...root.querySelectorAll(spot.tagName)].find((x) => nameOf(x) === same) || root.querySelector('h3[tabindex]') || document.getElementById('titel'))?.focus({ preventScroll: true });
    }
    wait = s.link ? 2000 : s.an ? EVERY[s.zustand] || 0 : 0;
  }

  const visible = () => !document.hidden && !!root.closest('details')?.open;
  function plan() {
    clearTimeout(timer);
    if (!wait || signal.aborted || !visible()) return;
    timer = setTimeout(() => { if (visible()) refresh(); }, Math.max(0, asked + wait - Date.now()));
  }
  document.addEventListener('visibilitychange', plan, { signal });

  async function refresh() {
    clearTimeout(timer);
    asked = Date.now();
    const mine = ++turn;
    const now = direct;
    direct = false;
    try {
      const s = await api.get(PATH, { signal });
      if (mine !== turn) return;
      if (now && s.password_set && !s.link && !s.personen.length) {
        // Klappt es nicht, steht dort der Knopf, und der sagt beim Antippen warum.
        try { await setUp(); return; } catch (error) { if (isAborted(error) || signal.aborted) return; }
      }
      apply(s);
    } catch (error) {
      if (isAborted(error) || signal.aborted || mine !== turn) return;
      if (!shown) {
        wait = 0;
        fill(root, error.status === 404 ? notice({ kind: 'info', text: t('This frame can’t do that yet.') }) : problem(error, { retry: refresh }));
        return;
      }
      wait = EVERY.waiting;
    }
    plan();
  }
  root.start = () => {
    // Bei jedem Öffnen gleich nachsehen, auch im ausgeschalteten Zustand.
    if (!shown) fill(root, spinner(t('Checking')));
    refresh();
  };
  return root;
}
