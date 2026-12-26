// "Von unterwegs über die Zentrale": einschalten, Zustand, Kennung, Adresse.
// Fragt den Rahmen erst, wenn der Abschnitt offen ist.
import { h, fill } from '../core/dom.js';
import { api, ApiError, errorText, isAborted } from '../core/api.js';
import { form, textField } from '../core/fields.js';
import { button, buttonRow, confirmDialog, copyRow, notice, problem, spinner } from '../core/ui.js';

const PATH = '/api/zentrale';
/** Abstand der Nachfragen je Zustand; 'off' fragt nicht. */
const EVERY = { connecting: 3000, waiting: 10000, connected: 30000, refused: 30000 };
const WARNING = 'Wer die Zentrale betreibt und Cloudflare können technisch mitlesen, was du unterwegs ansiehst und eingibst, auch Fotos und das Passwort des Rahmens. Gespeichert wird davon nichts. Zu Hause ändert sich nichts.';
const SUMMARY = { connected: 'Verbunden', connecting: 'Verbindet sich', waiting: 'Noch nicht verbunden', refused: 'Von der Zentrale abgelehnt' };

const pause = (ms) => new Promise((done) => { setTimeout(done, ms); });

/** Von unterwegs geht nur Ausschalten. away({ title, text }) ersetzt danach die ganze Seite. */
export function awayBody({ away }) {
  const turnOff = async () => {
    await api.post(`${PATH}/off`);
    // Der Rahmen trennt kurz nach der Antwort. Meldet er sich dann noch, ist der Zugang noch an.
    await pause(4000);
    const still = await api.get(PATH, { timeout: 5000, session: false }).catch(() => null);
    if (still?.an) throw new ApiError('server', 'Der Zugang ist noch an. Versuche es noch einmal.');
    away({ title: 'Der Zugang von unterwegs ist aus', text: 'Du erreichst den Rahmen jetzt nur noch zu Hause. Dort schaltest du den Zugang unter „Gerät“ wieder ein.' });
  };
  return [
    h('p', null, 'Du bist gerade über die Zentrale verbunden. Zu Hause ändert sich durch das Ausschalten nichts.'),
    buttonRow(button({ label: 'Zugang ausschalten', icon: 'power', onClick: () => { confirmDialog({
      title: 'Zugang von unterwegs ausschalten?', text: 'Danach erreichst du den Rahmen nur noch zu Hause. Auch einschalten kannst du den Zugang nur dort.',
      confirm: 'Ausschalten', busy: 'Wird ausgeschaltet', danger: true, onConfirm: turnOff,
    }); } }))];
}

/** Der ganze Abschnitt. summary(text) ändert die Zeile unter der Überschrift. */
export function zentraleBody({ signal, summary }) {
  const root = h('div', { class: 'stapel' });
  let timer;
  let shown = '';
  let asked = 0;
  let wait = 0;
  let turn = 0;
  let typed = false;
  signal.addEventListener('abort', () => clearTimeout(timer));

  // Ein Feld für alle Zeichnungen, damit Getipptes beim Nachfragen stehen bleibt.
  const server = textField({ label: 'Adresse der Zentrale', inputmode: 'url', spellcheck: false, hint: 'Du bekommst sie von der Person, die die Zentrale betreibt.', onChange: () => { typed = true; server.setError(null); } });
  server.input.setAttribute('autocapitalize', 'none');
  server.input.setAttribute('placeholder', 'geraete.rahmen.example');

  const patch = async (body) => {
    turn++;
    clearTimeout(timer);
    apply(await api.patch(PATH, body, { signal }));
    plan();
  };

  const turnOn = async () => {
    try {
      await patch({ an: true, server: server.value.trim() });
      typed = false;
    } catch (error) {
      if (error.code !== 'invalid') { plan(); throw error; }
      server.setError(errorText(error));
      server.input.focus();
    }
  };

  const retry = () => button({ label: 'Erneut versuchen', icon: 'refresh-cw', busy: 'Einen Moment', onClick: () => patch({ an: true }) });
  const turnOff = () => button({ label: 'Ausschalten', icon: 'power', busy: 'Einen Moment', onClick: () => patch({ an: false }) });

  const ident = (s) => h('div', { class: 'stapel' },
    s.kennung && copyRow('Kennung des Rahmens', s.kennung),
    h('p', { class: 'feld__hinweis' }, s.kennung
      ? 'Wer die Zentrale betreibt, muss diese Kennung dort eintragen. Vorher lehnt sie den Rahmen ab.'
      : 'Nach dem Einschalten steht hier die Kennung des Rahmens. Wer die Zentrale betreibt, muss sie dort eintragen.'));

  const stateNotice = (s) => {
    if (s.zustand === 'connected') return notice({ kind: 'success', title: 'Verbunden', text: 'Der Rahmen ist über die Zentrale erreichbar.' });
    if (s.zustand === 'waiting') return notice({ kind: 'warning', title: 'Noch nicht verbunden', text: `${s.text || 'Die Zentrale antwortet nicht.'} Der Rahmen versucht es von selbst wieder.` });
    if (s.zustand === 'refused') return notice({ kind: 'error', title: 'Die Zentrale hat abgelehnt', text: s.text || 'Prüfe, ob die Kennung dort eingetragen ist.' });
    return spinner('Der Rahmen verbindet sich.');
  };

  const address = (s) => {
    if (!s.adresse) return null;
    const href = `https://${s.adresse}`;
    return h('div', { class: 'feld' }, h('p', { class: 'feld__name' }, 'Adresse von unterwegs'), h('p', null, h('a', { href, target: '_blank', rel: 'noopener noreferrer' }, href)));
  };

  const view = (s) => {
    if (s.an) return [
      stateNotice(s),
      address(s),
      h('p', null, `Zentrale: ${s.server}`),
      ident(s),
      buttonRow((s.zustand === 'waiting' || s.zustand === 'refused') && retry(), turnOff())];
    const about = h('p', null, 'Damit öffnest du den Rahmen auch unterwegs im Browser, ohne VPN. Er baut dafür selbst eine Verbindung zu einer Zentrale auf.');
    if (!s.password_set) return [about, notice({ kind: 'warning', title: 'Zuerst ein Passwort festlegen', text: 'Ohne Passwort gibt es keinen Zugriff von unterwegs.', actions: button({ label: 'Zum Passwort', small: true, href: '#geraet/passwort' }) })];
    if (!typed) server.value = s.server || '';
    return [
      about,
      notice({ kind: 'info', text: WARNING }),
      form({
        fields: [server], submit: 'Einschalten', busy: 'Wird eingeschaltet',
        check: () => [!server.value.trim() && [server, 'Bitte gib die Adresse der Zentrale ein.']],
        onSubmit: turnOn,
      }),
      ident(s)];
  };

  function apply(s) {
    const now = JSON.stringify(s);
    // Nur bei echter Änderung neu zeichnen.
    if (now !== shown) {
      const spot = root.contains(document.activeElement) && document.activeElement;
      shown = now;
      fill(root, view(s));
      summary(s.an ? SUMMARY[s.zustand] || 'Eingeschaltet' : s.server ? 'Ausgeschaltet' : 'Im Browser öffnen, ohne VPN');
      // Der Fokus soll nach Ein- und Ausschalten im Abschnitt bleiben.
      if (spot) (spot.isConnected ? spot : root.closest('details')?.querySelector('summary'))?.focus({ preventScroll: true });
    }
    wait = s.an ? EVERY[s.zustand] || 0 : 0;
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
