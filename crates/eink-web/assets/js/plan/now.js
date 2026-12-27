// "Gerade": was läuft, anhalten, etwas anderes bis zu einem Zeitpunkt zeigen.
import { can } from '../core/basis.js';
import { h, fill, icon } from '../core/dom.js';
import { choiceField, dateField, timeField } from '../core/fields.js';
import { dayTime, wallNow } from '../core/format.js';
import { editTarget, pageTitle, reasonText } from '../core/start.js';
import { onStatus, showNow, frame } from '../core/status.js';
import * as way from '../core/way.js';
import { button, notice, openDialog } from '../core/ui.js';
import { addDays, instant, showText } from './model.js';
import { pickDialog } from './pick.js';

/** "Bis wann?" -> { until: ISO | null } oder undefined bei Abbruch. */
function untilDialog(data, title, confirm) {
  const today = wallNow(data.zone);
  const later = new Date(Date.now() + 36e5);
  const kind = choiceField({
    label: 'Bis wann?', layout: 'liste', value: 'next',
    options: [
      { value: 'next', label: 'Bis der Plan das nächste Mal wechselt', text: 'Höchstens einen Tag lang' },
      { value: 'hour', label: 'Eine Stunde lang' },
      { value: 'night', label: 'Bis heute um Mitternacht' },
      { value: 'own', label: 'Bis zu einem bestimmten Zeitpunkt' },
    ],
    onChange: (v) => { own.hidden = v !== 'own'; },
  });
  const day = dateField({ label: 'Tag', value: today.date, min: today.date });
  const clock = timeField({ label: 'Uhrzeit', value: wallNow(data.zone, later).time });
  const own = h('div', { class: 'feld-paar' }, day, clock);
  own.hidden = true;
  const until = () => {
    if (kind.value === 'hour') return later.toISOString();
    if (kind.value === 'night') return instant(addDays(today.date, 1), '00:00', data.zone);
    if (kind.value === 'own') return instant(day.value, clock.value, data.zone);
    return null;
  };
  return openDialog({
    title, body: h('div', { class: 'felder' }, kind, own),
    actions: (d) => [button({ label: 'Abbrechen', onClick: () => d.close() }), button({ label: confirm, kind: 'main', onClick: () => {
      if (kind.value === 'own') {
        clock.setError(!day.value || !clock.value ? 'Bitte Tag und Uhrzeit angeben.' : Date.parse(until()) <= Date.now() ? 'Dieser Zeitpunkt ist schon vorbei.' : null);
        if (!day.value || !clock.value || Date.parse(until()) <= Date.now()) return;
      }
      d.close({ until: until() });
    } })],
  }).result;
}

export function nowCard(data, signal) {
  const text = h('div', { class: 'plan-jetzt__text' });
  const actions = h('div', { class: 'knopfreihe' });
  const progress = h('div');
  const el = h('section', { class: 'karte plan-jetzt', aria: { label: 'Gerade auf dem Rahmen' } }, text, actions, progress);

  const run = (override) => showNow(override, (s) => fill(progress, notice({ kind: s.phase === 'error' ? 'error' : s.phase === 'done' ? 'success' : 'info', text: s.text })), { signal });
  const show = async () => {
    const picked = await pickDialog(data, { title: 'Was soll der Rahmen jetzt zeigen?', ask: false, now: true, back: { slot: 'jetzt', label: 'Jetzt anzeigen bis …' } });
    if (picked) await showUntil(picked);
  };
  const showUntil = async (picked) => {
    const when = await untilDialog(data, `${showText(picked.show, data.catalog, data.plan.playlists)} zeigen`, 'Jetzt anzeigen');
    if (when) await run({ show: picked.show, until: when.until });
  };
  const pause = async () => {
    const when = await untilDialog(data, 'Dieses Bild anhalten', 'Bild anhalten');
    if (when) await run({ show: { hold: true }, until: when.until });
  };
  const draw = (status) => {
    if (!status) { fill(text, h('h2', null, 'Gerade keine Auskunft vom Rahmen')); fill(actions); return; }
    const { shown, override, next } = status;
    fill(text,
      h('h2', null, override ? icon(override.show?.hold ? 'pause' : 'clock', { size: 20 }) : null, shown ? `Gerade: ${pageTitle(shown.page, data.catalog.designs, shown.label)}` : 'Noch kein Bild'),
      shown && h('p', null, override?.show?.hold ? `Angehalten${override.until ? ` bis ${dayTime(override.until)}` : ''}. Dieses Bild bleibt stehen.` : reasonText(shown.reason, { plan: data.plan, override })),
      next && !override && h('p', { class: 'plan-leise' }, `Nächster Wechsel: ${dayTime(next.at)}, ${pageTitle(next.page, data.catalog.designs, next.label)}`));
    const edit = shown && editTarget(shown.page, data.catalog.designs);
    fill(actions, can('POST /api/show_now') && [
      override && button({ label: 'Zurück zum Plan', icon: 'play', onClick: () => run(null) }),
      edit && button(edit),
      button({ label: 'Jetzt anzeigen bis …', icon: 'clock', onClick: show }),
      !override && shown && button({ label: 'Anhalten', icon: 'pause', onClick: pause })]);
  };
  signal.addEventListener('abort', onStatus(draw), { once: true });
  draw(frame.status);
  const made = way.take('jetzt');
  if (made) showUntil(made);
  return el;
}
