// Knöpfe, Meldungen, Dialoge, Lade- und Leerzustände, Speicherleiste.
import { h, fill, append, icon, uid, announce } from './dom.js';
import { errorText, isAborted, connection } from './api.js';
import { remote } from './basis.js';
import { clock } from './format.js';
import { t } from './sprache.js';

/**
 * button({ label, icon, kind, onClick, busy, href, small })
 *   kind: 'main' (höchstens einer je Ansicht) | 'plain' | 'quiet' | 'danger'
 * Liefert onClick ein Promise, sperrt sich der Knopf und zeigt busy. Wirft es, steht der Fehler direkt darunter.
 */
export function button({ label, icon: symbol, kind = 'plain', onClick, busy, href, small, type = 'button' }) {
  const text = h('span', null, label);
  const el = h(href ? 'a' : 'button', { class: `knopf knopf--${kind}${small ? ' knopf--klein' : ''}`, href, type: href ? undefined : type }, symbol && icon(symbol, { size: 20 }), text);
  let wanted = label;
  let problemBox;
  el.setLabel = (value) => { wanted = value; text.textContent = value; };
  if (onClick) el.addEventListener('click', async (event) => {
    if (el.getAttribute('aria-disabled') === 'true') { event.preventDefault(); return; }
    problemBox?.remove();
    try {
      const result = onClick(event);
      if (!(result instanceof Promise)) return;
      el.setAttribute('aria-disabled', 'true');
      el.classList.add('knopf--beschaeftigt');
      if (busy) text.textContent = busy;
      await result;
    } catch (error) {
      if (isAborted(error)) return;
      (el.closest('.knopfreihe, .dialog__fuss, .formular__fuss') || el).after(problemBox = notice({ kind: 'error', text: errorText(error) }));
      // In einem langen Dialog stünde die Meldung sonst ungesehen unter der klebenden Fußleiste.
      if (el.closest('.dialog')) problemBox.scrollIntoView({ block: 'nearest' });
    } finally {
      el.removeAttribute('aria-disabled');
      el.classList.remove('knopf--beschaeftigt');
      text.textContent = wanted;
    }
  });
  return el;
}

/** Nur für allgemein bekannte Zeichen (Schließen, Zurück, Suchen). label wird vorgelesen. */
export function iconButton({ label, icon: symbol, onClick, kind = 'quiet' }) {
  return h('button', { class: `knopf knopf--${kind} knopf--symbol`, type: 'button', title: label, aria: { label }, on: { click: onClick } }, icon(symbol));
}

export const buttonRow = (...children) => h('div', { class: 'knopfreihe' }, children);

const NOTICE_ICONS = { info: 'info', success: 'circle-check', warning: 'triangle-alert', error: 'circle-alert' };
/**
 * Bleibende Meldung am Ort des Geschehens.
 *   notice({ kind: 'info' | 'success' | 'warning' | 'error', title, text, actions: [knopf], onClose })
 */
export function notice({ kind = 'info', title, text, actions, onClose }) {
  const el = h('div', { class: `meldung meldung--${kind}`, role: kind === 'error' ? 'alert' : 'status' },
    icon(NOTICE_ICONS[kind], { size: 22 }),
    h('div', { class: 'meldung__inhalt' }, title && h('strong', null, title), text && h('p', null, text), actions && h('div', { class: 'meldung__aktionen' }, actions)),
    onClose && iconButton({ label: t('Close message'), icon: 'x', onClick: () => { el.remove(); onClose(); } }));
  return el;
}

/** Fehler mit nächstem Schritt. retry darf async sein. */
export function problem(error, { retry, title } = {}) {
  return notice({ kind: 'error', title, text: errorText(error), actions: retry && button({ label: t('Try again'), icon: 'refresh-cw', busy: t('One moment'), onClick: retry }) });
}

/**
 * Unterwegs steht oben schon, warum der Rahmen nicht antwortet, samt Knopf. Dann bleibt im Bereich nur ein leiser Satz,
 * und er lädt von selbst nach, sobald der Rahmen wieder da ist. Liefert null, wenn das hier nicht gilt.
 */
export function standby(error, retry) {
  if (!remote || !connection.lost || error?.uncertain) return null;
  const el = h('p', { class: 'wartet-auf-rahmen' }, t('The content appears as soon as the frame answers again.'));
  const check = () => {
    if (el.isConnected && connection.lost) return;
    connection.removeEventListener('change', check);
    if (el.isConnected) retry();
  };
  connection.addEventListener('change', check);
  return el;
}

/**
 * Lädt beim Herunterscrollen von selbst nach, es gibt nirgends einen Knopf dafür.
 *   const rest = autoLoad({ signal, more: () => { liste.append(…); return esGibtNochMehr; } });
 * more darf ein Promise liefern. Das Element gehört direkt unter die Liste; rest.reset() nach einem neuen Filter.
 */
export function autoLoad({ more, signal }) {
  const el = h('div', { class: 'nachladen' });
  let busy = false;
  // scrollMargin gilt für Listen in Dialogen, die für sich scrollen.
  const seen = new IntersectionObserver((entries) => { if (entries.some((e) => e.isIntersecting)) run(); }, { rootMargin: '600px', scrollMargin: '600px' });
  const watch = () => { seen.unobserve(el); if (!signal?.aborted) seen.observe(el); };
  async function run() {
    if (busy || signal?.aborted) return;
    busy = true;
    seen.unobserve(el);
    try {
      const part = more();
      if (part?.then) fill(el, h('p', { class: 'feld__hinweis' }, t('Loading')));
      const goOn = await part;
      fill(el);
      if (goOn) watch();
    } catch (error) {
      if (!isAborted(error)) fill(el, problem(error, { retry: run }));
    } finally { busy = false; }
  }
  el.reset = () => { fill(el); watch(); };
  signal?.addEventListener('abort', () => seen.disconnect(), { once: true });
  watch();
  return el;
}

let shelf;
let closeUndo;
/**
 * Kurzmeldung für etwas Umkehrbares, das schon geschehen ist.
 *   undoBar({ text: 'Foto in den Papierkorb gelegt', undo: async () => … })
 * Bleibt mindestens 10 s und hält an, solange Zeiger oder Fokus darauf sind.
 * Fehler gehören nicht hierher, sondern in problem().
 */
export function undoBar({ text, undo, seconds = 10 }) {
  shelf ||= document.body.appendChild(h('div', { class: 'ablage', role: 'region', aria: { label: t('Undo') } }));
  let left = Math.max(10, seconds) * 1000;
  let since = 0;
  let timer;
  closeUndo?.();
  // Die Höhe geht an --ablage: Seite und klebende Leisten weichen der Meldung aus.
  const root = document.documentElement;
  const size = new ResizeObserver(() => { if (el.isConnected) root.style.setProperty('--ablage', `${el.offsetHeight + 8}px`); });
  const close = () => {
    clearTimeout(timer);
    size.disconnect();
    if (!el.isConnected) return;
    const focused = el.contains(document.activeElement);
    el.remove();
    root.style.removeProperty('--ablage');
    if (focused) document.querySelector('main')?.focus({ preventScroll: true });
  };
  closeUndo = close;
  const go = () => { clearTimeout(timer); since = Date.now(); timer = setTimeout(close, left); };
  const hold = () => { clearTimeout(timer); left = Math.max(4000, left - (Date.now() - since)); };
  const message = h('p', null, text);
  const action = button({
    label: t('Undo'), icon: 'undo-2', kind: 'quiet', busy: t('Restoring'),
    onClick: async () => {
      hold();
      try { await undo(); close(); announce(t('Undone')); } catch (error) { message.textContent = t('Undo did not work. {error}', { error: errorText(error) }); announce(message.textContent); }
    },
  });
  const el = h('div', { class: 'rueckgaengig', on: { pointerenter: hold, pointerleave: go, focusin: hold, focusout: go, keydown: (e) => { if (e.key === 'Escape') close(); } } },
    message, undo && action, iconButton({ label: t('Close'), icon: 'x', onClick: close }));
  shelf.replaceChildren(el);
  size.observe(el);
  announce(undo ? `${text.replace(/\.$/, '')}. ${t('“Undo” is at the bottom of the page.')}` : text);
  go();
  return { close };
}

const openDialogs = [];
export const closeAllDialogs = () => { for (const d of [...openDialogs]) d.close(); };

/**
 * Dialog: am PC in der Mitte, am Handy als Blatt von unten. Esc, X und Tippen daneben schließen.
 *   const d = openDialog({ title, text, body: element | (dialog) => element, actions: (dialog) => [knopf], wide, mayClose });
 *   const wert = await d.result;      // Wert aus d.close(wert), undefined beim Abbrechen
 * mayClose: async () => boolean, z. B. eine Rückfrage bei begonnenen Eingaben
 */
export function openDialog({ title, text, body, actions, wide = false, mayClose }) {
  const id = uid('dialog');
  const before = document.activeElement;
  let settle;
  const handle = { result: new Promise((resolve) => { settle = resolve; }) };
  let asking = false;
  const leave = async () => {
    if (asking) return;
    asking = true;
    try { if (!mayClose || await mayClose()) handle.close(); } finally { asking = false; }
  };
  const el = handle.el = h('dialog', { class: `dialog${wide ? ' dialog--breit' : ''}`, tabindex: '-1', aria: { labelledby: id } });
  handle.close = (value) => {
    if (!openDialogs.includes(handle)) return;
    openDialogs.splice(openDialogs.indexOf(handle), 1);
    el.close();
    el.remove();
    settle(value);
    if (before?.isConnected) before.focus({ preventScroll: true });
    // Das close des Browsers kommt erst, wenn der Dialog schon aus der Seite ist, und erreicht document nie.
    document.dispatchEvent(new Event('dialogzu'));
  };
  const content = h('div', { class: 'dialog__inhalt' }, text && h('p', null, text), typeof body === 'function' ? body(handle) : body);
  const buttons = actions?.(handle);
  append(el, [
    h('div', { class: 'dialog__kopf' }, h('h2', { id }, title), iconButton({ label: t('Close'), icon: 'x', onClick: leave })),
    content,
    buttons?.length && h('div', { class: 'dialog__fuss' }, buttons),
  ]);
  el.addEventListener('cancel', (e) => { if (e.target === el) { e.preventDefault(); leave(); } });
  // Manche Browser schließen beim zweiten Esc trotz preventDefault.
  el.addEventListener('close', () => handle.close());
  let downOutside = false;
  el.addEventListener('pointerdown', (e) => { downOutside = e.target === el; });
  el.addEventListener('click', (e) => { if (downOutside && e.target === el) leave(); });
  document.body.append(el);
  openDialogs.push(handle);
  el.showModal();
  // Ohne Feld bekommt das Fenster selbst den Fokus: Ein Ring um einen Knopf sieht aus, als wäre er schon gewählt.
  (el.querySelector('[autofocus]') || content.querySelector('input:not([type=hidden]), select, textarea') || el).focus();
  return handle;
}

/**
 * Rückfrage nur für Endgültiges. confirm nennt die Handlung ("3 Fotos endgültig löschen"), text die Folge.
 * Mit onConfirm (async) bleibt der Dialog bei einem Fehler offen und zeigt ihn. Liefert true oder false.
 */
export async function confirmDialog({ title, text, confirm, cancel = t('Cancel'), danger = false, onConfirm, busy }) {
  const dialog = openDialog({
    title, text,
    actions: (d) => [
      button({ label: cancel, onClick: () => d.close(false) }),
      button({ label: confirm, busy, kind: danger ? 'danger' : 'main', onClick: async () => { await onConfirm?.(); d.close(true); } }),
    ],
  });
  return (await dialog.result) === true;
}

/** "Weitere Aktionen": menu({ label, items: [{ label, icon, onSelect, danger }] }). Erst ab 2 Einträgen sinnvoll. */
export function menu({ label = t('More actions'), items, small }) {
  const id = uid('menue');
  const list = h('div', { class: 'menue', id, role: 'menu', popover: 'auto', aria: { label } }, items.map((item) => h('button', {
    class: `menue__punkt${item.danger ? ' menue__punkt--gefahr' : ''}`, type: 'button', role: 'menuitem', tabindex: '-1',
    on: { click: () => { list.hidePopover(); trigger.focus(); item.onSelect(); } },
  }, item.icon && icon(item.icon, { size: 20 }), item.label)));
  const trigger = button({ label, icon: 'ellipsis', small });
  trigger.setAttribute('aria-haspopup', 'menu');
  trigger.setAttribute('aria-expanded', 'false');
  trigger.setAttribute('popovertarget', id);
  const place = () => {
    const r = trigger.getBoundingClientRect();
    const m = list.getBoundingClientRect();
    const below = r.bottom + 4 + m.height < innerHeight;
    list.style.setProperty('--x', `${Math.max(8, Math.min(r.right - m.width, innerWidth - m.width - 8))}px`);
    list.style.setProperty('--y', `${below ? r.bottom + 4 : Math.max(8, r.top - m.height - 4)}px`);
  };
  const close = () => list.hidePopover();
  // Auch wenn nicht die Seite rollt, sondern ein Dialog.
  // Bleibt der Knopf dabei stehen, hat sich nur darüber etwas geändert (Browser halten die Stelle dann fest): offen lassen.
  let at = 0;
  const scrolled = (e) => { if (e.target !== list && Math.abs(trigger.getBoundingClientRect().top - at) > 4) close(); };
  // Wächst oder schrumpft die Seite darüber, geht das Menü mit seinem Knopf mit.
  const follow = new ResizeObserver(() => { at = trigger.getBoundingClientRect().top; place(); });
  list.addEventListener('toggle', (e) => {
    const isOpen = e.newState === 'open';
    trigger.setAttribute('aria-expanded', String(isOpen));
    if (isOpen) { at = trigger.getBoundingClientRect().top; place(); follow.observe(document.body); list.firstElementChild.focus({ preventScroll: true }); addEventListener('scroll', scrolled, { capture: true, passive: true }); } else { follow.disconnect(); removeEventListener('scroll', scrolled, { capture: true }); }
  });
  list.addEventListener('keydown', (e) => {
    const all = [...list.children];
    const now = all.indexOf(document.activeElement);
    const to = { ArrowDown: (now + 1) % all.length, ArrowUp: (now - 1 + all.length) % all.length, Home: 0, End: all.length - 1 }[e.key];
    if (to !== undefined) { e.preventDefault(); all[to].focus(); } else if (e.key === 'Tab') close();
  });
  return h('div', { class: 'menue-halter' }, trigger, list);
}

/** Leerer Zustand: sagt, was hier stehen wird, und bietet den ersten Schritt an. */
export function emptyState({ icon: symbol, title, text, action }) {
  return h('div', { class: 'leer' }, symbol && h('span', { class: 'leer__rahmen' }, icon(symbol, { size: 32 })), h('h2', null, title), text && h('p', null, text), action);
}

export const spinner = (text = t('Loading')) => h('div', { class: 'laden', role: 'status' }, h('span', { class: 'laden__kreis', aria: { hidden: 'true' } }), h('span', null, text));

/** Graue Platzhalter in der Form des Inhalts: skeleton('kacheln' | 'zeilen' | 'bild', anzahl) */
export function skeleton(shape = 'zeilen', count = 6) {
  return h('div', { class: `geruest geruest--${shape}`, aria: { hidden: 'true' } }, Array.from({ length: count }, () => h('span')));
}

const tickets = new WeakMap();
/**
 * Füllt einen Bereich mit Daten vom Rahmen und deckt alle Zustände ab.
 *   await load(bereich, (signal) => api.get('/api/albums', { signal }), {
 *     render: (daten) => element,
 *     empty: (daten) => (daten.length ? null : emptyState({ … })),
 *     placeholder: () => skeleton('kacheln', 8),
 *     signal: ctx.signal,
 *   });
 * Vorhandenes bleibt beim Neuladen stehen, die Anzeige erscheint erst nach 250 ms, ältere Antworten
 * werden verworfen, Fehler bieten "Erneut versuchen". Liefert die Daten oder undefined.
 * keep: 'seiten' merkt sich die Daten bis zum Neuladen des Fensters: Beim nächsten Besuch stehen sie sofort da
 * und werden still geprüft. render muss dann zweimal laufen dürfen.
 */
const kept = new Map();
export async function load(area, fetcher, { render, empty, placeholder = () => spinner(), signal, keep } = {}) {
  tickets.get(area)?.abort();
  const ticket = new AbortController();
  tickets.set(area, ticket);
  signal?.addEventListener('abort', () => ticket.abort(), { once: true });
  const current = () => tickets.get(area) === ticket && !signal?.aborted;
  const draw = (data) => { fill(area, empty?.(data) || render(data)); area.dataset.geladen = 'ja'; };
  let before = null;
  if (keep && kept.has(keep) && area.dataset.geladen !== 'ja') { before = JSON.stringify(kept.get(keep)); draw(kept.get(keep)); }
  const hasContent = area.dataset.geladen === 'ja';
  let shownAt = 0;
  for (const old of area.querySelectorAll(':scope > .meldung--error, :scope > .wartet-auf-rahmen')) old.remove();
  const timer = setTimeout(() => {
    if (!current()) return;
    shownAt = Date.now();
    area.setAttribute('aria-busy', 'true');
    if (!hasContent) fill(area, placeholder());
    announce(t('Loading'));
  }, hasContent ? 1000 : 250);
  const settle = async () => {
    clearTimeout(timer);
    if (shownAt) await new Promise((r) => { setTimeout(r, Math.max(0, 250 - (Date.now() - shownAt))); });
    if (current()) area.removeAttribute('aria-busy');
    return current();
  };
  try {
    const data = await fetcher(ticket.signal);
    if (!(await settle())) return undefined;
    if (keep) kept.set(keep, data);
    if (before === null || before !== JSON.stringify(data)) draw(data);
    if (shownAt) announce(t('Loaded'));
    return data;
  } catch (error) {
    if (!(await settle()) || isAborted(error)) return undefined;
    const again = () => load(area, fetcher, { render, empty, placeholder, signal, keep });
    const box = standby(error, again) || problem(error, { retry: again });
    if (hasContent) area.prepend(box); else fill(area, box);
    return undefined;
  }
}

/**
 * Balken für messbaren Fortschritt:
 *   const p = progress({ label: 'Fotos hochladen', onCancel }); p.set(12, 50); p.set(0.4); p.fail('…')
 */
export function progress({ label, onCancel }) {
  const bar = h('progress', { max: 1, value: 0, aria: { label } });
  const count = h('span', { class: 'fortschritt__zahl' });
  const note = h('p', { class: 'fortschritt__text', role: 'status', hidden: true });
  const el = h('div', { class: 'fortschritt' }, h('div', { class: 'fortschritt__kopf' }, h('span', null, label), count), bar, note, onCancel && button({ label: t('Cancel'), small: true, onClick: () => { onCancel(); } }));
  /** part: Anteil des laufenden Stücks, 0 bis 1. Voll ist der Balken erst, wenn value es ist. */
  el.set = (value, max = 1, text, part = 0) => {
    const all = Math.min(value + part, value < max ? max - 0.01 : max);
    bar.max = max;
    bar.value = all;
    count.textContent = max === 1 ? t('{n}%', { n: Math.round(all * 100) }) : t('{value} of {max}', { value, max });
    note.hidden = !text;
    note.textContent = text || '';
  };
  el.fail = (text) => { el.classList.add('fortschritt--fehler'); note.hidden = false; note.textContent = text; };
  el.set(0);
  return el;
}

/**
 * Speicherleiste für einen Entwurf. Unsichtbar, solange nichts geändert ist.
 * "Gespeichert" erscheint nur, wenn draft.save() wirklich gelungen ist.
 *   extra: { label: 'Speichern und anzeigen', run: async () => … } läuft nur nach gelungenem Speichern
 */
export function saveBar(draft, { extra } = {}) {
  const state = h('p', { class: 'speicherleiste__stand', role: 'status' });
  const slot = h('div', { class: 'speicherleiste__fehler' });
  const save = button({ label: t('Save'), kind: 'main', busy: t('Saving'), onClick: () => draft.save() });
  const more = extra && button({ label: extra.label, busy: t('One moment'), onClick: async () => { if (await draft.save()) await extra.run(); } });
  const discard = button({ label: t('Discard'), kind: 'quiet', onClick: () => { const old = draft.discard(); undoBar({ text: t('Changes discarded'), undo: () => draft.restore(old) }); } });
  const el = h('div', { class: 'speicherleiste', role: 'region', aria: { label: t('Save') } }, slot, h('div', { class: 'speicherleiste__zeile' }, state, h('div', { class: 'speicherleiste__knoepfe' }, discard, more, save)));
  let shownError = null;
  const update = () => {
    const pending = draft.dirty || draft.saving;
    el.hidden = !(pending || draft.savedAt);
    el.classList.toggle('speicherleiste--ruhig', !pending);
    for (const b of [discard, more, save]) if (b) b.hidden = !pending;
    const text = draft.saving ? t('Saving') : draft.dirty ? t('Not saved yet') : draft.savedAt ? t('Saved at {time}', { time: clock(draft.savedAt) }) : '';
    if (state.textContent !== text) state.textContent = text;
    if (draft.error !== shownError || !pending) {
      shownError = draft.error;
      fill(slot, shownError && notice({ kind: 'error', title: t('Not saved'), text: errorText(shownError) }));
    }
  };
  draft.onChange(update);
  if (draft.restored) fill(slot, notice({ kind: 'info', text: t('Your earlier changes are still here. Save or discard them.') }));
  update();
  return el;
}

/** Rückfrage vor dem Verlassen. true = weitergehen. */
export async function askUnsaved(drafts) {
  const dialog = openDialog({
    title: t('Save changes?'),
    text: t('Not saved yet: {x1}', { x1: drafts.map((d) => d.label).join(', ') }),
    actions: (d) => [
      button({ label: t('Stay here'), kind: 'quiet', onClick: () => d.close(false) }),
      button({ label: t('Discard'), onClick: () => { for (const x of drafts) { x.discard(); x.forget(); } d.close(true); } }),
      button({ label: t('Save and continue'), kind: 'main', busy: t('Saving'), onClick: async () => { for (const x of drafts) if (!(await x.save())) throw x.error; d.close(true); } }),
    ],
  });
  return (await dialog.result) === true;
}

/** Überschrift mit Inhalt. Gruppen trennt Abstand, nicht Kasten in Kasten. */
export function section({ title, text, actions, children }) {
  const id = uid('abschnitt');
  return h('section', { class: 'abschnitt', aria: { labelledby: id } }, h('div', { class: 'abschnitt__kopf' }, h('h2', { id }, title), actions), text && h('p', { class: 'abschnitt__text' }, text), children);
}
/** Helle Fläche für zusammengehörige Felder oder Zeilen. */
export const card = (...children) => h('div', { class: 'karte' }, children);
/** Eine Gruppe "Erweitert" am Seitenende, summary zählt den Inhalt auf. Nie ineinander schachteln. */
export const disclosure = ({ title = t('Advanced'), summary, children }) => h('details', { class: 'aufklapper' }, h('summary', null, icon('chevron-right', { size: 20 }), h('span', null, h('strong', null, title), summary && h('small', null, summary))), h('div', { class: 'aufklapper__inhalt' }, children));
/** Kopiert auch über http, wo es keine Zwischenablage gibt. */
export function copyRow(label, text) {
  const id = uid('kopie');
  const input = h('input', { id, class: 'eingabe', readonly: true, value: text, on: { focus: () => input.select() } });
  const told = h('p', { class: 'feld__hinweis', role: 'status' });
  const go = button({ label: t('Copy'), icon: 'copy', onClick: () => {
    input.focus(); input.select();
    told.textContent = document.execCommand('copy') ? t('Copied.') : t('That did not work. The text is selected, copy it by hand.');
  } });
  return h('div', { class: 'feld' }, h('label', { class: 'feld__name', for: id }, label), h('div', { class: 'eingabe-reihe' }, input, go), told);
}

/** Zeile: Text links, Element rechts (end). Mit href oder onClick ist sie als Ganzes klickbar, dann kein Knopf in end. */
export function row({ title, text, icon: symbol, end, href, onClick }) {
  const tag = href ? 'a' : onClick ? 'button' : 'div';
  return h(tag, { class: 'zeile', href, type: onClick ? 'button' : undefined, on: { click: onClick } }, symbol && (symbol instanceof Node ? symbol : icon(symbol)), h('span', { class: 'zeile__text' }, h('strong', null, title), text && h('small', null, text)), end, (href || onClick) && icon('chevron-right', { size: 20 }));
}
