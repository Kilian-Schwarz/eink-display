// "Von unterwegs nutzen": einrichten, Ja oder Nein, wer Zugang hat, aus und an.
// Fragt den Rahmen erst, wenn der Abschnitt offen ist.
import { h, fill } from '../core/dom.js';
import { api, errorText, isAborted } from '../core/api.js';
import { form, switchField, textField } from '../core/fields.js';
import { date, dayTime } from '../core/format.js';
import { button, buttonRow, confirmDialog, copyRow, disclosure, notice, problem, spinner } from '../core/ui.js';
import { qrImage } from './qr.js';

const PATH = '/api/zentrale';
/** Abstand der Nachfragen je Zustand; 'off' fragt nicht. */
const EVERY = { connecting: 2000, vorraum: 2000, waiting: 10000, connected: 30000, refused: 30000, falsch: 30000, unbekannt: 30000 };
const WARNING = 'Der Server und Cloudflare leiten weiter, was du unterwegs ansiehst und änderst, auch Fotos. Wer sie betreibt, könnte technisch mitlesen. Gespeichert werden keine Fotos und Seiten. Zu Hause ändert sich nichts.';
export const KEEP = {
  label: 'Nutzung des Displays sichern',
  hint: 'Einmal am Tag meldet der Rahmen dem Server, wie oft sich das Bild geändert hat, wie lange er lief und wie oft er gestartet ist. So bleibt der Stand erhalten, wenn du die Speicherkarte wechselst oder den Rahmen zurücksetzt. Dazu kommen das Modell des Displays und eine Prüfsumme der Gerätenummer, aber keine Fotos, Seiten oder Namen.',
};
const DIAGNOSE = {
  label: 'Technische Diagnose erlauben',
  hint: 'Hilft, wenn etwas nicht läuft: Wer den Server betreibt, kann sieben Tage lang abrufen, wie oft was passiert ist, zum Beispiel Neustarts. Keine Fotos, Seiten, Namen, Orte, WLAN-Namen oder Adressen.',
};
const EVENTS = { start: 'Gestartet', update_gelungen: 'Neue Version installiert', speicher_knapp: 'Platz war knapp', display_antwortet_nicht: 'Display hat nicht geantwortet', leitung_abgerissen: 'Verbindung zum Server abgerissen' };
const SUMMARY = { connected: 'Verbunden', connecting: 'Verbindet sich', vorraum: 'Wird eingerichtet', waiting: 'Gerade nicht verbunden', refused: 'Gerade nicht möglich', falsch: 'Nicht verbunden, zu deiner Sicherheit', unbekannt: 'Neu einrichten' };

/** Zeile unter der Überschrift des Abschnitts. */
export const summaryOf = (s) => (s.frage ? 'Jemand wartet auf deine Antwort' : s.personen.some((p) => p.neu) ? 'Jemand Neues hat Zugang' : s.an ? SUMMARY[s.zustand] || 'Eingeschaltet' : s.umstieg ? 'Einmal neu einrichten' : s.personen.length ? 'Ausgeschaltet' : 'Noch nicht eingerichtet');
const MEHR = { besitzer: 'Von unterwegs alles ändern, andere einladen, Updates starten und den Rahmen neu starten. Erlaube es nur, wenn ihr das so eingestellt habt.', mitglied: 'Von unterwegs Fotos, Seiten und Einstellungen ändern. Erlaube es nur, wenn ihr das so eingestellt habt.' };
/** Ja oder Nein zu Anfrage nr; liefert den neuen Stand. Der Haken zählt nur beim Ja. */
export const answerTo = (nr, ja, sichern, signal) => api.post(`${PATH}/antwort`, { nr, ja, sichern: ja && sichern }, { signal });
/** Wer fragt, was das Ja bewirkt und die zwei Knöpfe. Dieselbe Frage steht auf der Startseite. */
export const questionParts = ({ frage: f, personen }, keep, answer) => [
  h('p', null, h('strong', null, f.name), ' möchte diesen Rahmen von unterwegs nutzen.'),
  h('p', { class: 'feld__hinweis' }, `Gerät: ${f.geraet}. Stimme nur zu, wenn du weißt, wer das ist.`),
  f.art === 'neu' && personen.length > 0 && notice({ kind: 'warning', text: 'Alle bisherigen Personen verlieren dann den Zugang.' }),
  f.art === 'neu' && keep,
  buttonRow(
    button({ label: 'Ja, erlauben', kind: 'main', busy: 'Einen Moment', onClick: () => answer(f.nr, true) }),
    button({ label: 'Nein, ablehnen', busy: 'Einen Moment', onClick: () => answer(f.nr, false) }))];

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
  signal.addEventListener('abort', () => clearTimeout(timer));

  // Ein Feld für alle Zeichnungen, damit Getipptes beim Nachfragen stehen bleibt.
  const server = textField({ label: 'Adresse des Servers', inputmode: 'url', spellcheck: false, onChange: () => { typed = true; server.setError(null); } });
  server.input.setAttribute('autocapitalize', 'none');

  // Ebenso der Haken beim Zustimmen. Vorgabe aus, für jede Anfrage neu.
  const keep = switchField({ ...KEEP, value: false });
  let keepFor = null;

  // Genau das, was der Server bekäme. Bleibt beim Nachfragen offen stehen.
  const sentList = h('div', { class: 'stapel' });
  const showSent = async () => {
    fill(sentList, spinner('Wird geladen'));
    try {
      const d = await api.get(`${PATH}/diagnose`, { signal });
      const days = new Map();
      for (const e of d.eintraege) days.set(e.zeit, [...(days.get(e.zeit) || []), `${EVENTS[e.art] || e.art}: ${e.anzahl}`]);
      fill(sentList,
        h('p', null, `Version des Programms: ${d.fassung}`),
        // Der Tag beginnt in Weltzeit, mittags ist überall noch derselbe.
        days.size ? h('ul', { class: 'device-protokoll' }, [...days].reverse().map(([zeit, what]) => h('li', null, h('strong', null, date((zeit + 43200) * 1000)), h('span', null, what.join(', ')))))
          : h('p', null, 'In den letzten zwei Wochen ist nichts davon passiert.'));
    } catch (error) { if (!isAborted(error)) fill(sentList, problem(error, { retry: showSent })); }
  };
  const sent = disclosure({ title: 'Das wird übertragen', summary: 'Tag, Ereignis und Anzahl', children: sentList });
  sent.addEventListener('toggle', () => { if (sent.open && sent.isConnected) showSent(); });

  const act = async (request) => {
    turn++;
    clearTimeout(timer);
    try { apply(await request()); } finally { plan(); }
  };
  const patch = (body) => act(() => api.patch(PATH, body, { signal }));
  const setUp = (neu = false) => act(() => api.post(`${PATH}/einrichten`, { neu }, { signal }));
  const answer = async (nr, ja) => {
    // Ist der Link inzwischen abgelaufen, zeigt die Seite einfach den neuen Stand.
    try { await act(() => answerTo(nr, ja, keepFor === nr && keep.value, signal)); } catch (error) { if (error.code !== 'vorbei') throw error; await refresh(); }
  };

  const step = (n, text) => h('h3', { class: 'device-schritt', tabindex: '-1' }, `Schritt ${n} von 3: ${text}`);
  const cancel = () => button({ label: 'Abbrechen', busy: 'Einen Moment', onClick: () => act(() => api.delete(`${PATH}/einrichten`, { signal })) });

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
    return disclosure({ title: 'Anderen Server verwenden', summary: `Ausgewählt: ${s.server}`, children: h('div', { class: 'stapel' },
      h('p', null, 'Nur nötig, wenn du selbst einen Server betreibst.'),
      form({
        fields: [server], submit: 'Diesen Server verwenden', busy: 'Einen Moment',
        check: () => [!server.value.trim() && [server, 'Bitte gib die Adresse des Servers ein.']],
        onSubmit: () => useServer(server.value.trim()),
      }),
      s.server !== s.vorgabe && buttonRow(button({ label: `Zurück zu ${s.vorgabe}`, busy: 'Einen Moment', onClick: () => useServer('') }))) });
  };

  const start = (s) => [
    s.umstieg && notice({ kind: 'info', title: 'Einmal neu einrichten', text: 'Der Zugang von unterwegs ist neu gebaut. Tippe auf „Einrichten“, danach geht es wieder.' }),
    h('p', null, 'Sieh und ändere den Rahmen auch, wenn du nicht zu Hause bist. Du brauchst dafür nur ein Handy oder einen Computer mit Internet.'),
    h('p', { class: 'feld__hinweis' }, WARNING),
    buttonRow(button({ label: 'Einrichten', kind: 'main', busy: 'Einen Moment', onClick: () => setUp() })),
    otherServer(s)];

  const linkView = (s) => {
    const ready = s.zustand === 'vorraum' || s.zustand === 'connected';
    if (!ready) return [
      step(1, 'Verbinden'),
      s.zustand === 'connecting' ? spinner('Der Rahmen verbindet sich mit dem Server.')
        : notice({ kind: 'info', title: 'Das dauert gerade länger', text: `${s.text || 'Der Server antwortet nicht.'} Der Rahmen versucht es von selbst weiter. Du kannst auch später noch einmal anfangen.` }),
      buttonRow(cancel())];
    const minutes = Math.max(1, Math.ceil(s.link.sekunden / 60));
    return [
      step(2, 'Handy verbinden'),
      h('p', null, 'Scanne den Code mit der Kamera des Handys, das du unterwegs benutzt. Oder öffne den Link gleich auf diesem Gerät.'),
      s.link.art === 'neu' && s.personen.length > 0 && notice({ kind: 'warning', text: 'Sobald du zustimmst, verlieren alle bisherigen Personen den Zugang.' }),
      h('div', { class: 'device-fern' },
        qrImage(s.link.adresse, 'QR-Code zum Verbinden des Handys'),
        h('div', { class: 'stapel' },
          buttonRow(button({ label: 'Auf diesem Gerät öffnen', kind: 'main', href: s.link.adresse })),
          copyRow('Link zum Verschicken', s.link.adresse),
          h('p', { class: 'feld__hinweis' }, `Gilt noch ${minutes === 1 ? 'eine Minute' : `${minutes} Minuten`} und nur einmal. Danach fragt dich diese Seite, ob du zustimmst.`))),
      buttonRow(cancel())];
  };

  const question = (s) => {
    const f = s.frage;
    if (keepFor !== f.nr) { keepFor = f.nr; keep.value = false; }
    return [step(3, 'Zustimmen'), ...questionParts(s, keep, answer)];
  };

  const remove = (title, text, path) => confirmDialog({ title, text, confirm: 'Entfernen', busy: 'Wird entfernt', danger: true, onConfirm: () => act(() => api.delete(path, { signal })) });
  const personRow = (p, last) => h('div', { class: 'device-lost' },
    h('p', null, h('strong', null, p.name), p.rolle === 'gast' && ' (darf nur ansehen)'),
    p.neu && notice({ kind: 'info', title: `${p.name} ist neu`, text: `Kam über eine Einladung dazu, ohne Frage hier zu Hause. Kennst du ${p.name} nicht, entferne den Zugang.`, actions: button({ label: 'Kenne ich', small: true, busy: 'Einen Moment', onClick: () => act(() => api.post(`${PATH}/personen/${p.person}/gesehen`, {}, { signal })) }) }),
    p.wunsch && notice({ kind: 'info', title: `${p.name} soll mehr dürfen`, text: MEHR[p.wunsch] || '', actions: buttonRow(...[true, false].map((ja) => button({ label: ja ? 'Erlauben' : 'Ablehnen', small: true, busy: 'Einen Moment', onClick: () => act(() => api.post(`${PATH}/personen/${p.person}/rolle`, { rolle: p.wunsch, ja }, { signal })) }))) }),
    p.geraete.map((g) => h('div', { class: 'device-codezeile' }, h('p', null, g.geraet),
      button({ label: 'Gerät abmelden', small: true, onClick: () => { remove(`${g.geraet} abmelden?`, `Auf diesem Gerät kommt ${p.name} von unterwegs nicht mehr an den Rahmen. Mit einem neuen Link geht es wieder.`, `${PATH}/geraete/${g.id}`); } }))),
    !p.geraete.length && h('p', { class: 'feld__hinweis' }, 'Gerade ist kein Gerät verbunden.'),
    buttonRow(button({ label: `${p.name} entfernen`, small: true, icon: 'trash-2', onClick: () => { remove(`${p.name} entfernen?`,
      `${p.name} kommt von unterwegs nicht mehr an diesen Rahmen, mit keinem Gerät.${last ? ' Danach ist der Zugang von unterwegs aus.' : ''} Kennt ${p.name} das Passwort des Rahmens, geht es zu Hause weiter. Ändere es dann unter „Passwort“.`, `${PATH}/personen/${p.person}`); } })));

  const stateNotice = (s) => {
    const again = button({ label: 'Erneut versuchen', small: true, busy: 'Einen Moment', onClick: () => patch({ an: true }) });
    if (!s.an) return notice({ kind: 'info', title: 'Ausgeschaltet', text: 'Von unterwegs kommt gerade niemand an den Rahmen.' });
    if (s.zustand === 'connected') return notice({ kind: 'success', title: 'Von unterwegs erreichbar', text: `Öffne unterwegs https://${s.server} im Browser.` });
    if (s.zustand === 'waiting') return notice({ kind: 'info', title: 'Gerade nicht verbunden', text: `${s.text} Der Rahmen versucht es von selbst wieder.`, actions: again });
    if (s.zustand === 'refused') return notice({ kind: 'warning', title: 'Von unterwegs gerade nicht möglich', text: s.text, actions: again });
    if (s.zustand === 'falsch') return notice({ kind: 'warning', title: 'Nicht verbunden, zu deiner Sicherheit', text: s.text, actions: again });
    if (s.zustand === 'unbekannt') return notice({ kind: 'warning', title: 'Einmal neu einrichten', text: s.text, actions: button({ label: 'Neu einrichten', small: true, busy: 'Einen Moment', onClick: () => setUp(true) }) });
    return spinner('Wird verbunden');
  };

  const keepRow = (s) => {
    const field = switchField({ ...KEEP, value: s.sichern.an, onChange: async (an) => {
      try { await patch({ sichern: an }); } catch (error) { if (!isAborted(error)) { field.value = !an; field.setError(errorText(error)); } }
    } });
    return h('div', null, field, s.sichern.an && h('p', { class: 'feld__hinweis' }, s.sichern.gemeldet ? `Zuletzt gemeldet am ${date(s.sichern.gemeldet * 1000)}.` : 'Noch nichts gemeldet.'));
  };
  const diagnoseRow = (s) => {
    const { bis, geholt } = s.diagnose;
    const field = switchField({ ...DIAGNOSE, value: !!bis, onChange: async (an) => {
      try { await patch({ diagnose: an }); } catch (error) { if (!isAborted(error)) { field.value = !an; field.setError(errorText(error)); } }
    } });
    return h('div', { class: 'stapel' },
      h('div', null, field,
        bis && h('p', { class: 'feld__hinweis' }, `Erlaubt bis ${dayTime(bis * 1000)}. Danach geht es von selbst aus.`),
        h('p', { class: 'feld__hinweis' }, geholt ? `Zuletzt abgerufen: ${dayTime(geholt * 1000)}.` : 'Noch nie abgerufen.')),
      sent);
  };
  /** Bleibt offen, wenn sich darin etwas ändert. */
  const more = (s, children) => {
    const el = disclosure({ title: 'Einzelheiten', summary: s.server, children });
    el.open = details;
    el.addEventListener('toggle', () => { if (el.isConnected) details = el.open; });
    return el;
  };

  const people = (s) => [
    stateNotice(s),
    h('div', { class: 'device-rahmen' }, h('h3', { class: 'device-schritt' }, 'Wer Zugang hat'), s.personen.map((p) => personRow(p, s.personen.length === 1))),
    buttonRow(
      s.an && s.zustand !== 'unbekannt' && button({ label: 'Person oder Handy hinzufügen', busy: 'Einen Moment', onClick: () => setUp() }),
      s.an ? button({ label: 'Ausschalten', icon: 'power', busy: 'Einen Moment', onClick: () => patch({ an: false }) })
        : button({ label: 'Einschalten', kind: 'main', busy: 'Einen Moment', onClick: () => patch({ an: true }) })),
    more(s, h('div', { class: 'stapel' },
      h('p', { class: 'feld__hinweis' }, WARNING),
      s.an && s.sichern && keepRow(s),
      s.an && s.diagnose && diagnoseRow(s),
      s.merkmal && h('p', null, `Kennzeichen des Servers: ${s.merkmal}`),
      h('p', null, 'Kommt niemand mehr ins Konto? Dann entferne alle und fange neu an.'),
      buttonRow(button({ label: 'Alle entfernen und neu verbinden', busy: 'Einen Moment', onClick: () => setUp(true) }))))];

  const view = (s) => {
    if (!s.password_set) return [
      h('p', null, 'Sieh und ändere den Rahmen auch, wenn du nicht zu Hause bist.'),
      notice({ kind: 'info', title: 'Zuerst ein Passwort festlegen', text: 'Ohne Passwort könnte jeder in deinem WLAN den Zugang freigeben.', actions: button({ label: 'Zum Passwort', small: true, href: '#geraet/passwort' }) })];
    if (s.frage) return question(s);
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
    wait = s.frage || s.link ? 2000 : s.an ? EVERY[s.zustand] || 0 : 0;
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
    try {
      const s = await api.get(PATH, { signal });
      if (mine !== turn) return;
      apply(s);
    } catch (error) {
      if (isAborted(error) || signal.aborted || mine !== turn) return;
      if (!shown) {
        wait = 0;
        fill(root, error.status === 404 ? notice({ kind: 'info', text: 'Dieser Rahmen kann das noch nicht.' }) : problem(error, { retry: refresh }));
        return;
      }
      wait = EVERY.waiting;
    }
    plan();
  }
  root.start = () => {
    // Bei jedem Öffnen gleich nachsehen, auch im ausgeschalteten Zustand.
    if (!shown) fill(root, spinner('Wird geprüft'));
    refresh();
  };
  return root;
}
