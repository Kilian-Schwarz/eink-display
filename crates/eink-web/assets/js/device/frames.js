// "Weitere Rahmen": Gefundene erscheinen von selbst, antippen, Zahl vom anderen Display eingeben, fertig.
// Danach zeigt jeder Rahmen seins. "Beide dasselbe" und "Alles gleich" wählt man bewusst.
import { h, fill, icon } from '../core/dom.js';
import { api, errorText, isAborted, reach, url } from '../core/api.js';
import { can } from '../core/basis.js';
import { choiceField, form, switchField, textField } from '../core/fields.js';
import { button, buttonRow, card, confirmDialog, menu, notice, problem, progress, row, section, spinner } from '../core/ui.js';
import { dayTime } from '../core/format.js';
import { t, tn } from '../core/sprache.js';
import { refreshStatus } from '../core/status.js';
import { PANELS } from './text.js';

const MOST = 4; // mehr Partner nimmt ein Rahmen nicht an
const VALID = 10 * 60000; // so lange gilt die Zahl
const HOME = 'http://eink.local/designer#geraet/rahmen'; // unter diesem Namen antwortet zu Hause immer ein Rahmen
const q = (name) => t('“{name}”', { name });
const kindOf = (panel) => PANELS[panel.model]?.name || (panel.mode === 'color6' ? t('Color') : t('Black and white'));
const both = (peers) => (peers.length > 1 ? t('all frames') : t('both frames'));
const sharesAll = (p) => (p.mode || 'all') === 'all';
const ownPicture = (p) => p.apart || p.paused || p.ended;
const SWITCH = 'POST /api/frames/{id}/mirror';
// Warum der Vorgebende sein Bild gerade nicht weitergibt.
const KEPT = {
  wifi: t('Pages with a Wi-Fi password stay on their own frame.'),
  hidden: t('Hidden photos stay on their own frame.'),
  missing: t('A photo or font is missing for this picture.'),
  too_big: t('This picture is too big to pass on.'),
};

/** Antwort auf GET /api/frames; null, wenn der Rahmen das noch nicht kann; { error }, wenn er es gerade nicht sagen kann. */
export const loadFrames = (signal) => api.get('/api/frames', { signal }).catch((error) => {
  if (error.status === 404) return null;
  if (['server', 'rejected', 'invalid'].includes(error.kind)) return { error };
  throw error;
});

/** Adresse aus dem Netz: nur als Link, wenn sie wie Name oder Zahl mit Anschluss aussieht. */
const homepage = (addr) => (/^[\w.-]+(:\d+)?$|^\[[\da-f:]+\](:\d+)?$/i.test(addr || '') ? `http://${addr.replace(/:80$/, '')}/` : null);
const openFrame = (href) => { window.open(href, '_blank', 'noopener,noreferrer'); };

/**
 * Der ganze Abschnitt. first: Antwort von loadFrames.
 * onPeers(text) bekommt "beide Rahmen", "alle Rahmen" oder null; onJoined() läuft, wenn gerade ein Rahmen alles übernommen hat.
 */
export function framesSection({ first, signal, onPeers, onJoined }) {
  let state = first;
  let view = { step: 'home' };
  let near = null; // gefundene Rahmen; null: noch nicht gesucht
  let looking = false;
  let shown = '';
  let bar;
  let timer;
  let ticking;
  let settling = false;
  let acting = 0;
  let turn = 0;
  let asked = 0;
  const told = h('div', { class: 'stapel' });
  const area = h('div', { class: 'stapel' });
  const root = section({ title: t('More frames'), children: h('div', { class: 'stapel device-rahmen' }, told, area) });

  const say = (message) => { fill(told, message && notice(message)); if (message) told.scrollIntoView({ block: 'nearest' }); };
  const sayError = (error) => {
    if (isAborted(error)) return;
    say({ kind: 'error', text: errorText(error), actions: error.code === 'needs_update' && button({ label: t('Go to update'), href: '#geraet/update' }) });
  };
  const title = (text) => h('h3', { class: 'device-schritt', tabindex: '-1' }, text);
  const focusTitle = () => (area.querySelector('.device-schritt') || area.querySelector('button, a'))?.focus({ preventScroll: false });
  const show = (step, more) => { view = { step, ...more }; draw(); };
  const go = (step, more) => { say(); show(step, more); focusTitle(); };
  const quit = () => button({ label: t('Cancel'), kind: 'quiet', onClick: () => go('home') });

  /** Führt etwas aus, solange pausiert das Nachfragen. Danach gilt der Stand vom Rahmen. */
  async function act(work) {
    acting++; turn++;
    clearTimeout(timer);
    try { return await work(); } finally { acting--; schedule(); }
  }
  const setPairing = (pairing) => { picked = null; view = { step: 'home' }; state = { ...state, pairing }; draw(); (area.querySelector('.device-codefeld input') || area.querySelector('.device-schritt'))?.focus(); };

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
    if (before && !next.pairing && view.step === 'home') {
      if (before.step === 'waiting' && !fresh) say({ kind: 'info', text: t('The number is no longer valid. Please start again.') });
      if (before.step === 'joining' && next.peers.some(sharesAll)) onJoined?.();
    }
    draw();
  }

  function schedule() {
    clearTimeout(timer);
    if (signal.aborted || acting || state.error) return;
    const step = state.pairing?.step;
    const busy = state.peers.some((p) => p.state === 'transferring' || p.switching);
    const wait = step === 'joining' ? 2000 : step === 'waiting' ? 5000 : step === 'choose' ? 15000 : busy ? 4000 : 0;
    if (wait) timer = setTimeout(() => { if (!document.hidden) refresh(); }, wait);
  }
  const back = () => { if (!document.hidden && !acting && !state.error && (state.pairing || (state.peers.length && Date.now() - asked > 30000))) refresh(!state.pairing); };

  // --- Finden ---

  /** Einmal beim Öffnen und auf Wunsch, nie im Hintergrund. */
  async function look() {
    if (looking || reach.away || state.error || state.peers.length >= MOST) return;
    looking = true; draw();
    try { near = (await api.post('/api/frames/search', undefined, { signal, timeout: 60000 })).found; } catch (error) { near = []; if (!signal.aborted) sayError(error); }
    looking = false;
    if (!signal.aborted) draw();
  }

  function nearby() {
    const { peers } = state;
    if (peers.length >= MOST) return null;
    if (reach.away) return card(h('p', null, t('Connecting works at home, on the same Wi-Fi.')), buttonRow(button({ label: t('Open at home'), href: HOME })));
    const list = (near || []).filter((c) => !peers.some((p) => p.card.id === c.id && p.state !== 'unknown'));
    const again = button({ label: peers.length && !list.length ? t('Add another frame') : t('Search again'), icon: 'refresh-cw', onClick: () => { say(); look(); } });
    again.dataset.fokus = 'suchen';
    const other = button({ label: t('Not listed?'), kind: 'quiet', onClick: () => go('address') });
    if (looking || !near) return card(spinner(t('Looking for frames on your Wi-Fi')));
    if (!list.length) return peers.length ? buttonRow(again, other) : card(h('p', null, t('No other frame found. Is it switched on and on the same Wi-Fi?')), buttonRow(again, other));
    const twice = (c) => list.filter((o) => o.name === c.name).length > 1 || c.name === state.me.name;
    return card(title(t('Which frame do you want to connect?')),
      h('div', { class: 'zeilenliste' }, list.map((c) => row({ icon: 'frame', title: c.name, text: [kindOf(c.panel), twice(c) && c.addr.replace(/:80$/, '')].filter(Boolean).join(', '), onClick: () => { connect(c.addr, c.name); } }))),
      buttonRow(again, other));
  }

  function addressStep({ value = '', error }) {
    const field = textField({ label: t('Address of the other frame'), value, inputmode: 'url', spellcheck: 'false', hint: t('For example kitchen.local') });
    field.input.setAttribute('autocapitalize', 'none');
    if (error) field.setError(error);
    return card(title(t('Frame not listed?')), form({
      fields: [field], submit: t('Connect'),
      check: () => [!field.value.trim() && [field, t('Please enter the address.')]],
      onSubmit: () => { const addr = field.value.trim().replace(/^https?:\/\//i, '').replace(/[/#?].*$/, ''); connect(addr, addr, { typed: field.value }); },
      footer: quit(),
    }));
  }

  // --- Verbinden ---

  /** all: danach gilt "Alles gleich", sonst zeigt jeder seins. typed: von Hand eingegebene Adresse. */
  async function connect(addr, name, { all = false, typed } = {}) {
    go('opening', { name });
    try {
      setPairing(await act(() => api.post('/api/frames/pair', { addr, apart: !all }, { signal, timeout: 60000 })));
    } catch (error) {
      if (isAborted(error)) return;
      if (error.code === 'not_allowed') return go('older', { addr, name, all });
      if (typed !== undefined) { show('address', { value: typed, error: errorText(error) }); area.querySelector('input').focus(); } else { show('home'); sayError(error); }
      if (error.uncertain) refresh();
    }
  }

  const cancel = async (then) => {
    try { await act(() => api.delete('/api/frames/pair', { signal, timeout: 60000 })); } catch (error) { if (!isAborted(error)) { await refresh(); sayError(error); } return; }
    state = { ...state, pairing: null };
    say(); show('home');
    // Vielleicht war gerade alles fertig: dann steht der Rahmen jetzt in der Liste.
    await refresh();
    if (then || !near) look();
    focusTitle();
  };
  const stop = () => button({ label: t('Cancel'), kind: 'quiet', busy: t('One moment'), onClick: () => cancel() });

  const openingStep = ({ name }) => card(title(q(name)), spinner(t('One moment')));

  /** Ein Rahmen mit älterem Programm lässt erst nach einem Knopfdruck dort jemanden herein. */
  function olderStep({ addr, name, all }) {
    const href = homepage(addr);
    return card(title(t('{name} has older software', { name: q(name) })),
      h('p', null, t('Open it, go to Settings, Second frame, and tap “Allow connecting”.')),
      buttonRow(href && button({ label: t('Open {name}', { name: q(name) }), onClick: () => openFrame(href) }), button({ label: t('Continue'), kind: 'main', onClick: () => connect(addr, name, { all }) }), quit()));
  }

  function waitingStep(p) {
    const takes = Math.max(5, p.takes_s);
    const began = Date.parse(p.until) - VALID;
    const hint = h('p', { role: 'status' });
    const line = h('progress', { class: 'device-balken', max: takes, aria: { label: t('The number appears') } });
    clearInterval(ticking);
    const tick = () => {
      const s = Math.max(0, (Date.now() - began) / 1000);
      line.value = Math.min(takes, s); line.hidden = s >= takes;
      const text = s < takes ? t('The number appears there in about {n} seconds.', { n: takes }) : s < takes + 30 ? t('The number should be there any moment.') : t('No number there? Cancel and tap the frame again.');
      if (hint.textContent !== text) hint.textContent = text;
    };
    ticking = setInterval(tick, 1000); tick();
    let tried = '';
    const field = textField({ label: t('Number on the display'), inputmode: 'numeric', width: 'mittel', onChange: () => {
      // Wie auf dem Display in zwei Vierergruppen, solange am Ende getippt wird.
      const el = field.input;
      const digits = el.value.replace(/\D/g, '').slice(0, 8);
      if (el.selectionStart === el.value.length) el.value = digits.length > 4 ? `${digits.slice(0, 4)} ${digits.slice(4)}` : digits;
      if (digits.length === 8 && digits !== tried) send(digits);
    } });
    field.classList.add('device-codefeld');
    const working = h('div', { hidden: true }, spinner(t('Checking the number')));
    // Der Rahmen rechnet dafür bis zu einer halben Minute.
    async function send(code) {
      if (field.input.readOnly) return;
      tried = code; field.setError(null); field.input.readOnly = true; working.hidden = false;
      try {
        const next = await act(() => api.post('/api/frames/pair/code', { code }, { signal, timeout: 120000 }));
        clearInterval(ticking);
        if (next.step !== 'done') return setPairing(next);
        state = { ...state, pairing: null };
        await refresh();
        focusTitle();
      } catch (error) {
        if (isAborted(error) || !state.pairing) return; // inzwischen abgebrochen
        const left = error.data?.left;
        field.input.readOnly = false; working.hidden = true;
        if (error.code === 'wrong_code' && left > 0) { field.setError(`${errorText(error)} ${tn(left, 'One more try.', '{n} more tries.')}`); field.input.focus(); field.input.select(); return; }
        if (!['wrong_code', 'expired', 'not_trusted'].includes(error.code)) { tried = ''; field.setError(errorText(error)); return; }
        state = { ...state, pairing: null };
        show('home'); sayError(error); focusTitle();
      }
    }
    return card(title(t('Look at {name}', { name: q(p.name) })), hint, line, field, working, buttonRow(stop()));
  }

  /** Die Zahl stimmte, nur "jeder seins" kam drüben noch nicht an: still weiter versuchen, nichts fragen. */
  async function settle({ id }) {
    if (settling) return;
    settling = true;
    while (!signal.aborted && state.pairing?.step === 'choose' && !state.pairing.all) {
      try {
        await act(() => api.post(url`/api/frames/${id}/mirror`, { mode: 'apart' }, { signal, timeout: 60000 }));
        await refresh();
        break;
      } catch (error) {
        if (signal.aborted) break;
        if (['needs_update', 'chain', 'not_found'].includes(error.code)) { sayError(error); break; }
        await new Promise((r) => { setTimeout(r, 5000); });
      }
    }
    settling = false;
  }
  const settleStep = (p) => { settle(p); return card(title(t('Almost done')), spinner(t('Waiting for {name}. This continues by itself.', { name: q(p.name) })), buttonRow(stop())); };

  // --- Alles gleich ---

  const allStep = ({ addr, name }) => card(title(t('Make everything the same?')),
    notice({ kind: 'warning', text: t('Pages, albums, schedule and quiet hours of one frame replace those of the other. All photos stay.') }),
    buttonRow(button({ label: t('Continue'), kind: 'main', onClick: () => connect(addr, name, { all: true }) }), quit()));

  let picked = null; // Die Wahl übersteht das Neuzeichnen beim Nachfragen.
  function chooseStep({ id, mine, theirs, name }) {
    const amount = (a) => a && `${tn(a.pages, '{n} page', '{n} pages')}, ${tn(a.photos, '{n} photo', '{n} photos')}`;
    const effect = h('p', { role: 'status' });
    const keep = choiceField({
      label: t('Whose pages and schedule should apply?'), layout: 'liste', value: picked,
      onChange: (v) => { picked = v; tell(); },
      options: [{ value: 'mine', label: t('This frame ({name})', { name: q(state.me.name) }), text: amount(mine) }, { value: 'theirs', label: q(name), text: amount(theirs) || '' }],
    });
    function tell() { effect.textContent = picked ? t('Those on {name} are replaced.', { name: q(picked === 'mine' ? name : state.me.name) }) : ''; }
    tell();
    return card(title(t('Make everything the same')), keep, effect, buttonRow(
      button({ label: t('Replace'), kind: 'main', busy: t('One moment'), onClick: async () => {
        if (!keep.value) { keep.setError(t('Please choose a frame.')); keep.input.focus(); return; }
        try { setPairing(await act(() => api.post('/api/frames/pair/keep', { keep: keep.value }, { signal, timeout: 60000 }))); } catch (error) { sayError(error); }
      } }),
      // Hier abzubrechen soll die Rahmen nicht trennen.
      button({ label: t('Replace nothing'), kind: 'quiet', busy: t('One moment'), onClick: async () => { if (await setMode(id, 'apart')) focusTitle(); } })));
  }

  function joiningStep({ total }) {
    bar = total ? progress({ label: t('Transferring') }) : null;
    return card(title(t('Transferring')), bar || spinner(t('One moment')), h('p', null, t('Keep both frames plugged in.')), buttonRow(stop()));
  }

  const failedStep = ({ message }) => card(title(t('That didn’t work')), notice({ kind: 'error', text: message }),
    buttonRow(button({ label: t('Try again'), kind: 'main', busy: t('One moment'), onClick: () => cancel(true) })));

  // --- Verbundene Rahmen ---

  /** lead (dieser gibt vor), follow (dieser folgt), apart (jeder seins). true, wenn der Rahmen es übernommen hat. */
  async function setMode(id, mode) {
    let failed;
    try { await act(() => api.post(url`/api/frames/${id}/mirror`, { mode }, { signal, timeout: 60000 })); } catch (error) { failed = error; }
    if (signal.aborted) return false;
    await Promise.all([refresh(), refreshStatus({ signal }).catch(() => {})]);
    if (failed) sayError(failed); else say();
    return !failed;
  }

  function shareStep({ id, name }) {
    const field = choiceField({ label: t('Which frame decides?'), layout: 'liste', value: 'lead',
      options: [{ value: 'lead', label: t('This frame ({name})', { name: q(state.me.name) }) }, { value: 'follow', label: q(name) }] });
    return card(title(t('Both show the same')), field, h('p', { class: 'feld__hinweis' }, t('The other one then shows the same picture, calendar events included.')),
      buttonRow(button({ label: t('Save'), kind: 'main', busy: t('One moment'), onClick: async () => { await setMode(id, field.value); show('home'); focusTitle(); } }), quit()));
  }

  async function ownAgain(p) {
    if (sharesAll(p) && !await confirmDialog({ title: t('Stop keeping everything the same?'), text: t('Both keep their content. Later changes only apply where you make them.'), confirm: t('Each shows its own') })) return;
    if (await setMode(p.card.id, 'apart')) focusTitle();
  }

  async function unpair({ card: c }) {
    const yes = await confirmDialog({
      title: t('Disconnect {name}?', { name: q(c.name) }), text: t('Both frames keep all their content.'), confirm: t('Disconnect'), busy: t('One moment'),
      onConfirm: () => act(() => api.delete(url`/api/frames/${c.id}`, { signal, timeout: 60000 })),
    });
    if (!yes) return draw();
    say();
    await refresh();
    look();
    focusTitle();
  }

  /** Stand eines Rahmens: ein Titel, höchstens ein Satz, höchstens ein Knopf. */
  function standOf(p) {
    const name = q(p.card.name);
    const warn = (symbol, head, text, action) => ({ kind: 'warning', symbol, title: head, text, action });
    if (p.state?.needs_update) {
      return p.state.needs_update.who === state.me.id ? warn('triangle-alert', t('This frame needs an update'), '', button({ label: t('Go to update'), icon: 'download', href: '#geraet/update' }))
        : warn('triangle-alert', t('{name} needs an update', { name }), t('Open it and start the update there.'));
    }
    if (p.state === 'unknown') return warn('triangle-alert', t('No longer connected'), t('It was disconnected on {name}.', { name }), !reach.away && button({ label: t('Reconnect|frames'), icon: 'refresh-cw', onClick: () => connect(p.card.addr, p.card.name) }));
    if (p.state === 'unreachable') {
      return warn('wifi-off', t('Can’t be reached right now'), `${t('Does it have power and Wi-Fi?')}${p.last_ok ? ` ${t('Last connected {when}.', { when: dayTime(p.last_ok) })}` : ''}`,
        button({ label: t('Check again|frames'), icon: 'refresh-cw', busy: t('Checking'), onClick: () => refresh(true) }));
    }
    if (p.state === 'low_space') return warn('triangle-alert', t('A memory card is almost full'), '', button({ label: t('Go to storage'), icon: 'layers', href: '#geraet/speicher' }));
    if (p.switching) return { kind: 'info', symbol: 'refresh-cw', title: t('Switching over'), text: '' };
    if (p.state === 'transferring' && p.total) return { kind: 'info', symbol: 'refresh-cw', title: t('Transferring'), text: '', bar: true };
    const text = ownPicture(p) ? t('Each frame shows its own.') : p.kept && KEPT[p.kept] ? KEPT[p.kept]
      : sharesAll(p) ? t('Everything is the same, photos and schedule too.') : p.mode === 'lead' ? t('It shows the same as this frame.') : t('This frame shows the same as {name}.', { name });
    const held = p.way === 'internet' && p.held > 0 && tn(p.held, 'One change with login details, such as for Wi-Fi or a calendar, is waiting for the shared Wi-Fi.', '{n} changes with login details, such as for Wi-Fi or a calendar, are waiting for the shared Wi-Fi.');
    return { kind: 'success', symbol: 'circle-check', title: p.way === 'internet' ? t('Connected over the internet') : t('Connected'), text: held ? `${text} ${held}` : text };
  }

  function peerCard(p) {
    const s = standOf(p);
    const { id, name, addr } = p.card;
    // Die Adresse gilt nur im Heimnetz; verbinden und trennen geht auch nur dort.
    const href = !reach.away && homepage(addr);
    const gone = p.state === 'unknown';
    const change = s.kind !== 'warning' && !p.switching && can(SWITCH) && (ownPicture(p)
      ? button({ label: t('Both show the same'), onClick: () => go('share', { id, name }) })
      : button({ label: t('Each shows its own'), busy: t('One moment'), onClick: () => ownAgain(p) }));
    const items = [
      href && { label: t('Open {name}', { name: q(name) }), icon: 'monitor', onSelect: () => openFrame(href) },
      !reach.away && !gone && !sharesAll(p) && { label: t('Everything the same, photos and schedule too'), icon: 'layers', onSelect: () => go('all', { addr, name }) },
      !reach.away && { label: t('Disconnect'), icon: 'x', onSelect: () => { unpair(p); } },
    ].filter(Boolean);
    const actions = buttonRow(s.action, change, items.length > 0 && menu({ label: t('More'), items }));
    [...actions.querySelectorAll('.knopf')].forEach((b, i) => { b.dataset.fokus = `${id}-${i}`; });
    return card(
      h('div', null, h('h3', { class: 'device-rahmen__name' }, name), h('p', { class: 'feld__hinweis' }, kindOf(p.card.panel))),
      h('div', { class: `device-stand device-stand--${s.kind}` }, icon(s.symbol, { size: 22 }), h('div', null, h('strong', null, s.title), s.text && h('p', null, s.text),
        s.bar && h('progress', { class: 'device-balken', max: p.total, value: p.done, aria: { label: s.title } }))),
      actions);
  }

  function lostCard(list) {
    const settleLost = (l, mine) => async () => {
      let failed;
      try { await act(() => (mine ? api.post(url`/api/frames/lost/${l.id}/restore`, undefined, { signal, timeout: 30000 }) : api.delete(url`/api/frames/lost/${l.id}`, { signal }))); } catch (error) { failed = error; }
      await refresh();
      if (failed) sayError(failed); else say();
      focusTitle();
    };
    return card(title(t('Changed on two frames at once')), h('div', { class: 'zeilenliste' }, list.map((l) => {
      const by = l.won_by === 'einem anderen Rahmen' ? t('another frame') : q(l.won_by);
      const buttons = [button({ label: t('Use the version from here'), small: true, busy: t('One moment'), onClick: settleLost(l, true) }), button({ label: t('Dismiss'), kind: 'quiet', small: true, busy: t('One moment'), onClick: settleLost(l, false) })];
      buttons.forEach((b, i) => { b.dataset.fokus = `lost-${l.id}-${i}`; b.setAttribute('aria-describedby', `device-lost-${l.id}`); });
      return h('div', { class: 'device-lost' }, h('p', { id: `device-lost-${l.id}` }, h('strong', null, l.label, ':'), ` ${t('The version from {frame} applies, since {when}.', { frame: by, when: dayTime(l.at) })}`), buttonRow(buttons));
    })));
  }

  // --- Dürfen andere hier ansehen und übernehmen? Bei „Alles gleich“ stellt sich die Frage nicht. ---

  const SHARED = t('Other frames may see my photos and pages');
  async function setLook(on) {
    let failed;
    try { await act(() => api.patch('/api/frames/shared', { on }, { signal })); state = { ...state, may_look: on, ask_look: false }; } catch (error) { failed = error; }
    if (signal.aborted) return;
    shown = ''; draw();
    if (failed) sayError(failed); else say();
  }
  const askLook = () => { const no = button({ label: t('Don’t allow'), busy: t('One moment'), onClick: () => setLook(false) }); const yes = button({ label: t('Allow'), kind: 'main', busy: t('One moment'), onClick: () => setLook(true) });
    return card(title(t('May other frames see your photos and pages?')), h('p', null, t('Hidden photos always stay private.')), buttonRow(yes, no)); };
  function lookSwitch() {
    if (reach.away) return h('p', { class: 'feld__hinweis' }, `${SHARED}: ${state.may_look ? t('Yes') : t('No')}. ${t('You can change this at home.')}`);
    const field = switchField({ label: SHARED, value: state.may_look === true, onChange: setLook });
    field.querySelector('input').dataset.fokus = 'teilen';
    return card(field);
  }
  const sharing = () => 'may_look' in state && state.peers.some((p) => !sharesAll(p) || p.apart);

  const homeStep = () => [sharing() && state.ask_look && !reach.away && askLook(), state.lost.length > 0 && lostCard(state.lost), state.peers.map(peerCard), sharing() && !state.ask_look && lookSwitch(), nearby()];

  const STEPS = { all: allStep, share: shareStep, address: addressStep, opening: openingStep, older: olderStep, waiting: waitingStep, choose: (p) => (p.all ? chooseStep(p) : settleStep(p)), joining: joiningStep, failed: failedStep };

  function draw() {
    if (state.error) { fill(area, problem(state.error, { title: t('The status can’t be loaded right now'), retry: () => refresh() })); return; }
    const same = state.peers.filter(sharesAll);
    onPeers?.(same.length ? both(same) : null, state);
    // Eigene Schritte gehen vor; danach zählt, was der Rahmen vom Verbinden weiß.
    // Unterwegs gibt es die Schritte zum Verbinden nicht.
    const now = view.step === 'home' && state.pairing && !reach.away ? state.pairing : view;
    const { step } = now;
    const key = JSON.stringify(step === 'home' ? [state.peers, state.lost, near, looking, state.may_look, state.ask_look] : step === 'joining' ? [step, now.total > 0] : now);
    if (key !== shown && !document.querySelector('dialog[open]')) {
      const active = area.contains(document.activeElement) && document.activeElement;
      const spot = active && active.dataset.fokus;
      shown = key;
      if (step !== 'waiting') clearInterval(ticking);
      fill(area, step === 'home' ? homeStep() : STEPS[step](now));
      if (active) (area.querySelector(`[data-fokus="${CSS.escape(spot || '-')}"]`) || area.querySelector('.device-schritt') || area.querySelector('button, a'))?.focus({ preventScroll: true });
    }
    if (step === 'joining' && bar && now.total) bar.set(now.done, now.total);
  }

  // Der Abschnitt liegt versteckt in der Übersicht: gesucht wird erst, wenn ihn jemand öffnet.
  const seen = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting) && !near && !state.pairing) look(); });
  seen.observe(root);
  document.addEventListener('visibilitychange', back);
  signal.addEventListener('abort', () => { clearTimeout(timer); clearInterval(ticking); seen.disconnect(); document.removeEventListener('visibilitychange', back); });
  draw();
  schedule();
  if (state.peers?.length && !state.pairing) refresh(true);
  return root;
}
