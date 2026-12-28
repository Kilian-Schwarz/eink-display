// "Zweiter Rahmen": finden, mit dem Code vom anderen Display verbinden, Stand zeigen, trennen.
// Fragt nur im Takt, solange etwas läuft (Code, Übernehmen, Übertragen) und die Seite sichtbar ist.
import { h, fill, icon } from '../core/dom.js';
import { api, errorText, isAborted, reach, url } from '../core/api.js';
import { can } from '../core/basis.js';
import { choiceField, form, textField } from '../core/fields.js';
import { button, buttonRow, card, confirmDialog, notice, problem, progress, row, section, spinner } from '../core/ui.js';
import { clock as atClock, dayTime } from '../core/format.js';
import { t, tDisplay, tn, tx } from '../core/sprache.js';
import { frame, onStatus, refreshStatus } from '../core/status.js';
import { isFollowing } from '../core/start.js';
import { PANELS } from './text.js';

const MOST = 4; // mehr Partner nimmt ein Rahmen nicht an
const q = (name) => t('“{name}”', { name });
const kindOf = (panel) => PANELS[panel.model]?.name || (panel.mode === 'color6' ? t('Color') : t('Black and white'));
const amount = (a) => `${a.pages ? tn(a.pages, '{n} page', '{n} pages') : t('No pages')}, ${a.photos ? tn(a.photos, '{n} photo', '{n} photos') : t('no photos')}`;
const both = (peers) => (peers.length > 1 ? t('all frames') : t('both frames'));
// Feste Wörter, die der andere Rahmen auf Deutsch schickt.
const shownThere = (name) => (name === 'Ein Foto' ? t('A photo') : name === 'Datum' ? t('Date') : name);

/** Teilen sich diese beiden alles? Ältere Rahmen kennen nur das. */
const sharesAll = (p) => (p.mode || 'all') === 'all';
const SWITCH = 'POST /api/frames/{id}/mirror';
// Warum der Vorgebende sein Bild gerade nicht weitergibt. Der Satz gilt auf beiden Seiten.
const KEPT = {
  wifi: t('The page to be shown contains a Wi-Fi password. Such a page never goes to another frame.'),
  hidden: t('The photo to be shown is hidden. Hidden photos never go to another frame.'),
  missing: t('A photo or a font is missing for what is to be shown.'),
  too_big: t('The page to be shown has too many or too large pictures for the other frame.'),
};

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
  const root = section({ title: t('Second frame'), children: h('div', { class: 'stapel device-rahmen' }, told, area) });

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
      if (fresh && !sharesAll(fresh)) sayMode(fresh);
      else if (fresh) {
        say({ kind: 'success', title: t('{name} is connected', { name: q(fresh.card.name) }), text: t('From now on {frames} show the same. You can change the settings on any of them.', { frames: both(next.peers) }) });
        onJoined?.();
      } else if (before.step === 'waiting') say({ kind: 'info', text: t('The code is no longer valid. Please start again.') });
      else if (before.step !== 'failed') say({ kind: 'info', text: t('Connecting has ended. Nothing has changed in your content.') });
    }
    draw();
  }

  // --- Nur zeigen, was der andere zeigt ---

  const sayMode = (p) => say({ kind: 'success', title: t('{name} is connected', { name: q(p.card.name) }), text: p.mode === 'lead'
    ? t('{name} now shows what this frame shows. The first picture can take a few minutes.', { name: q(p.card.name) })
    : t('This frame now shows what {name} shows. The first picture can take a few minutes.', { name: q(p.card.name) }) });

  /** mode: lead (dieser gibt vor), follow (dieser folgt), off (nicht mehr folgen). true, wenn der Rahmen es übernommen hat. */
  async function setMode(id, mode) {
    let failed;
    try { await act(() => api.post(url`/api/frames/${id}/mirror`, { mode }, { signal, timeout: 60000 })); } catch (error) { failed = error; }
    if (signal.aborted) return false;
    await Promise.all([refresh(), refreshStatus({ signal }).catch(() => {})]);
    if (failed) sayError(failed);
    return !failed;
  }

  /** Was die Wahl bewirkt, für alle Arten gleich an beiden Stellen. */
  const effectOf = (mode, name) => (mode === 'lead'
    ? t('{follower} keeps its own photos, pages and schedule, but shows what {leader} shows. Events from your calendar can then be read there too.', { follower: q(name), leader: q(state.me.name) })
    : t('{follower} keeps its own photos, pages and schedule, but shows what {leader} shows. Events from your calendar can then be read there too.', { follower: q(state.me.name), leader: q(name) }));
  const directions = (name) => [
    { value: 'lead', label: t('This frame ({name})', { name: q(state.me.name) }), text: t('{name} then shows the same.', { name: q(name) }) },
    { value: 'follow', label: t('The other frame ({name})', { name: q(name) }), text: t('This frame then shows the same.') },
  ];
  const anyColor = () => h('p', { class: 'feld__hinweis' }, t('This also works between black and white and color. Each frame draws the picture for its own display.'));

  function shareStep({ id }) {
    const p = state.peers.find((x) => x.card.id === id);
    if (!p) return homeStep();
    const name = p.card.name;
    const effect = h('p', { role: 'status' });
    const explain = (mode) => { effect.textContent = mode === 'all' ? t('Nothing changes. Photos, pages and schedule stay the same on both.') : effectOf(mode, name); };
    const all = sharesAll(p);
    const field = choiceField({
      label: all ? t('What should be the same?') : t('Which frame decides what is shown?'), layout: 'liste', value: all ? 'all' : p.mode, onChange: explain,
      options: all ? [
        { value: 'all', label: t('Keep everything the same'), text: t('Photos, pages and schedule. That is how it is now.') },
        { value: 'lead', label: t('{name} only shows what this frame shows', { name: q(name) }), text: t('This frame decides.') },
        { value: 'follow', label: t('This frame only shows what {name} shows', { name: q(name) }), text: t('The other frame decides.') },
      ] : directions(name),
    });
    explain(field.value);
    return card(title(t('Change what is shared with {name}', { name: q(name) })), field, effect, anyColor(),
      !all && h('p', { class: 'feld__hinweis' }, t('Do you want to keep everything the same? Then disconnect the two frames at home and connect them again. You choose there whose content applies.')),
      buttonRow(button({ label: t('Save'), kind: 'main', busy: t('Switching over'), onClick: async () => {
        const mode = field.value;
        if (mode === (p.mode || 'all')) return go('home');
        if (await setMode(id, mode)) { show('home'); say({ kind: 'success', text: effectOf(mode, name) }); focusTitle(); } else { show('home'); focusTitle(); }
      } }), button({ label: t('Cancel'), kind: 'quiet', onClick: () => go('home') })));
  }

  /** Stand an der Karte, wenn nur das Gezeigte gleich ist. null: Es gilt die gewöhnliche Zeile. */
  function mirrorStand(p) {
    const name = q(p.card.name);
    const last = p.last_ok ? t('Last connected {when}.', { when: dayTime(p.last_ok) }) : '';
    const again = () => button({ label: t('Check again|frames'), icon: 'refresh-cw', busy: t('Checking'), onClick: () => refresh(true) });
    if (p.switching) return { kind: 'info', symbol: 'refresh-cw', title: t('Switching over'), text: t('{name} has not answered yet. Once it can be reached, you see here what applies. If nothing has changed then, switch once more.', { name }), action: again() };
    if (sharesAll(p) || p.state?.needs_update || p.state === 'unknown') return null;
    const f = frame.status?.following?.id === p.card.id ? frame.status.following : null;
    if (p.paused) return { kind: 'info', symbol: 'pause', title: t('No longer follows {name}', { name: p.card.name }), text: f?.ended ? t('The last picture from {name} stays until this frame shows something new of its own, for one day at most.', { name }) : t('This frame shows its own pictures again.') };
    if (p.ended && p.state !== 'unreachable') return { kind: 'info', symbol: 'pause', title: t('{name} no longer follows this frame', { name }), text: t('It was stopped on the other frame. You can start it again there with “Follow again”.') };
    const follows = p.mode === 'follow';
    const heading = !follows ? t('{name} shows what this frame shows', { name })
      : f ? t('Follows {name}: {page}', { name: p.card.name, page: f.title || t('A photo') }) : t('Follows {name}', { name: p.card.name });
    if (p.state === 'unreachable') return { kind: 'warning', symbol: 'wifi-off', title: heading, action: again(),
      text: `${t('{name} can’t be reached right now.', { name })} ${last} ${follows ? t('The last picture stays for up to a day, then this frame shows its own pictures.') : t('The last picture stays there for up to a day, then it shows its own pictures.')} ${t('Check that {name} has power and Wi-Fi.', { name })}` };
    if (p.state === 'low_space') return null;
    if (p.kept && KEPT[p.kept]) return { kind: 'info', symbol: 'info', title: heading, text: `${KEPT[p.kept]} ${follows ? t('The previous picture stays here.') : t('{name} keeps the previous picture.', { name })}` };
    if (p.state === 'transferring') return { kind: 'info', symbol: 'refresh-cw', title: heading, text: t('The picture is on its way.') };
    // Kurz nach dem Start nennt der Rahmen noch kein Bild, dann wartet auch nichts.
    const waits = follows && f?.waits && frame.status?.shown;
    const text = waits ? t('A new picture is ready and appears shortly. A color display waits a few minutes between two pictures.')
      : follows && !f ? t('Right now something of its own is on show here. After that comes the picture from {name}.', { name }) : last;
    return { kind: 'success', symbol: 'circle-check', title: heading, text };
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
      ? button({ label: t('Stop allowing'), busy: t('One moment'), onClick: () => allow(false) })
      : button({ label: t('Allow connecting'), busy: t('One moment'), onClick: () => allow(true) });
    b.dataset.fokus = 'erlauben';
    left = open ? h('strong', { class: 'device-restzeit' }) : null;
    const text = open
      ? h('p', null, tx('For {time} more minutes another frame can connect to this one. Start it there now.', { time: left }))
      : h('p', null, t('If you start connecting on the other frame, allow it here first.'));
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
    if (step !== 'failed') say({ kind: 'info', text: t('Connecting was cancelled. Nothing has changed in your content.') }); else say();
    focusTitle();
  };
  const stop = () => button({ label: t('Cancel'), busy: t('Cancelling'), onClick: () => cancel() });

  function searchingStep() {
    return card(title(t('Looking for frames')), spinner(t('Searching your Wi-Fi. This takes a few seconds.')),
      buttonRow(button({ label: t('Cancel'), onClick: () => { searching.abort(); go('home'); } })));
  }

  function foundStep({ found }) {
    const ways = buttonRow(
      button({ label: t('Search again'), icon: 'refresh-cw', onClick: () => { search(); } }),
      button({ label: t('The frame is somewhere else'), icon: 'map-pin', onClick: () => go('address') }),
      button({ label: t('Cancel'), kind: 'quiet', onClick: () => go('home') }));
    if (!found.length) return card(title(t('No other frame found')), h('p', null, t('Are both frames switched on, set up and on the same Wi-Fi? It often works on the second try.')), ways);
    const twice = (c) => found.filter((o) => o.name === c.name).length > 1 || c.name === state.me.name;
    return card(title(t('Which frame should show the same?')),
      h('div', { class: 'zeilenliste' }, found.map((c) => row({
        icon: 'frame', title: c.name,
        text: [kindOf(c.panel), twice(c) && c.addr.replace(/:80$/, ''), c.paired && t('already connected')].filter(Boolean).join(', '),
        onClick: c.paired ? undefined : () => { connect(c.addr, c.name, view); },
      }))), ways);
  }

  function addressStep({ value = '', error }) {
    const field = textField({ label: t('Address of the other frame'), value, inputmode: 'url', spellcheck: 'false', hint: t('It is shown at the top of the browser when you open the other frame. For example kitchen.local') });
    field.input.setAttribute('autocapitalize', 'none');
    if (error) field.setError(error);
    return card(title(t('A frame in another place')),
      h('p', null, t('If the other frame is on a different Wi-Fi, first set up access away from home on both. Then use the address shown there.'), ' ', h('a', { href: '#geraet/unterwegs' }, t('Connect through a VPN'))),
      form({
        fields: [field], submit: t('Connect frame'),
        check: () => [!field.value.trim() && [field, t('Please enter the address.')]],
        onSubmit: () => { const addr = field.value.trim().replace(/^https?:\/\//i, '').replace(/[/#?].*$/, ''); connect(addr, addr, { step: 'address', value: field.value }); },
        footer: button({ label: t('Cancel'), kind: 'quiet', onClick: () => go('home') }),
      }));
  }

  function openingStep({ name }) {
    return card(title(t('Asking {name}', { name: q(name) })), spinner(t('One moment.')));
  }

  function waitingStep(p) {
    const takes = p.takes_s < 90 ? tn(Math.max(5, p.takes_s), 'about {n} second', 'about {n} seconds') : tn(Math.round(p.takes_s / 60), 'about {n} minute', 'about {n} minutes');
    const field = textField({ label: t('Code'), inputmode: 'numeric', width: 'mittel', hint: t('8 digits, valid until {time}', { time: atClock(p.until) }), onChange: () => {
      // Wie auf dem Display in zwei Vierergruppen, solange am Ende getippt wird.
      const el = field.input;
      const digits = el.value.replace(/\D/g, '').slice(0, 8);
      if (el.selectionStart === el.value.length) el.value = digits.length > 4 ? `${digits.slice(0, 4)} ${digits.slice(4)}` : digits;
    } });
    field.classList.add('device-codefeld');
    const wanted = () => field.value.replace(/\D/g, '');
    return card(title(t('Look at the display of {name}', { name: q(p.name) })),
      h('div', { class: 'device-codezeile' }, codePicture(), h('p', null, t('An 8-digit code appears there. This takes {time}. Enter it here.', { time: takes }))),
      form({
        fields: [field], submit: t('Connect frame'), busy: t('Checking code'),
        check: () => [wanted().length !== 8 && [field, wanted() ? t('The code has 8 digits, this has {count}.', { count: wanted().length }) : t('Please enter the code from the display.')]],
        onSubmit: async () => {
          try {
            // Der Rahmen rechnet dafür bis zu einer halben Minute.
            setPairing(await act(() => api.post('/api/frames/pair/code', { code: wanted() }, { signal, timeout: 120000 })));
          } catch (error) {
            if (!state.pairing) return; // inzwischen abgebrochen
            const left = error.data?.left;
            if (error.code === 'wrong_code' && left > 0) { field.setError(`${errorText(error)} ${tn(left, 'You have one more try.', 'You have {n} more tries.')}`); field.input.focus(); field.input.select(); return; }
            if (!['wrong_code', 'expired', 'not_trusted'].includes(error.code)) throw error;
            state = { ...state, pairing: null };
            show('home');
            sayError(error);
            focusTitle();
          }
        },
        footer: stop(),
      }),
      h('p', { class: 'feld__hinweis' }, t('If no code appears, cancel and try again.')));
  }

  function chooseStep({ id, mine, theirs, name }) {
    const size = (a) => a.pages + a.photos;
    const me = state.me.name;
    const effect = h('p', { role: 'status' });
    const explain = (keep) => {
      const loser = keep === 'mine' ? name : me;
      const where = keep === 'mine' ? t('On {name}, pages, albums, schedule and quiet hours are replaced.', { name: q(name) }) : t('On this frame ({name}), pages, albums, schedule and quiet hours are replaced.', { name: q(me) });
      effect.textContent = `${where} ${t('The photos stay: afterwards they are on both frames in the album {album}.', { album: q(tDisplay('From {name}', { name: loser })) })}`;
    };
    const keep = choiceField({
      label: t('Which content should apply on both?'), layout: 'liste', value: !theirs ? null : size(theirs) > size(mine) ? 'theirs' : 'mine', onChange: explain,
      options: [
        { value: 'mine', label: t('The content of this frame ({name})', { name: q(me) }), text: amount(mine) },
        { value: 'theirs', label: t('The content of the other frame ({name})', { name: q(name) }), text: theirs ? amount(theirs) : t('How many pages and photos are there is not known right now.') },
      ],
    });
    if (keep.value) explain(keep.value);
    // Was gleich sein soll, kommt zuerst; davon hängt die zweite Frage ab.
    const reach2 = h('p', { role: 'status' }, effectOf('lead', name));
    const direction = choiceField({ label: t('Which frame decides what is shown?'), layout: 'liste', value: 'lead', options: directions(name), onChange: (mode) => { reach2.textContent = effectOf(mode, name); } });
    const ways = { all: h('div', { class: 'stapel' }, keep, effect), shown: h('div', { class: 'stapel', hidden: true }, direction, reach2, anyColor()) };
    const what = choiceField({
      label: t('What should be the same?'), layout: 'liste', value: 'all', onChange: (v) => { for (const [k, el] of Object.entries(ways)) el.hidden = k !== v; },
      options: [
        { value: 'all', label: t('Keep everything the same'), text: t('Photos, pages and schedule are the same on both. What you change or delete on one also changes on the other.') },
        { value: 'shown', label: t('Only show what the other one shows'), text: t('One frame decides, the other shows the same picture. Each keeps its own photos and pages.') },
      ],
    });
    const mirror = async () => {
      try { await act(() => api.post(url`/api/frames/${id}/mirror`, { mode: direction.value }, { signal, timeout: 60000 })); } catch (error) { if (!isAborted(error)) { await refresh(); sayError(error); } return; }
      await Promise.all([refresh(), refreshStatus({ signal }).catch(() => {})]);
      focusTitle();
    };
    return card(title(t('The code is correct')), id && can(SWITCH) && what, ways.all, ways.shown,
      buttonRow(button({ label: t('Apply|frames'), kind: 'main', busy: t('One moment'), onClick: async () => { if (what.value === 'shown') return mirror(); if (!keep.value) { keep.setError(t('Please choose which content should apply.')); keep.input.focus(); return; } setPairing(await act(() => api.post('/api/frames/pair/keep', { keep: keep.value }, { signal, timeout: 60000 }))); } }), stop()));
  }

  function joiningStep({ total }) {
    bar = total ? progress({ label: t('Transfer progress') }) : null;
    return card(title(t('Transferring the content')), bar || spinner(t('Preparing')),
      h('p', null, t('Keep both frames plugged in. You can leave this page. The current picture stays until everything has arrived.')), buttonRow(stop()));
  }

  function failedStep({ message }) {
    return card(title(t('Connecting didn’t work')), notice({ kind: 'error', text: message }),
      buttonRow(button({ label: t('Connect again'), icon: 'refresh-cw', busy: t('One moment'), onClick: () => cancel(() => { search(); }) }), button({ label: t('Close'), kind: 'quiet', busy: t('One moment'), onClick: () => cancel() })));
  }

  // --- Verbundene Rahmen ---

  async function unpair({ card: c, state: link }, gone) {
    const yes = await confirmDialog({
      title: gone ? t('Remove {name}?', { name: q(c.name) }) : t('Disconnect {name}?', { name: q(c.name) }),
      text: `${t('Both frames keep all pages, photos and settings. If you don’t know the frame, also delete the token in Home Assistant afterwards. What you change after that only applies on the frame where you change it.')}${link === 'unreachable' ? ` ${t('{name} can’t be reached right now and will only notice later.', { name: q(c.name) })}` : ''}`,
      confirm: gone ? t('Remove frame') : t('Disconnect frame'), busy: t('One moment'),
      onConfirm: () => act(() => api.delete(url`/api/frames/${c.id}`, { signal, timeout: 60000 })),
    });
    if (yes) {
      await refresh();
      say({ kind: 'success', text: t('{name} is disconnected. Both frames keep all their content.', { name: q(c.name) }) });
      focusTitle();
    } else draw();
  }

  function standOf(p) {
    const own = mirrorStand(p);
    if (own) return own;
    const name = q(p.card.name);
    const last = p.last_ok ? t('Last connected {when}.', { when: dayTime(p.last_ok) }) : '';
    const waits = p.waiting ? ` ${tn(p.waiting, 'One change is waiting and will arrive once the connection is up.', '{n} changes are waiting and will arrive once the connection is up.')}` : '';
    if (p.state?.needs_update) {
      const mine = p.state.needs_update.who === state.me.id;
      return { kind: 'warning', symbol: 'triangle-alert', title: mine ? t('This frame needs an update') : t('{name} needs an update', { name }), text: `${t('Until then each frame carries on by itself.')}${p.waiting ? ` ${tn(p.waiting, 'One change is waiting until then.', '{n} changes are waiting until then.')}` : ''}`,
        action: mine ? button({ label: t('Go to update'), icon: 'download', href: '#geraet/update' }) : null };
    }
    return {
      same: () => ({ kind: 'success', symbol: 'circle-check', title: t('Shows the same'), text: `${p.showing ? `${t('On show there: {page}.', { page: shownThere(p.showing) })} ` : ''}${last}` }),
      transferring: () => ({ kind: 'info', symbol: 'refresh-cw', title: p.total ? tn(p.total, 'Transferring {done} of {n} photo', 'Transferring {done} of {n} photos', { done: p.done }) : t('Syncing right now'), text: p.total ? '' : last, bar: p.total > 0 }),
      unreachable: () => ({ kind: 'warning', symbol: 'wifi-off', title: t('Can’t be reached right now'), text: `${last || t('There has been no connection yet.')} ${t('Both frames keep running.')}${waits} ${t('Check that {name} has power and Wi-Fi.', { name })}`,
        action: button({ label: t('Check again|frames'), icon: 'refresh-cw', busy: t('Checking'), onClick: () => refresh(true) }) }),
      unknown: () => ({ kind: 'warning', symbol: 'triangle-alert', title: t('{name} no longer knows this frame', { name }), text: t('The connection may have been removed there. Both frames still have all their content but no longer sync.'),
        action: button({ label: t('Reconnect|frames'), icon: 'refresh-cw', onClick: () => { connect(p.card.addr, p.card.name, { step: 'home' }); } }), gone: true }),
      low_space: () => ({ kind: 'warning', symbol: 'triangle-alert', title: t('Not enough space for more photos'), text: t('The memory card on one of the frames is almost full. Delete photos or empty the trash, then it carries on by itself.'),
        action: button({ label: t('Go to storage'), icon: 'layers', href: '#geraet/speicher' }) }),
    }[p.state]?.() || { kind: 'info', symbol: 'info', title: t('Status unknown'), text: last };
  }

  const toggle = async (p, mode) => { if (await setMode(p.card.id, mode)) { say(); focusTitle(); } };

  function peerCard(p) {
    const s = standOf(p);
    // Die Adresse gilt nur im Heimnetz; verbinden und trennen geht auch nur dort.
    const href = !reach.away && homepage(p.card.addr);
    const open = href && button({ label: t('Open'), icon: 'monitor', href });
    if (open) { open.target = '_blank'; open.rel = 'noopener noreferrer'; open.setAttribute('aria-label', t('Open {name} in a new window', { name: p.card.name })); }
    const off = button({ label: s.gone ? t('Remove') : t('Disconnect'), kind: 'quiet', onClick: () => { unpair(p, s.gone); } });
    off.setAttribute('aria-label', s.gone ? t('Remove {name}', { name: p.card.name }) : t('Disconnect {name}', { name: p.card.name }));
    const follows = p.mode === 'follow';
    const change = !s.gone && !p.switching && can(SWITCH) && (follows
      ? button(p.paused ? { label: t('Follow again'), icon: 'play', busy: t('One moment'), onClick: () => toggle(p, 'follow') } : { label: t('Stop following'), icon: 'pause', busy: t('One moment'), onClick: () => toggle(p, 'off') })
      : button({ label: t('Change what is shared'), icon: 'pencil', onClick: () => go('share', { id: p.card.id }) }));
    const actions = buttonRow(reach.away && s.gone ? null : s.action, change, open, !reach.away && off);
    [...actions.children].forEach((b, i) => { b.dataset.fokus = `${p.card.id}-${i}`; });
    return card(
      h('div', null, h('h3', { class: 'device-rahmen__name' }, p.card.name), h('p', { class: 'feld__hinweis' }, kindOf(p.card.panel))),
      h('div', { class: `device-stand device-stand--${s.kind}` }, icon(s.symbol, { size: 22 }), h('div', null, h('strong', null, s.title), s.text && h('p', null, s.text),
        s.bar && h('progress', { class: 'device-balken', max: p.total, value: p.done, aria: { label: s.title } }))),
      follows && !s.gone && h('p', { class: 'feld__hinweis' }, t('{name} decides what is shown. To turn the direction around, open that frame and go to Settings, Second frame.', { name: q(p.card.name) })),
      actions);
  }

  function lostCard(list) {
    const settle = (l, mine) => async () => {
      let failed;
      try { await act(() => (mine ? api.post(url`/api/frames/lost/${l.id}/restore`, undefined, { signal, timeout: 30000 }) : api.delete(url`/api/frames/lost/${l.id}`, { signal }))); } catch (error) { failed = error; }
      await refresh();
      if (failed) sayError(failed); else say(mine ? { kind: 'success', text: t('The version from this frame now applies everywhere: {what}.', { what: l.label }) } : null);
      focusTitle();
    };
    return card(title(t('Changed on two frames at once')), h('div', { class: 'zeilenliste' }, list.map((l) => {
      const many = /^(Die (Einstellungen|Ordner)|The (settings|page folders))\b/.test(l.label);
      const by = l.won_by === 'einem anderen Rahmen' ? t('another frame') : q(l.won_by);
      const buttons = [button({ label: t('Use my version'), small: true, busy: t('One moment'), onClick: settle(l, true) }), button({ label: t('Dismiss'), kind: 'quiet', small: true, busy: t('One moment'), onClick: settle(l, false) })];
      buttons.forEach((b, i) => { b.dataset.fokus = `lost-${l.id}-${i}`; b.setAttribute('aria-describedby', `device-lost-${l.id}`); });
      return h('div', { class: 'device-lost' },
        h('p', { id: `device-lost-${l.id}` }, h('strong', null, many ? t('{what} were also changed on {frame}.', { what: l.label, frame: by }) : t('{what} was also changed on {frame}.', { what: l.label, frame: by })), ` ${t('The version from there has applied since {when}. Your version from this frame is still there.', { when: dayTime(l.at) })}`),
        buttonRow(buttons));
    })));
  }

  function homeStep() {
    const { peers, lost } = state;
    const same = peers.filter(sharesAll);
    const add = (label) => { if (reach.away) return null; const b = button({ label, icon: 'plus', onClick: () => { search(); } }); b.dataset.fokus = 'neu'; return buttonRow(b); };
    if (!peers.length) return [lost.length > 0 && lostCard(lost), card(
      h('p', null, t('Two frames can always show the same. You then change things on one of them and the other follows. One in black and white and one in color works too.')),
      reach.away && h('p', null, t('You connect a second frame at home, on its Wi-Fi.')),
      add(t('Connect another frame'))), !reach.away && allowCard()];
    return [
      lost.length > 0 && lostCard(lost),
      peers.map(peerCard),
      same.length > 0 && h('p', { class: 'feld__hinweis' }, t('Pages, photos, schedule, quiet hours and place apply to {frames}. Name, Wi-Fi, password and display you set on each one separately.', { frames: both(same) })),
      peers.length < MOST && add(t('Connect another frame')),
      peers.length < MOST && !reach.away && allowCard()];
  }

  const STEPS = { share: shareStep, searching: searchingStep, found: foundStep, address: addressStep, opening: openingStep, waiting: waitingStep, choose: chooseStep, joining: joiningStep, failed: failedStep };

  function draw() {
    if (state.error) { fill(area, problem(state.error, { title: t('The status can’t be loaded right now'), retry: () => refresh() })); return; }
    const same = state.peers.filter(sharesAll);
    onPeers?.(same.length ? both(same) : null, state);
    // Eigene Schritte gehen vor; danach zählt, was der Rahmen vom Verbinden weiß.
    // Unterwegs gibt es die Schritte zum Verbinden nicht.
    const now = view.step === 'home' && state.pairing && !reach.away ? state.pairing : view;
    const { step } = now;
    const key = JSON.stringify(step === 'home' ? [state.peers, state.lost, remaining() > 0, isFollowing(frame.status), frame.status?.following] : step === 'joining' ? [step, now.total > 0] : now);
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
  signal.addEventListener('abort', onStatus(() => { if (!state.error && view.step === 'home') draw(); }));
  draw();
  schedule();
  if (state.peers?.length && !state.pairing) refresh(true);
  return root;
}
