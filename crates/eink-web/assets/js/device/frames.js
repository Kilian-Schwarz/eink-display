// "Zweiter Rahmen": finden, mit dem Code vom anderen Display verbinden, Stand zeigen, trennen.
// Fragt nur im Takt, solange etwas läuft (Code, Übernehmen, Übertragen) und die Seite sichtbar ist.
import { h, fill, icon } from '../core/dom.js';
import { api, errorText, isAborted, reach, url } from '../core/api.js';
import { choiceField, form, textField } from '../core/fields.js';
import { button, buttonRow, card, confirmDialog, notice, problem, progress, row, section, spinner } from '../core/ui.js';
import { dayTime, plural, time } from '../core/format.js';
import { PANELS } from './text.js';

const MOST = 4; // mehr Partner nimmt ein Rahmen nicht an
const q = (name) => `„${name}“`;
const kindOf = (panel) => PANELS[panel.model]?.name || (panel.mode === 'color6' ? 'Farbe' : 'Schwarz-Weiß');
const amount = (a) => `${a.pages ? plural(a.pages, 'Seite', 'Seiten') : 'Keine Seiten'}, ${a.photos ? plural(a.photos, 'Foto', 'Fotos') : 'keine Fotos'}`;
const both = (peers) => (peers.length > 1 ? 'alle Rahmen' : 'beide Rahmen');

/** Stand der Verbindungen; null, wenn dieser Rahmen das noch nicht kann. */
export const loadFrames = (signal) => api.get('/api/frames', { signal }).catch((error) => {
  if (error.status === 404) return null;
  if (['server', 'rejected', 'invalid'].includes(error.kind)) return { error };
  throw error;
});

/** Adresse aus dem Netz: nur als Link, wenn sie wie Name oder Zahl mit Anschluss aussieht. */
const homepage = (addr) => (/^[\w.-]+(:\d+)?$|^\[[\da-f:]+\](:\d+)?$/i.test(addr) ? `http://${addr.replace(/:80$/, '')}/` : null);

/** Bild zum Abschauen: Rahmen mit zwei Gruppen zu vier Ziffern. */
const codePicture = () => h('div', { class: 'device-code', aria: { hidden: 'true' } }, h('span', null, '••••'), h('span', null, '••••'));

/**
 * Der ganze Abschnitt. first: Antwort von loadFrames.
 * onPeers(text) bekommt "beide Rahmen", "alle Rahmen" oder null; onJoined() läuft, wenn gerade ein Rahmen dazukam.
 */
export function framesSection({ first, signal, onPeers, onJoined }) {
  let state = first;
  let view = { step: 'home' };
  let shown = '';
  let bar;
  let timer;
  let acting = 0;
  let turn = 0;
  let asked = 0;
  let searching;
  let until = 0; // bis dahin darf sich ein anderer Rahmen verbinden
  let clock;
  let left;
  const told = h('div', { class: 'stapel' });
  const area = h('div', { class: 'stapel' });
  const root = section({ title: 'Zweiter Rahmen', children: h('div', { class: 'stapel device-rahmen' }, told, area) });

  const say = (message) => { fill(told, message && notice(message)); if (message) told.scrollIntoView({ block: 'nearest' }); };
  const sayError = (error) => { if (!isAborted(error)) say({ kind: 'error', text: errorText(error) }); };
  const title = (text) => h('h3', { class: 'device-schritt', tabindex: '-1' }, text);
  const show = (step, more) => { view = { step, ...more }; draw(); };
  const go = (step, more) => { say(); show(step, more); focusTitle(); };
  // Ohne Überschrift (Übersicht) bekommt der erste Knopf den Fokus.
  const focusTitle = () => (area.querySelector('.device-schritt') || area.querySelector('button, a'))?.focus({ preventScroll: false });

  /** Führt etwas aus, solange pausiert das Nachfragen. Danach gilt der Stand vom Rahmen. */
  async function act(work) {
    acting++; turn++;
    clearTimeout(timer);
    try { return await work(); } finally { acting--; schedule(); }
  }
  const setPairing = (pairing) => { view = { step: 'home' }; state = { ...state, pairing }; draw(); focusTitle(); };

  async function refresh(ask = false) {
    clearTimeout(timer);
    const mine = ++turn;
    if (ask) asked = Date.now();
    try {
      const next = await api.get(`/api/frames${ask ? '?ask=1' : ''}`, { signal });
      if (mine === turn && !acting) accept(next);
    } catch (error) {
      if (isAborted(error) || signal.aborted) return;
      if (state.error) { state = { error }; shown = ''; draw(); }
    } finally { schedule(); }
  }

  /** Übernimmt einen Stand und erklärt, was seit dem letzten geschehen ist. */
  function accept(next) {
    const before = state.pairing;
    const fresh = state.peers && next.peers.find((p) => !state.peers.some((o) => o.card.id === p.card.id));
    state = next;
    setAllowed(next.allowed_s);
    if (before && !next.pairing && view.step === 'home') {
      if (fresh) {
        say({ kind: 'success', title: `${q(fresh.card.name)} ist verbunden`, text: `Ab jetzt zeigen ${both(next.peers)} dasselbe. Einstellen kannst du sie an jedem davon.` });
        onJoined?.();
      } else if (before.step === 'waiting') say({ kind: 'info', text: 'Der Code gilt nicht mehr. Bitte beginne noch einmal von vorn.' });
      else if (before.step !== 'failed') say({ kind: 'info', text: 'Das Verbinden wurde beendet. An den Inhalten hat sich nichts geändert.' });
    }
    draw();
  }

  // --- Verbinden erlauben ---

  const remaining = () => Math.max(0, Math.ceil((until - Date.now()) / 1000));
  const setAllowed = (s = 0) => { until = Date.now() + s * 1000; clearInterval(clock); if (s) clock = setInterval(tick, 1000); };
  function tick() {
    const s = remaining();
    if (left) left.textContent = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
    if (!s) { clearInterval(clock); state = { ...state, allowed_s: 0 }; draw(); schedule(); }
  }
  const allow = async (on) => {
    try {
      const { allowed_s } = await act(() => (on ? api.post('/api/frames/allow', undefined, { signal }) : api.delete('/api/frames/allow', { signal })));
      say();
      state = { ...state, allowed_s };
      setAllowed(allowed_s);
      draw(); schedule();
    } catch (error) { sayError(error); }
  };
  function allowCard() {
    const open = remaining() > 0;
    const b = open
      ? button({ label: 'Nicht mehr erlauben', busy: 'Einen Moment', onClick: () => allow(false) })
      : button({ label: 'Verbinden erlauben', busy: 'Einen Moment', onClick: () => allow(true) });
    b.dataset.fokus = 'erlauben';
    left = open ? h('strong', { class: 'device-restzeit' }) : null;
    const text = open
      ? h('p', null, 'Noch ', left, ' Minuten kann sich ein anderer Rahmen mit diesem verbinden. Starte es jetzt dort.')
      : h('p', null, 'Startest du das Verbinden am anderen Rahmen, erlaube es zuerst hier.');
    const c = card(text, buttonRow(b));
    if (open) tick();
    return c;
  }

  function schedule() {
    clearTimeout(timer);
    if (signal.aborted || acting || state.error) return;
    const step = state.pairing?.step;
    const busy = state.peers.some((p) => p.state === 'transferring');
    const open = !step && remaining() > 0;
    const wait = open ? 5000 : step === 'joining' ? 2000 : step === 'waiting' ? 5000 : step === 'choose' ? 15000 : busy ? 4000 : 0;
    if (wait) timer = setTimeout(() => { if (!document.hidden) refresh(); }, wait);
  }
  const back = () => { if (!document.hidden && !acting && !state.error && (state.pairing || remaining() > 0 || (state.peers.length && Date.now() - asked > 30000))) refresh(!state.pairing && !remaining()); };
  document.addEventListener('visibilitychange', back);
  signal.addEventListener('abort', () => { clearTimeout(timer); clearInterval(clock); searching?.abort(); document.removeEventListener('visibilitychange', back); });

  // --- Verbinden ---

  async function search() {
    go('searching');
    const stop = searching = new AbortController();
    try {
      const { found } = await act(() => api.post('/api/frames/search', undefined, { signal: stop.signal, timeout: 60000 }));
      if (!stop.signal.aborted) go('found', { found });
    } catch (error) {
      if (stop.signal.aborted || signal.aborted) return;
      show('home');
      sayError(error);
    }
  }

  /** from: Schritt, zu dem ein Fehler zurückführt. */
  async function connect(addr, name, from) {
    go('opening', { name });
    try {
      setPairing(await act(() => api.post('/api/frames/pair', { addr }, { signal, timeout: 60000 })));
    } catch (error) {
      if (isAborted(error)) return;
      if (from.step === 'address') { show('address', { value: from.value, error: errorText(error) }); area.querySelector('input').focus(); } else { show(from.step, from); sayError(error); focusTitle(); }
      if (error.uncertain) refresh();
    }
  }

  const cancel = async (then) => {
    const { step } = state.pairing;
    try { await act(() => api.delete('/api/frames/pair', { signal, timeout: 60000 })); } catch (error) { if (!isAborted(error)) { await refresh(); sayError(error); } return; }
    state = { ...state, pairing: null };
    show('home');
    // Vielleicht war gerade alles fertig: dann steht der Rahmen jetzt in der Liste.
    await refresh();
    if (then) return then();
    if (step !== 'failed') say({ kind: 'info', text: 'Das Verbinden ist abgebrochen. An den Inhalten hat sich nichts geändert.' }); else say();
    focusTitle();
  };
  const stop = () => button({ label: 'Abbrechen', busy: 'Wird abgebrochen', onClick: () => cancel() });

  function searchingStep() {
    return card(title('Rahmen suchen'), spinner('Sucht in deinem WLAN. Das dauert ein paar Sekunden.'),
      buttonRow(button({ label: 'Abbrechen', onClick: () => { searching.abort(); go('home'); } })));
  }

  function foundStep({ found }) {
    const ways = buttonRow(
      button({ label: 'Nochmal suchen', icon: 'refresh-cw', onClick: () => { search(); } }),
      button({ label: 'Rahmen ist woanders', icon: 'map-pin', onClick: () => go('address') }),
      button({ label: 'Abbrechen', kind: 'quiet', onClick: () => go('home') }));
    if (!found.length) return card(title('Kein anderer Rahmen gefunden'), h('p', null, 'Sind beide Rahmen eingeschaltet, eingerichtet und im selben WLAN? Oft klappt es beim zweiten Versuch.'), ways);
    const twice = (c) => found.filter((o) => o.name === c.name).length > 1 || c.name === state.me.name;
    return card(title('Welcher Rahmen soll dasselbe zeigen?'),
      h('div', { class: 'zeilenliste' }, found.map((c) => row({
        icon: 'frame', title: c.name,
        text: [kindOf(c.panel), twice(c) && c.addr.replace(/:80$/, ''), c.paired && 'schon verbunden'].filter(Boolean).join(', '),
        onClick: c.paired ? undefined : () => { connect(c.addr, c.name, view); },
      }))), ways);
  }

  function addressStep({ value = '', error }) {
    const field = textField({ label: 'Adresse des anderen Rahmens', value, inputmode: 'url', spellcheck: 'false', hint: 'Sie steht oben im Browser, wenn du den anderen Rahmen öffnest. Zum Beispiel kueche.local' });
    field.input.setAttribute('autocapitalize', 'none');
    if (error) field.setError(error);
    return card(title('Rahmen an einem anderen Ort'),
      h('p', null, 'Hängt der andere Rahmen in einem anderen WLAN, richte zuerst an beiden den Zugang von unterwegs ein. Nimm dann die Adresse, die dort steht. ', h('a', { href: '#geraet/unterwegs' }, 'Über ein VPN verbinden')),
      form({
        fields: [field], submit: 'Rahmen verbinden',
        check: () => [!field.value.trim() && [field, 'Bitte gib die Adresse ein.']],
        onSubmit: () => { const addr = field.value.trim().replace(/^https?:\/\//i, '').replace(/[/#?].*$/, ''); connect(addr, addr, { step: 'address', value: field.value }); },
        footer: button({ label: 'Abbrechen', kind: 'quiet', onClick: () => go('home') }),
      }));
  }

  function openingStep({ name }) {
    return card(title(`${q(name)} wird gefragt`), spinner('Einen Moment.'));
  }

  function waitingStep(p) {
    const takes = p.takes_s < 90 ? `etwa ${plural(Math.max(5, p.takes_s), 'Sekunde', 'Sekunden')}` : `etwa ${plural(Math.round(p.takes_s / 60), 'Minute', 'Minuten')}`;
    const field = textField({ label: 'Code', inputmode: 'numeric', width: 'mittel', hint: `8 Ziffern, gültig bis ${time(p.until)} Uhr`, onChange: () => {
      // Wie auf dem Display in zwei Vierergruppen, solange am Ende getippt wird.
      const el = field.input;
      const digits = el.value.replace(/\D/g, '').slice(0, 8);
      if (el.selectionStart === el.value.length) el.value = digits.length > 4 ? `${digits.slice(0, 4)} ${digits.slice(4)}` : digits;
    } });
    field.classList.add('device-codefeld');
    const wanted = () => field.value.replace(/\D/g, '');
    return card(title(`Schau auf das Display von ${q(p.name)}`),
      h('div', { class: 'device-codezeile' }, codePicture(), h('p', null, `Dort erscheint ein Code mit 8 Ziffern. Das dauert ${takes}. Gib ihn hier ein.`)),
      form({
        fields: [field], submit: 'Rahmen verbinden', busy: 'Code wird geprüft',
        check: () => [wanted().length !== 8 && [field, wanted() ? `Der Code hat 8 Ziffern, hier stehen ${wanted().length}.` : 'Bitte gib den Code vom Display ein.']],
        onSubmit: async () => {
          try {
            // Der Rahmen rechnet dafür bis zu einer halben Minute.
            setPairing(await act(() => api.post('/api/frames/pair/code', { code: wanted() }, { signal, timeout: 120000 })));
          } catch (error) {
            if (!state.pairing) return; // inzwischen abgebrochen
            const left = error.data?.left;
            if (error.code === 'wrong_code' && left > 0) { field.setError(`${errorText(error)} ${left === 1 ? 'Du hast noch einen Versuch.' : `Du hast noch ${left} Versuche.`}`); field.input.focus(); field.input.select(); return; }
            if (!['wrong_code', 'expired', 'not_trusted'].includes(error.code)) throw error;
            state = { ...state, pairing: null };
            show('home');
            sayError(error);
            focusTitle();
          }
        },
        footer: stop(),
      }),
      h('p', { class: 'feld__hinweis' }, 'Erscheint kein Code, brich ab und versuche es noch einmal.'));
  }

  function chooseStep({ mine, theirs, name }) {
    const size = (a) => a.pages + a.photos;
    const me = state.me.name;
    const effect = h('p', { role: 'status' });
    const explain = (keep) => {
      const loser = keep === 'mine' ? name : me;
      const where = keep === 'mine' ? `Auf ${q(name)}` : `Auf diesem Rahmen (${q(me)})`;
      effect.textContent = `${where} werden Seiten, Alben, Plan und Ruhezeit ersetzt. Die Fotos bleiben: Sie liegen danach auf beiden Rahmen im Album ${q(`Von ${loser}`)}.`;
    };
    const keep = choiceField({
      label: 'Welche Inhalte sollen auf beiden gelten?', layout: 'liste', value: !theirs ? null : size(theirs) > size(mine) ? 'theirs' : 'mine', onChange: explain,
      options: [
        { value: 'mine', label: `Die von diesem Rahmen (${q(me)})`, text: amount(mine) },
        { value: 'theirs', label: `Die vom anderen Rahmen (${q(name)})`, text: theirs ? amount(theirs) : 'Wie viele Seiten und Fotos dort sind, ist gerade nicht bekannt.' },
      ],
    });
    if (keep.value) explain(keep.value);
    return card(title('Der Code stimmt'), keep, effect,
      buttonRow(button({ label: 'Auf beide übernehmen', kind: 'main', busy: 'Einen Moment', onClick: async () => { if (!keep.value) { keep.setError('Bitte wähle, welche Inhalte gelten sollen.'); keep.input.focus(); return; } setPairing(await act(() => api.post('/api/frames/pair/keep', { keep: keep.value }, { signal, timeout: 60000 }))); } }), stop()));
  }

  function joiningStep({ total }) {
    bar = total ? progress({ label: 'Übertragen' }) : null;
    return card(title('Die Inhalte werden übertragen'), bar || spinner('Wird vorbereitet'),
      h('p', null, 'Lass beide Rahmen am Strom. Du kannst diese Seite verlassen. Bis alles da ist, bleibt das bisherige Bild stehen.'), buttonRow(stop()));
  }

  function failedStep({ message }) {
    return card(title('Das Verbinden hat nicht geklappt'), notice({ kind: 'error', text: message }),
      buttonRow(button({ label: 'Nochmal verbinden', icon: 'refresh-cw', busy: 'Einen Moment', onClick: () => cancel(() => { search(); }) }), button({ label: 'Schließen', kind: 'quiet', busy: 'Einen Moment', onClick: () => cancel() })));
  }

  // --- Verbundene Rahmen ---

  async function unpair({ card: c, state: link }, gone) {
    const yes = await confirmDialog({
      title: gone ? `${q(c.name)} entfernen?` : `${q(c.name)} trennen?`,
      text: `Beide Rahmen behalten alle Seiten, Fotos und Einstellungen. Kennst du den Rahmen nicht, lösche danach auch das Token in Home Assistant. Was du danach änderst, gilt nur noch an dem Rahmen, an dem du es änderst.${link === 'unreachable' ? ` ${q(c.name)} ist gerade nicht erreichbar und merkt es erst später.` : ''}`,
      confirm: gone ? 'Rahmen entfernen' : 'Rahmen trennen', busy: 'Einen Moment',
      onConfirm: () => act(() => api.delete(url`/api/frames/${c.id}`, { signal, timeout: 60000 })),
    });
    if (yes) {
      await refresh();
      say({ kind: 'success', text: `${q(c.name)} ist getrennt. Beide Rahmen behalten alle Inhalte.` });
      focusTitle();
    } else draw();
  }

  function standOf(p) {
    const name = q(p.card.name);
    const last = p.last_ok ? `Zuletzt verbunden ${dayTime(p.last_ok)}.` : '';
    const waits = p.waiting ? ` ${p.waiting === 1 ? 'Eine Änderung wartet und kommt' : `${plural(p.waiting, 'Änderung', 'Änderungen')} warten und kommen`} an, sobald die Verbindung steht.` : '';
    if (p.state?.needs_update) {
      const mine = p.state.needs_update.who === state.me.id;
      return { kind: 'warning', symbol: 'triangle-alert', title: mine ? 'Dieser Rahmen braucht ein Update' : `${name} braucht ein Update`, text: `Bis dahin läuft jeder Rahmen für sich weiter.${p.waiting ? ` ${p.waiting === 1 ? 'Eine Änderung wartet' : `${plural(p.waiting, 'Änderung', 'Änderungen')} warten`} so lange.` : ''}`,
        action: mine ? button({ label: 'Zum Update', icon: 'download', href: '#geraet/update' }) : null };
    }
    return {
      same: () => ({ kind: 'success', symbol: 'circle-check', title: 'Zeigt dasselbe', text: `${p.showing ? `Dort zu sehen: ${p.showing}. ` : ''}${last}` }),
      transferring: () => ({ kind: 'info', symbol: 'refresh-cw', title: p.total ? `Überträgt ${p.done} von ${plural(p.total, 'Foto', 'Fotos')}` : 'Wird gerade abgeglichen', text: p.total ? '' : last, bar: p.total > 0 }),
      unreachable: () => ({ kind: 'warning', symbol: 'wifi-off', title: 'Gerade nicht erreichbar', text: `${last || 'Es gab noch keine Verbindung.'} Beide Rahmen laufen weiter.${waits} Prüfe, ob ${name} Strom und WLAN hat.`,
        action: button({ label: 'Nochmal prüfen', icon: 'refresh-cw', busy: 'Wird geprüft', onClick: () => refresh(true) }) }),
      unknown: () => ({ kind: 'warning', symbol: 'triangle-alert', title: `${name} kennt diesen Rahmen nicht mehr`, text: 'Vielleicht wurde die Verbindung dort getrennt. Beide Rahmen haben noch alle Inhalte, gleichen sich aber nicht mehr ab.',
        action: button({ label: 'Neu verbinden', icon: 'refresh-cw', onClick: () => { connect(p.card.addr, p.card.name, { step: 'home' }); } }), gone: true }),
      low_space: () => ({ kind: 'warning', symbol: 'triangle-alert', title: 'Zu wenig Platz für weitere Fotos', text: 'Auf einem der Rahmen ist die Speicherkarte fast voll. Lösche Fotos oder leere den Papierkorb, dann geht es von selbst weiter.',
        action: button({ label: 'Zum Speicher', icon: 'layers', href: '#geraet/speicher' }) }),
    }[p.state]?.() || { kind: 'info', symbol: 'info', title: 'Stand unbekannt', text: last };
  }

  function peerCard(p) {
    const s = standOf(p);
    // Die Adresse gilt nur im Heimnetz; verbinden und trennen geht auch nur dort.
    const href = !reach.away && homepage(p.card.addr);
    const open = href && button({ label: 'Öffnen', icon: 'monitor', href });
    if (open) { open.target = '_blank'; open.rel = 'noopener noreferrer'; open.setAttribute('aria-label', `${p.card.name} öffnen, in neuem Fenster`); }
    const off = button({ label: s.gone ? 'Entfernen' : 'Trennen', kind: 'quiet', onClick: () => { unpair(p, s.gone); } });
    off.setAttribute('aria-label', `${p.card.name} ${s.gone ? 'entfernen' : 'trennen'}`);
    const actions = buttonRow(reach.away && s.gone ? null : s.action, open, !reach.away && off);
    [...actions.children].forEach((b, i) => { b.dataset.fokus = `${p.card.id}-${i}`; });
    return card(
      h('div', null, h('h3', { class: 'device-rahmen__name' }, p.card.name), h('p', { class: 'feld__hinweis' }, kindOf(p.card.panel))),
      h('div', { class: `device-stand device-stand--${s.kind}` }, icon(s.symbol, { size: 22 }), h('div', null, h('strong', null, s.title), s.text && h('p', null, s.text),
        s.bar && h('progress', { class: 'device-balken', max: p.total, value: p.done, aria: { label: s.title } }))),
      actions);
  }

  function lostCard(list) {
    const settle = (l, mine) => async () => {
      let failed;
      try { await act(() => (mine ? api.post(url`/api/frames/lost/${l.id}/restore`, undefined, { signal, timeout: 30000 }) : api.delete(url`/api/frames/lost/${l.id}`, { signal }))); } catch (error) { failed = error; }
      await refresh();
      if (failed) sayError(failed); else say(mine ? { kind: 'success', text: `Die Fassung von diesem Rahmen gilt jetzt überall: ${l.label}.` } : null);
      focusTitle();
    };
    return card(title('Zugleich an zwei Rahmen geändert'), h('div', { class: 'zeilenliste' }, list.map((l) => {
      const many = /^Die (Einstellungen|Ordner)\b/.test(l.label);
      const by = l.won_by === 'einem anderen Rahmen' ? l.won_by : q(l.won_by);
      const buttons = [button({ label: 'Meine Fassung nehmen', small: true, busy: 'Einen Moment', onClick: settle(l, true) }), button({ label: 'Erledigt', kind: 'quiet', small: true, busy: 'Einen Moment', onClick: settle(l, false) })];
      buttons.forEach((b, i) => { b.dataset.fokus = `lost-${l.id}-${i}`; b.setAttribute('aria-describedby', `device-lost-${l.id}`); });
      return h('div', { class: 'device-lost' },
        h('p', { id: `device-lost-${l.id}` }, h('strong', null, `${l.label} ${many ? 'wurden' : 'wurde'} auch an ${by} geändert.`), ` Es gilt die Fassung von dort, seit ${dayTime(l.at)}. Deine Fassung von diesem Rahmen ist noch da.`),
        buttonRow(buttons));
    })));
  }

  function homeStep() {
    const { peers, lost } = state;
    const add = (label) => { if (reach.away) return null; const b = button({ label, icon: 'plus', onClick: () => { search(); } }); b.dataset.fokus = 'neu'; return buttonRow(b); };
    if (!peers.length) return [lost.length > 0 && lostCard(lost), card(
      h('p', null, 'Zwei Rahmen können immer dasselbe zeigen. Du stellst sie dann an einem von beiden ein, der andere macht mit. Einer in Schwarz-Weiß und einer in Farbe geht auch.'),
      add('Weiteren Rahmen verbinden')), !reach.away && allowCard()];
    return [
      lost.length > 0 && lostCard(lost),
      peers.map(peerCard),
      h('p', { class: 'feld__hinweis' }, `Seiten, Fotos, Plan, Ruhezeit und Ort gelten für ${both(peers)}. Name, WLAN, Passwort und Display stellst du an jedem einzeln ein.`),
      peers.length < MOST && add('Weiteren Rahmen verbinden'),
      peers.length < MOST && !reach.away && allowCard()];
  }

  const STEPS = { searching: searchingStep, found: foundStep, address: addressStep, opening: openingStep, waiting: waitingStep, choose: chooseStep, joining: joiningStep, failed: failedStep };

  function draw() {
    if (state.error) { fill(area, problem(state.error, { title: 'Der Stand lässt sich gerade nicht laden', retry: () => refresh() })); return; }
    onPeers?.(state.peers.length ? both(state.peers) : null, state);
    // Eigene Schritte gehen vor; danach zählt, was der Rahmen vom Verbinden weiß.
    // Unterwegs gibt es die Schritte zum Verbinden nicht.
    const now = view.step === 'home' && state.pairing && !reach.away ? state.pairing : view;
    const { step } = now;
    const key = JSON.stringify(step === 'home' ? [state.peers, state.lost, remaining() > 0] : step === 'joining' ? [step, now.total > 0] : now);
    if (key !== shown && !document.querySelector('dialog[open]')) {
      const active = area.contains(document.activeElement) && document.activeElement;
      const spot = active && active.dataset.fokus;
      shown = key;
      fill(area, step === 'home' ? homeStep() : STEPS[step](now));
      if (active) (area.querySelector(`[data-fokus="${CSS.escape(spot || '-')}"]`) || area.querySelector('.device-schritt') || area.querySelector('button, a'))?.focus({ preventScroll: true });
    }
    if (step === 'joining' && bar && now.total) bar.set(now.done, now.total);
  }

  if (!state.error) setAllowed(state.allowed_s);
  draw();
  schedule();
  if (state.peers?.length && !state.pairing) refresh(true);
  return root;
}
