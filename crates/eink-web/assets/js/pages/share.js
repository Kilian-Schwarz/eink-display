// Eine Seite als Datei speichern und wieder einlesen.
import { api, url } from '../core/api.js';
import { fill, h } from '../core/dom.js';
import { filePicker, switchField } from '../core/fields.js';
import { plural } from '../core/format.js';
import { panelView, renderPage } from '../core/panel.js';
import { button, load, notice, openDialog, problem, skeleton, spinner } from '../core/ui.js';

const sentence = (list) => (list.length > 1 ? `${list.slice(0, -1).join(', ')} und ${list.at(-1)}` : list[0] || '');

/** Sagt, was in die Datei kommt, und speichert sie. */
export async function saveAsFile({ id, name }, { signal } = {}) {
  let private_ = false;
  const area = h('div', { class: 'stapel' });
  const link = button({ label: 'Datei speichern', icon: 'download', kind: 'main', href: '#' });
  link.setAttribute('download', '');
  const dialog = openDialog({ title: `„${name}“ als Datei speichern`, body: area, actions: (d) => [button({ label: 'Schließen', onClick: () => d.close() }), link] });
  const draw = () => {
    link.href = `${url`/api/designs/${id}/file`}?private=${private_ ? 1 : 0}`;
    return load(area, (s) => api.get(`${url`/api/designs/${id}/file/info`}?private=${private_ ? 1 : 0}`, { signal: s }), {
      signal, placeholder: () => skeleton('zeilen', 3),
      render: (info) => {
        const content = ['die Seite mit ihrem Aufbau' + (info.text ? ' und allen Texten, Namen und Ereignissen, die du eingetragen hast' : ''),
          info.photos > 0 && plural(info.photos, 'Foto', 'Fotos') + ' (ohne Aufnahmeort und Bildunterschrift)',
          info.fonts.length > 0 && `${info.fonts.length === 1 ? 'die Schrift' : 'die Schriften'} ${info.fonts.join(', ')}`,
          private_ && info.private.length > 0 && sentence(info.private)].filter(Boolean);
        const private_switch = info.private.length > 0 && switchField({ label: 'Private Angaben mitgeben', hint: `Auf der Seite stehen ${sentence(info.private)}. Nur einschalten, wenn die Datei bei dir bleibt.`, value: private_, onChange: (v) => { private_ = v; draw(); } });
        return [h('p', null, h('strong', null, 'In der Datei steht:')), h('ul', { class: 'liste-punkte' }, content.map((x) => h('li', null, x))),
          h('p', null, info.private.length && !private_ ? `Nicht dabei: ${sentence(info.private)}. Dein Zugang zu Home Assistant ist nie dabei.` : 'Dein Zugang zu Home Assistant und dein Passwort sind nie dabei.'),
          info.notes.map((text) => notice({ kind: 'info', text })), private_switch];
      },
    });
  };
  await draw();
  await dialog.result;
}

const GAPS = {
  calendar: 'deinen Kalender', hass: 'die Verbindung zu Home Assistant (unter Gerät)', devices: 'die Geräte aus Home Assistant',
  place: 'deinen Ort (unter Gerät)', feed: 'die Adresse der Nachrichtenseite', date: 'das Datum des Countdowns', url: 'die Adresse für den Wert aus dem Internet', wifi: 'WLAN-Name und Passwort für den Code',
};
const send = (path, file, signal) => { const form = new FormData(); form.append('file', file, 'seite.rahmenseite'); return api.upload(path, form, { signal, stall: 180000 }); };

/** Datei aussuchen, ansehen, übernehmen. open(id) öffnet die neue Seite. */
export async function readFromFile({ signal, open, done }) {
  const area = h('div', { class: 'stapel' });
  const dialog = openDialog({ title: 'Seite aus einer Datei einlesen', body: area, wide: true });
  const urls = [];
  const clear = () => { for (const u of urls.splice(0)) URL.revokeObjectURL(u); };
  const pick = (error) => fill(area,
    h('p', null, 'Wähle eine Datei, die mit „Als Datei speichern“ entstanden ist, auch von einem anderen Rahmen. Vor dem Übernehmen siehst du, was darin steckt.'),
    error && problem(error),
    filePicker({ label: 'Datei aussuchen', icon: 'upload', accept: '.rahmenseite,.tar,application/x-tar', onFiles: ([file]) => preview(file) }));
  const preview = async (file) => {
    fill(area, spinner('Die Datei wird geprüft'));
    let private_ = false;
    let home = false;
    let info;
    try { info = await send('/api/page-file/check?private=0', file, signal); } catch (error) { pick(error); return; }
    clear();
    const view = panelView({ alt: `Vorschau der Seite „${info.design.name}“` });
    const photos = info.photos.map((p) => { const u = URL.createObjectURL(file.slice(p.offset, p.offset + p.size, p.png ? 'image/png' : 'image/jpeg')); urls.push(u); return { u, existing: p.existing }; });
    const fresh = photos.filter((p) => !p.existing).length;
    const fonts = info.fonts.filter((f) => !f.existing).length;
    const comes = ['eine neue Seite. Deine vorhandenen Seiten bleiben, wie sie sind.',
      fresh > 0 && plural(fresh, 'neues Foto', 'neue Fotos'),
      photos.length - fresh > 0 && `${plural(photos.length - fresh, 'Foto ist', 'Fotos sind')} schon da und ${photos.length - fresh === 1 ? 'wird' : 'werden'} nicht noch einmal gespeichert`,
      fonts > 0 && plural(fonts, 'neue Schrift', 'neue Schriften')].filter(Boolean);
    const take = button({ label: 'Seite übernehmen', kind: 'main', busy: 'Wird übernommen', onClick: async () => {
      const made = await send(`/api/page-file/import?private=${private_ ? 1 : 0}&home=${private_ && home ? 1 : 0}`, file, signal);
      done?.();
      finished(made);
    } });
    const homeSwitch = info.home.length > 0 && h('div', { class: 'stapel', hidden: true },
      notice({ kind: 'warning', title: 'Die Datei enthält Adressen aus einem Heimnetz', text: `${info.home.join(', ')}. Der Rahmen würde sie bei dir zu Hause regelmäßig abrufen. Ohne deine Zustimmung bleiben sie leer.` }),
      switchField({ label: 'Diese Adressen abrufen', hint: 'Nur einschalten, wenn du sie kennst.', value: false, onChange: (v) => { home = v; } }));
    fill(area,
      h('h3', null, info.design.name), view,
      h('p', { class: 'feld__hinweis' }, fresh > 0 ? 'Fotos, die dieser Rahmen noch nicht hat, fehlen im Vorschaubild. Du siehst sie darunter.' : 'So sieht die Seite auf diesem Rahmen aus.'),
      photos.length > 0 && h('ul', { class: 'pages-dateifotos', aria: { label: 'Fotos in der Datei' } }, photos.map((p) => h('li', null, h('img', { src: p.u, alt: p.existing ? 'Foto, schon vorhanden' : 'Neues Foto' }), h('small', null, p.existing ? 'schon da' : 'neu')))),
      h('p', null, h('strong', null, 'Es kommt dazu:')), h('ul', { class: 'liste-punkte' }, comes.map((x) => h('li', null, x))),
      info.private.length > 0 && switchField({ label: 'Private Angaben aus der Datei übernehmen', hint: `Die Datei enthält ${sentence(info.private)}. Schalte das nur ein, wenn die Datei von dir stammt oder du der Person vertraust.`, value: false, onChange: (v) => { private_ = v; if (homeSwitch) homeSwitch.hidden = !v; } }), homeSwitch,
      h('div', { class: 'knopfreihe' }, take, button({ label: 'Andere Datei', onClick: () => { clear(); pick(); } })));
    try { await view.show(await renderPage({ inline: info.design }, { clientId: 'datei', signal })); } catch (error) { if (error.kind !== 'aborted' && error.status !== 409) view.replaceWith(notice({ kind: 'warning', text: `Die Vorschau klappt gerade nicht. ${error.message}` })); }
  };
  const finished = (made) => {
    clear();
    const gaps = made.missing.map((g) => GAPS[g]).filter(Boolean);
    fill(area,
      notice({ kind: 'success', title: 'Übernommen', text: `Die Seite heißt „${made.name}“.` }),
      gaps.length > 0 && notice({ kind: 'warning', title: 'Damit alles zu sehen ist, fehlt noch:', text: `${sentence(gaps)}.` }),
      h('div', { class: 'knopfreihe' }, button({ label: gaps.length ? 'Seite öffnen und ergänzen' : 'Seite öffnen', kind: 'main', onClick: () => { dialog.close(); open(made.id); } }), button({ label: 'Fertig', onClick: () => dialog.close() })));
  };
  pick();
  await dialog.result;
  clear();
}
