// Prüft den Fotobereich im Browser gegen den Entwicklungsserver, in WebKit und Chromium, hell und dunkel, in Handygröße.
//
//   node dev/server.mjs 4312 &
//   PLAYWRIGHT=<ordner>/node_modules/playwright [WEBKIT=<programm>] node dev/fotobereich.cjs [port] [bilderordner]
//
// ALT=<ordner> liefert js/ und css/ von dort statt vom Server: So zeigt sich, ob eine Prüfung ohne die Korrektur wirklich scheitert.
const fs = require('node:fs'); const path = require('node:path');
const { chromium, webkit } = require(process.env.PLAYWRIGHT || 'playwright');
const [port = '4312', shots] = process.argv.slice(2);
const BASE = `http://127.0.0.1:${port}`;
const ONLY = process.env.NUR; const ALT = process.env.ALT;
const TYPES = { '.js': 'text/javascript', '.css': 'text/css' };
let bad = 0; let good = 0;
let where = '';
const check = (name, ok, more = '') => { if (ok) good++; else bad++; console.log(ok ? 'gut  ' : 'FEHLT', where, name, ok ? '' : more); };
const wait = (ms) => new Promise((r) => { setTimeout(r, ms); });
const picture = (n = 1) => ({ name: `neu-${n}.jpg`, mimeType: 'image/jpeg', buffer: fs.readFileSync(path.join(__dirname, `bilder/foto-${n}.jpg`)) });
const broken = { name: 'kaputt.jpg', mimeType: 'image/jpeg', buffer: Buffer.from('das ist kein Foto, nur Text') };

/** Punkt, an dem etwas liegt: Gehört das Oberste dort zu sel? */
const topIs = (page, x, y, sel) => page.evaluate(([px, py, s]) => !!document.elementFromPoint(px, py)?.closest(s), [x, y, sel]);
const upload = (page, files, box = 'body') => page.locator(`${box} .fotoquelle input[type=file]`).first().setInputFiles(files);
const panel = (box) => `${box} .photos-warteschlange`;
const slideshow = async (page) => { await page.getByRole('button', { name: 'Neue Diashow' }).first().click(); await page.locator('dialog .kachel').first().waitFor(); };
const closeDialog = (page) => page.locator('dialog[open] .dialog__kopf button').last().click();

const CASES = {
  /** Fehler 3: Kästchen unter Kopf und Fußleiste, leer erkennbar. */
  async kaestchen(page) {
    await page.goto(`${BASE}/designer#fotos`);
    await slideshow(page);
    await page.locator('dialog .kachel[data-id="eigene"] button').click();
    await page.locator('dialog .photos-auswahl input').first().waitFor();
    const { foot, wrong, seen } = await page.evaluate(async () => {
      const dialog = document.querySelector('dialog[open]');
      const out = { foot: 0, wrong: [], seen: 0 };
      for (let y = 0; y <= dialog.scrollHeight; y += 13) {
        dialog.scrollTop = y;
        await new Promise((r) => { requestAnimationFrame(r); });
        const bars = ['.dialog__fuss', '.dialog__kopf'].map((s) => [s, dialog.querySelector(s).getBoundingClientRect()]);
        for (const box of dialog.querySelectorAll('.photos-auswahl input')) {
          const r = box.getBoundingClientRect(); const [cx, cy] = [r.left + r.width / 2, r.top + r.height / 2];
          for (const [s, b] of bars) if (cy > b.top + 2 && cy < b.bottom - 2) { out.foot++; if (!document.elementFromPoint(cx, cy)?.closest(s)) out.wrong.push(`${s} ${Math.round(cy)}`); }
        }
        out.seen++;
      }
      return out;
    });
    check('Kästchen lagen beim Rollen unter Kopf und Fußleiste', foot > 10, `${foot} von ${seen}`);
    check('kein Kästchen liegt über Kopf oder Fußleiste', !wrong.length, `${wrong.length}: ${wrong.slice(0, 3)}`);
    await page.locator('dialog .photos-auswahl input').nth(1).check();
    const looks = await page.evaluate(() => [...document.querySelectorAll('dialog .photos-auswahl input')].slice(0, 2).map((b) => { const c = getComputedStyle(b); return { native: c.appearance !== 'none', bg: c.backgroundColor, border: c.borderTopColor, width: b.getBoundingClientRect().width }; }));
    const light = (c) => { const [r, g, b] = (c.match(/[\d.]+/g) || [0, 0, 0]).map(Number); return (r * 299 + g * 587 + b * 114) / 1000; };
    check('leeres Kästchen ist hell gefüllt und dunkel umrandet', !looks[0].native && light(looks[0].bg) > 200 && light(looks[0].border) < 140, JSON.stringify(looks[0]));
    check('angekreuztes sieht anders aus als ein leeres', looks[0].bg !== looks[1].bg, JSON.stringify(looks));
    if (shots) {
      // Eine Reihe halb unter der Fußleiste: Dort schwebten die Kästchen.
      await page.evaluate(() => { const d = document.querySelector('dialog[open]'); d.scrollTop = 0; const row = [...d.querySelectorAll('.photos-auswahl input')].at(-1).getBoundingClientRect(); d.scrollTop = row.top - d.querySelector('.dialog__fuss').getBoundingClientRect().top - 8; });
      await wait(200);
      await page.screenshot({ path: `${shots}/${where.replace(/\W+/g, '-')}.png` });
    }
  },
  /** Dieselbe Auswahl in der Übersicht der Fotos: Kreise auf den Kacheln. */
  async kreise(page) {
    await page.goto(`${BASE}/designer#fotos`);
    await page.locator('.kachel__wahl input').first().waitFor();
    await page.locator('.kachel__wahl input').nth(1).check();
    const c = await page.evaluate(() => [...document.querySelectorAll('.kachel__wahl span')].slice(0, 2).map((x) => getComputedStyle(x).backgroundColor));
    const light = (x) => { const [r, g, b] = x.match(/[\d.]+/g).map(Number); return (r * 299 + g * 587 + b * 114) / 1000; };
    check('leerer Kreis ist hell', light(c[0]) > 200, c[0]);
    check('gewählter Kreis sieht anders aus', c[0] !== c[1], String(c));
    if (shots) { await page.locator('.kachel__wahl').first().scrollIntoViewIfNeeded(); await page.screenshot({ path: `${shots}/${where.replace(/\W+/g, '-')}.png` }); }
  },
  /** Fehler 2: Die fertige Liste gehört zu ihrem Fenster. */
  async liste(page) {
    await page.goto(`${BASE}/designer#fotos`);
    await slideshow(page);
    await upload(page, [picture(1)], 'dialog');
    await page.locator('dialog .photos-warteschlange .meldung--success').waitFor();
    check('das Fenster selbst sagt, dass das Foto da ist', await page.locator(panel('dialog')).isVisible());
    await wait(2200); // Hinweise gelesen
    await closeDialog(page);
    await page.getByRole('button', { name: 'Auswahl verwerfen' }).click();
    await wait(100);
    check('die Seite darunter zeigt die Liste des Dialogs nicht', !(await page.locator(panel('main')).isVisible()));
    await slideshow(page);
    check('das neu geöffnete Fenster zeigt sie auch nicht', !(await page.locator(panel('dialog')).isVisible()));
    await closeDialog(page);
    // Umgekehrt: Die Liste der Seite bleibt auf der Seite.
    await upload(page, [picture(2)], 'main');
    await page.locator('main .photos-warteschlange .meldung--success').waitFor();
    await wait(2200);
    await slideshow(page);
    check('ein Dialog zeigt die fertige Liste der Seite nicht', !(await page.locator(panel('dialog')).isVisible()));
    await closeDialog(page);
    check('die Seite zeigt ihre eigene Liste weiter', await page.locator(panel('main')).isVisible());
    await page.goto(`${BASE}/designer#start`); await page.goto(`${BASE}/designer#fotos`);
    await page.locator('main .kachel').first().waitFor();
    check('nach dem Bereichswechsel ist die fertige Liste weg', !(await page.locator(panel('main')).isVisible()));
  },
  /** Hinweise zum Foto erscheinen einmal, auch wenn das Fenster vor dem Ende zuging. */
  async hinweis(page) {
    await page.route('**/api/photos', async (r) => { if (r.request().method() !== 'POST') return r.fallback(); await wait(1200); return r.fallback(); });
    await page.goto(`${BASE}/designer#start`);
    await slideshow(page);
    await upload(page, [picture(1)], 'dialog');
    await wait(300);
    await closeDialog(page);
    await wait(2500);
    await slideshow(page);
    const box = page.locator(panel('dialog'));
    check('das nächste Fenster zeigt den Hinweis', (await box.isVisible()) && /unscharf|klein/.test(await box.innerText()));
    check('ohne so zu tun, als wäre hier hochgeladen worden', !(await box.locator('.meldung--success').count()) && (await box.innerText()).includes('letzten Hochladen'));
    if (shots) await box.screenshot({ path: `${shots}/${where.replace(/\W+/g, '-')}.png` });
    await wait(2200);
    await closeDialog(page);
    await slideshow(page);
    check('danach nicht noch einmal', !(await box.isVisible()));
  },
  /** Die Auswahlleiste liegt nie unter dem Menü und nie auf dem angetippten Foto. */
  async leiste(page) {
    await page.goto(`${BASE}/designer#fotos`);
    await page.locator('.kachel__wahl input').first().waitFor();
    // Die erste Reihe schaut gerade so unten herein.
    await page.evaluate(() => { const y = document.querySelector('.kachel').getBoundingClientRect().top; scrollBy(0, y - (innerHeight - 180)); });
    await wait(200);
    await page.locator('.kachel__wahl').first().tap();
    const look = () => page.evaluate(() => { const r = (s) => document.querySelector(s).getBoundingClientRect(); return { bar: r('.auswahlleiste').bottom, top: r('.auswahlleiste').top, menu: r('.haupt').top, tile: r('.kachel--gewaehlt').bottom, bild: r('.kachel--gewaehlt').top }; });
    await wait(900);
    const a = await look();
    check('Leiste steht über dem Menü', a.bar <= a.menu, JSON.stringify(a));
    check('das gewählte Foto bleibt frei', a.tile <= a.top && a.bild >= 0, JSON.stringify(a));
    await page.evaluate(() => scrollTo(0, 0)); await wait(200);
    check('auch ganz oben auf der Seite', (await look()).bar <= a.menu, JSON.stringify(await look()));
    await page.evaluate(() => scrollTo(0, document.body.scrollHeight)); await wait(200);
    const end = await page.evaluate(() => [[...document.querySelectorAll('.kachel')].at(-1).getBoundingClientRect().bottom, document.querySelector('.auswahlleiste').getBoundingClientRect().top]);
    check('am Ende verdeckt sie kein Foto', end[0] <= end[1], String(end));
  },
  /** Kein Punkt und kein Kästchen kommt vom Browser, auf keiner Seite. */
  async punkte(page) {
    for (const hash of ['#fotos/bild/beispiel-3.jpg', '#geraet', '#geraet/ruhezeit', '#plan/neu', '#seiten']) {
      await page.goto(`${BASE}/designer${hash}`); await wait(700);
      const left = await page.evaluate(() => [...document.querySelectorAll('input[type=radio], input[type=checkbox]')].filter((i) => getComputedStyle(i).appearance !== 'none' && getComputedStyle(i).opacity !== '0').map((i) => i.closest('label')?.className || i.className));
      check(`${hash}: alles selbst gezeichnet`, !left.length, String(left));
    }
    await page.goto(`${BASE}/designer#fotos/bild/beispiel-3.jpg`);
    await page.locator('.wahl__punkt input').first().waitFor();
    if (shots) await page.locator('.wahl').first().screenshot({ path: `${shots}/${where.replace(/\W+/g, '-')}.png` });
  },
  /** Die Upload-Liste bleibt dicht: keine große leere Fläche zwischen ihren Teilen. */
  async abstand(page) {
    await page.goto(`${BASE}/designer#fotos`);
    await slideshow(page);
    await upload(page, [picture(1), picture(2)], 'dialog');
    await page.locator('dialog .photos-warteschlange .meldung--success').waitFor();
    const parts = await page.evaluate(() => {
      const d = document.querySelector('dialog'); const r = (s) => d.querySelector(s).getBoundingClientRect();
      const text = (el) => { const x = document.createRange(); x.selectNodeContents(el); return x.getBoundingClientRect(); };
      const close = text(d.querySelector('.photos-warteschlange .knopfreihe .knopf span'));
      return { closeGap: close.top - r('.photos-warteschlange .meldung--success').bottom, whole: r('.photos-warteschlange').height, rows: [...d.querySelectorAll('.photos-warteschlange .photos-zeile')].reduce((n, x) => n + x.getBoundingClientRect().height, 0) };
    });
    check('„Liste schließen“ steht dicht unter der Meldung', parts.closeGap < 24, JSON.stringify(parts));
    check('Rahmen um die Zeilen bleibt klein', parts.whole - parts.rows < 200, JSON.stringify(parts));
    if (shots) { await page.locator('dialog .photos-warteschlange').evaluate((e) => { const d = e.closest('dialog'); d.scrollTop = 0; d.scrollTop = e.getBoundingClientRect().top - d.getBoundingClientRect().top - 90; }); await wait(200); await page.screenshot({ path: `${shots}/${where.replace(/\W+/g, '-')}.png` }); }
  },
  /** Ein einzelnes Foto: Der Balken wächst mit, voll ist er erst, wenn es gespeichert ist. */
  async prozent(page) {
    await page.addInitScript(() => {
      const send = XMLHttpRequest.prototype.send;
      XMLHttpRequest.prototype.send = function later(body) { if (!(body instanceof FormData)) return send.call(this, body); const step = (loaded) => this.upload.dispatchEvent(new ProgressEvent('progress', { lengthComputable: true, loaded, total: 100 })); setTimeout(step, 100, 40); setTimeout(step, 900, 100); setTimeout(() => send.call(this, body), 1800); return undefined; };
    });
    await page.goto(`${BASE}/designer#fotos`);
    await upload(page, [picture(1)], 'main');
    const number = page.locator('main .photos-warteschlange .fortschritt__zahl');
    await page.waitForFunction(() => document.querySelector('main .fortschritt__zahl')?.textContent.includes('40')).catch(() => {});
    check('zeigt den Anteil des laufenden Fotos', /40/.test(await number.textContent()), await number.textContent());
    await wait(900);
    check('nicht 100, solange es noch nicht gespeichert ist', /99/.test(await number.textContent()), await number.textContent());
    await page.locator('main .photos-warteschlange .meldung--success').waitFor();
  },
  /** Ein fertiges Foto schließt das offene Menü des Albums nicht. */
  async albumMenue(page) {
    await page.route('**/api/photos', async (r) => { if (r.request().method() !== 'POST') return r.fallback(); await wait(1200); return r.fallback(); });
    await page.goto(`${BASE}/designer#fotos/album/a-urlaub`);
    const more = page.getByRole('button', { name: 'Album ändern' }); await more.waitFor();
    await upload(page, [picture(2)], 'main');
    await more.click();
    await page.locator('main .photos-warteschlange .meldung--success').waitFor();
    await wait(1200);
    const open = page.locator('.menue:popover-open');
    check('Menü ist nach dem Hochladen noch offen', await open.count() === 1);
    await page.getByRole('menuitem', { name: 'Umbenennen' }).click();
    check('und tut, was darauf steht', await page.locator('dialog[open]').getByRole('button', { name: 'Namen speichern' }).isVisible());
  },
  /** Laufendes und Gescheitertes bleibt sichtbar, egal in welchem Fenster. */
  async laeuft(page) {
    let slow = 1500;
    await page.route('**/api/photos', async (r) => { if (r.request().method() !== 'POST') return r.fallback(); await wait(slow); return r.fallback(); });
    await page.goto(`${BASE}/designer#fotos`);
    await slideshow(page);
    await upload(page, [picture(1), broken, picture(3)], 'dialog');
    await wait(300);
    await closeDialog(page);
    const sure = page.getByRole('button', { name: 'Auswahl verwerfen' });
    if (await sure.isVisible()) await sure.click();
    check('laufender Upload steht auch auf der Seite', await page.locator(panel('main')).isVisible());
    await slideshow(page);
    check('und im nächsten Fenster', await page.locator(panel('dialog')).isVisible());
    await page.locator('dialog .photos-warteschlange .meldung--error').waitFor({ timeout: 15000 });
    await closeDialog(page);
    await wait(100);
    check('ein Fehlschlag bleibt stehen', await page.locator('main .photos-warteschlange .meldung--error').isVisible());
    await page.goto(`${BASE}/designer#start`); await page.goto(`${BASE}/designer#fotos`);
    await page.locator('main .photos-warteschlange .photos-zeile--fehler').waitFor({ timeout: 3000 }).catch(() => {});
    check('auch nach dem Bereichswechsel, mit Namen', (await page.locator('main .photos-warteschlange').innerText()).includes('kaputt'));
    slow = 0;
    await upload(page, [picture(4)], 'main');
    await page.locator('main .photos-warteschlange .photos-zeile--fehler').waitFor();
    await wait(600);
    check('ein neuer Upload löscht den Fehlschlag nicht', (await page.locator('main .photos-warteschlange').innerText()).includes('kaputt'));
    await page.getByRole('button', { name: 'Liste schließen' }).click();
    check('„Liste schließen“ räumt auf', !(await page.locator(panel('main')).isVisible()));
  },
  /** Abbrechen, Netz weg, weiter. */
  async abbruch(page) {
    let mode = 'slow'; let posts = 0;
    await page.route('**/api/photos', async (r) => { if (r.request().method() !== 'POST') return r.fallback(); posts++; if (mode === 'weg') return r.abort(); if (mode === 'slow') await wait(1200); return r.fallback().catch(() => {}); });
    await page.goto(`${BASE}/designer#fotos`);
    await page.locator('main .kachel').first().waitFor();
    await upload(page, [picture(1), picture(2), picture(3)], 'main');
    await wait(500);
    await page.getByRole('button', { name: /Restliche abbrechen/ }).first().click();
    await wait(1800);
    check('nach dem Abbrechen wird nichts mehr geschickt', posts <= 1, `${posts}`);
    check('und keine Liste bleibt hängen', !(await page.locator(panel('main')).isVisible()));
    mode = 'weg';
    await upload(page, [picture(1), picture(2), picture(3), picture(4)], 'main');
    await page.locator('main .photos-warteschlange .meldung--warning').waitFor({ timeout: 15000 });
    mode = 'gut';
    await page.getByRole('button', { name: 'Weiter hochladen' }).click();
    await page.locator('main .photos-warteschlange .meldung--success').waitFor({ timeout: 15000 });
    check('nach dem Netzausfall kommen alle vier an', (await page.locator('main .photos-warteschlange .meldung--success').innerText()).includes('4'));
  },
  /** Ein Fehler beim Knopf in der Fußleiste muss zu sehen sein, auch wenn der Dialog weit oben steht. */
  async fehlerAmFuss(page) {
    await page.route('**/api/photos/bulk', (r) => r.fulfill({ status: 500, contentType: 'application/json', body: '{"message":"internal error"}' }));
    await page.goto(`${BASE}/designer#fotos/album/a-urlaub`);
    await page.getByRole('button', { name: 'Vorhandene Fotos wählen' }).click();
    const box = page.locator('dialog .photos-auswahl input').first();
    await box.check();
    // Viele Fotos: Der Dialog rollt.
    await page.evaluate(() => { const g = document.querySelector('dialog .photos-auswahl'); g.style.minHeight = '3000px'; document.querySelector('dialog').scrollTop = 0; });
    await page.locator('dialog .dialog__fuss .knopf--main').click();
    await page.locator('dialog .meldung--error').waitFor({ state: 'attached' });
    await wait(500);
    const seen = await page.evaluate(() => { const r = document.querySelector('dialog .meldung--error').getBoundingClientRect(); const d = document.querySelector('dialog').getBoundingClientRect(); return r.top >= d.top && r.bottom <= d.bottom + 1; });
    check('der Fehler ist zu sehen', seen);
    check('die Auswahl bleibt dabei', await box.isChecked());
  },
  /** Häkchen bei den Alben gehen nicht verloren, wenn dabei ein neues Album entsteht. */
  async albumHaken(page) {
    await page.goto(`${BASE}/designer#fotos/bild/beispiel-3.jpg`);
    await page.getByRole('button', { name: 'Alben wählen' }).click();
    const box = page.locator('dialog input.haken').first();
    const before = await box.isChecked();
    await box.click();
    await page.getByRole('button', { name: 'Neues Album mit diesem Foto' }).click();
    await page.locator('dialog form input').fill('Garten');
    await page.getByRole('button', { name: 'Album anlegen' }).click();
    await page.locator('dialog form').waitFor({ state: 'detached' });
    await wait(300);
    const open = page.getByRole('button', { name: 'Auswahl speichern' });
    if (await open.isVisible()) { await open.click(); await wait(300); }
    const albums = await (await fetch(`${BASE}/api/albums`)).json();
    check('das neue Album enthält das Foto', !!albums.find((a) => a.name === 'Garten')?.photos.includes('beispiel-3.jpg'));
    check('das Häkchen von vorher gilt', albums[0].photos.includes('beispiel-3.jpg') === !before, JSON.stringify(albums[0].photos));
  },
  /** Text im Bild: während des Speicherns weitergetippt, dann den Bereich gewechselt. */
  async weitertippen(page) {
    const sent = [];
    await page.route('**/api/photos/beispiel-3.jpg', async (r) => { if (r.request().method() !== 'PATCH') return r.fallback(); sent.push(r.request().postDataJSON().caption); await wait(900); return r.fallback(); });
    await page.goto(`${BASE}/designer#fotos/bild/beispiel-3.jpg`);
    const field = page.getByLabel('Text im Bild');
    await field.fill('Erster');
    await page.locator('.speicherleiste .knopf--main').click();
    await field.fill('Erster und Zweiter');
    await page.evaluate(() => { location.hash = '#start'; });
    await page.locator('dialog .knopf--main').click();
    await page.locator('dialog').waitFor({ state: 'detached', timeout: 8000 });
    await wait(300);
    check('gespeichert ist, was zuletzt dastand', sent.at(-1) === 'Erster und Zweiter', JSON.stringify(sent));
  },
  /** Ein Neuladen, das länger braucht als das nächste, darf die Liste nicht zurückdrehen. */
  async alteAntwort(page) {
    let hold = false;
    await page.route(/\/api\/photos\?.*hidden=false/, async (r) => { if (!hold) return r.fallback(); hold = false; const old = await r.fetch(); await wait(2500); return r.fulfill({ response: old }); });
    await page.goto(`${BASE}/designer#fotos`);
    await page.locator('main .kachel').first().waitFor();
    hold = true;
    await upload(page, [picture(5)], 'main'); // lädt neu und hängt
    await wait(1200);
    const box = page.locator('.kachel__wahl input').nth(2);
    const id = await page.locator('.kachel').nth(2).getAttribute('data-id');
    await box.check({ force: true });
    await page.locator('.auswahlleiste').getByRole('button', { name: 'In den Papierkorb' }).click();
    await page.locator(`.kachel[data-id="${id}"]`).waitFor({ state: 'detached', timeout: 8000 });
    await wait(3000);
    check('das weggelegte Foto kommt nicht wieder', !(await page.locator(`.kachel[data-id="${id}"]`).count()));
  },
  /** Regal: Während „alle Fotos“ nachlädt, ein Album gewählt. */
  async regal(page) {
    const list = (n, from) => Array.from({ length: n }, (_, i) => ({ id: `f${from + i}.jpg`, title: `Bild ${from + i}`, added: '2026-12-01T10:00:00Z', size: 1000, here: false, width: 800, height: 480 }));
    await page.route(/\/api\/frames\/[^/]+\/shelf\/(photos|albums)\?/, async (r) => {
      const q = new URL(r.request().url()); const n = Number(q.searchParams.get('page'));
      const say = (x) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(x) });
      if (q.pathname.endsWith('albums')) return say({ list: [{ id: 'a1', title: 'Garten', count: 2 }], total: 1, page: 0, pages: 1, name: 'Flur', room: 1e9 });
      if (q.searchParams.get('album')) return say({ list: list(2, 900), total: 2, page: 0, pages: 1, name: 'Flur', room: 1e9 });
      if (n) await wait(1500);
      return say({ list: list(20, n * 20), total: 60, page: n, pages: 3, name: 'Flur', room: 1e9 });
    });
    await page.goto(`${BASE}/designer#fotos/rahmen/00000000000000bb`);
    await page.locator('.photos-regal .kachel').first().waitFor();
    await page.evaluate(() => scrollTo(0, document.body.scrollHeight));
    await wait(300);
    await page.getByRole('button', { name: /Garten/ }).click();
    await wait(3000);
    check('das Album zeigt nur seine zwei Fotos', await page.locator('.photos-regal .kachel').count() === 2, `${await page.locator('.photos-regal .kachel').count()}`);
  },
  /** Zahlenfeld: Ein Tippen auf einen Knopf, der den Fokus nicht nimmt, darf die getippte Zahl nicht übergehen. */
  async zahl(page) {
    await page.goto(`${BASE}/designer#fotos`);
    await page.evaluate(async () => {
      const { numberField } = await import('/static/js/core/fields.js');
      const out = window.probe = { told: [] };
      const f = numberField({ label: 'Preis', min: 5, max: 200, step: 0.1, value: 30, onChange: (v) => out.told.push(v) });
      const go = document.createElement('button'); go.textContent = 'Los'; go.id = 'los';
      go.addEventListener('mousedown', (e) => e.preventDefault()); // so verhält sich ein Knopf in Safari am iPhone
      go.addEventListener('click', () => { out.value = f.value; });
      const box = document.createElement('dialog'); box.append(f, go); document.body.append(box); box.showModal();
      f.input.id = 'zahl';
    });
    await page.locator('#zahl').fill('');
    await page.locator('#zahl').pressSequentially('34,5');
    check('halb Getipptes wird nicht umgeschrieben', await page.locator('#zahl').inputValue() === '34,5');
    await page.locator('#los').tap();
    const got = await page.evaluate(() => window.probe);
    check('der Knopf sieht die getippte Zahl', got.value === 34.5, JSON.stringify(got));
    await page.locator('#zahl').blur();
    check('gemeldet wird sie einmal', (await page.evaluate(() => window.probe.told)).join() === '34.5', JSON.stringify(await page.evaluate(() => window.probe.told)));
  },
  /** Uhrzeit geleert und weggegangen: Es wird gefragt, statt die Eingabe fallen zu lassen; Speichern sagt, was fehlt. */
  async uhrzeit(page) {
    const plan = await (await fetch(`${BASE}/api/plan`)).json();
    const entry = plan.plan.entries.find((e) => e.when.time);
    await page.goto(`${BASE}/designer#plan/${encodeURIComponent(entry.id)}`);
    const from = page.locator('input[type=time]').first();
    await from.waitFor();
    await from.fill('');
    await page.evaluate(() => { location.hash = '#start'; });
    await wait(400);
    check('beim Verlassen kommt die Rückfrage', await page.locator('dialog[open]').isVisible());
    if (!(await page.locator('dialog[open]').isVisible())) return;
    await page.locator('dialog').getByRole('button', { name: 'Hier bleiben' }).click();
    check('das Feld ist noch leer', await from.inputValue() === '');
    await page.locator('.speicherleiste .knopf--main').click();
    await wait(400);
    check('Speichern nennt das Fehlende', /Beginn|Anfang|Ende/.test(await page.locator('main .feld__fehler:visible, main .meldung--error').allInnerTexts().then((x) => x.join())));
    const after = await (await fetch(`${BASE}/api/plan`)).json();
    check('und speichert nichts Halbes', JSON.stringify(after.plan) === JSON.stringify(plan.plan));
  },
  /** Regal: Was während des Absendens angetippt wird, bleibt ausgewählt. */
  async regalAuswahl(page) {
    const list = Array.from({ length: 4 }, (_, i) => ({ id: `f${i}.jpg`, title: `Bild ${i}`, added: '2026-12-01T10:00:00Z', size: 1000, here: false, width: 800, height: 480 }));
    await page.route(/\/api\/frames\/[^/]+\/shelf\/photos\?/, (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ list, total: 4, page: 0, pages: 1, name: 'Flur', room: 1e9 }) }));
    const none = { nr: 1, state: 'done', id: '00000000000000bb', name: 'Flur', what: 'photos', total: 1, done: 1, added: ['x.jpg'], here: 0, failed: 0, gaps: [] };
    await page.route(/\/api\/frames\/[^/]+\/take$/, async (r) => { await wait(800); return r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(none) }); });
    await page.goto(`${BASE}/designer#fotos/rahmen/00000000000000bb`);
    const tiles = page.locator('.photos-regal .kachel__knopf');
    await tiles.nth(0).tap();
    await page.locator('.photos-uebernehmen .knopf--main').tap();
    await tiles.nth(1).tap();
    await wait(1500);
    check('das später Angetippte bleibt ausgewählt', await tiles.nth(1).getAttribute('aria-pressed') === 'true' && await tiles.nth(0).getAttribute('aria-pressed') === 'false');
  },
  /** Ein offenes Menü geht zu, sobald darunter gerollt wird, auch in einem Dialog. */
  async menue(page) {
    await page.goto(`${BASE}/designer#fotos`);
    const got = await page.evaluate(async () => {
      const { menu, openDialog } = await import('/static/js/core/ui.js');
      const m = menu({ label: 'Mehr', items: [{ label: 'A', onSelect() {} }, { label: 'B', onSelect() {} }] });
      const long = document.createElement('div'); long.style.height = '3000px';
      const box = document.createElement('div'); box.append(m, long);
      const d = openDialog({ title: 'Probe', body: box });
      m.querySelector('button').click();
      await new Promise((r) => { setTimeout(r, 200); });
      const was = m.querySelector('.menue').matches(':popover-open');
      d.el.scrollTop = 300;
      await new Promise((r) => { setTimeout(r, 300); });
      return { was, now: m.querySelector('.menue').matches(':popover-open') };
    });
    check('das Menü war offen', got.was);
    check('und ist nach dem Rollen zu', !got.now);
  },
  /** Doppeltipp auf X stellt die Rückfrage nur einmal. */
  async doppeltZu(page) {
    await page.goto(`${BASE}/designer#fotos`);
    const n = await page.evaluate(async () => {
      const { openDialog } = await import('/static/js/core/ui.js');
      let asked = 0;
      const d = openDialog({ title: 'Probe', mayClose: async () => { asked++; await new Promise((r) => { setTimeout(r, 100); }); return false; } });
      const x = d.el.querySelector('.dialog__kopf button'); x.click(); x.click();
      await new Promise((r) => { setTimeout(r, 300); }); x.click();
      await new Promise((r) => { setTimeout(r, 200); });
      return asked;
    });
    check('zweimal schnell, einmal gefragt; später wieder', n === 2, `${n}`);
  },
  /** Konnte ein Foto nicht geändert werden, bleibt der Satz dazu nach dem Neuladen stehen. */
  async teils(page) {
    await page.route('**/api/photos/bulk', (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: ['beispiel-1.jpg'], failed: [{ name: 'beispiel-2.jpg', message: 'Dieses Foto gibt es nicht mehr.' }] }) }));
    await page.goto(`${BASE}/designer#fotos`);
    await page.locator('.kacheln').first().evaluate((e) => e.scrollIntoView()); await page.locator('.kachel__wahl input').nth(0).check(); await page.locator('.kachel__wahl input').nth(1).check();
    await page.locator('.auswahlleiste').getByRole('button', { name: 'In den Papierkorb' }).click();
    await page.locator('.rueckgaengig').waitFor();
    check('der Fehlschlag steht noch da', await page.locator('main .meldung--error').isVisible());
  },
  /** „Alle zurückholen“ bleibt in der Mitte hängen. */
  async alleZurueck(page) {
    for (const n of [5, 6]) await fetch(`${BASE}/api/photos/bulk`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ names: [`beispiel-${n}.jpg`], action: 'trash' }) });
    let n = 0;
    await page.route('**/api/trash/*/restore', (r) => (++n === 2 ? r.fulfill({ status: 500, contentType: 'application/json', body: '{"message":"internal error"}' }) : r.fallback()));
    await page.goto(`${BASE}/designer#fotos/papierkorb`);
    await page.getByRole('button', { name: 'Alle zurückholen' }).click();
    await wait(800);
    check('ein Foto ist noch da', await page.locator('.photos-zeile').count() === 1);
    check('und die Seite sagt, dass es nicht geklappt hat', await page.locator('main .meldung--error').isVisible());
  },
  /** Ungespeicherter Text überlebt Papierkorb und Rückgängig. */
  async papierkorbText(page) {
    await page.goto(`${BASE}/designer#fotos/bild/beispiel-7.jpg`);
    await page.getByLabel('Text im Bild').fill('Noch nicht gespeichert');
    await page.getByRole('button', { name: 'In den Papierkorb' }).click();
    await page.locator('.rueckgaengig').getByRole('button', { name: 'Rückgängig' }).click();
    await page.getByLabel('Text im Bild').waitFor();
    check('der Text ist wieder da', await page.getByLabel('Text im Bild').inputValue() === 'Noch nicht gespeichert');
  },
  /** Das Foto gibt es nicht mehr: Alben nicht als gespeichert melden. */
  async albumWeg(page) {
    await page.route('**/api/photos/bulk', (r) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify({ ok: [], failed: [{ name: 'x', message: 'Dieses Foto gibt es nicht mehr.' }] }) }));
    await page.goto(`${BASE}/designer#fotos/bild/beispiel-8.jpg`);
    await page.getByRole('button', { name: 'Alben wählen' }).click();
    await page.locator('dialog input.haken').first().click();
    await page.getByRole('button', { name: 'Auswahl speichern' }).click();
    await wait(500);
    check('der Dialog bleibt offen und sagt warum', await page.locator('dialog .meldung--error').isVisible());
  },
  /** Malen mit Aussetzer: Jeder Strich kommt genau einmal an, das Bild lässt sich behalten. */
  async malen(page) {
    const steps = new Map(); let nr = 0; let fail = 2; let kept = null;
    const state = () => ({ sitzung: 's1', mode: 'mono', live: true, nr, bild: null, aktiv: true });
    await page.route(/\/api\/malen/, async (r) => {
      const say = (x) => r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(x) });
      if (r.request().method() === 'GET') return say(r.request().url().includes('sitzung') ? state() : { mode: 'mono', aktiv: false });
      const b = r.request().postDataJSON();
      if (b.was === 'schritte') { if (fail-- > 0) return r.abort(); steps.set(b.nr, b.schritte); nr = b.nr; return say(state()); }
      if (b.was === 'ende') { kept = b.behalten; return say({ foto: 'gemalt.png' }); }
      return say(state());
    });
    await page.goto(`${BASE}/designer#fotos/malen`);
    await page.locator('.photos-malstart .knopf--main').click();
    const sheet = page.locator('.photos-malflaeche');
    await sheet.waitFor();
    for (const y of [40, 80, 120]) { const r = await sheet.boundingBox(); await page.mouse.move(r.x + 30, r.y + y); await page.mouse.down(); await page.mouse.move(r.x + 200, r.y + y, { steps: 5 }); await page.mouse.up(); }
    await wait(3500);
    const all = [...steps.values()].flat();
    check('drei Striche kamen an', all.filter((x) => x.neu).length === 3 && all.filter((x) => x.e).length === 3, JSON.stringify(all).slice(0, 200));
    check('kein Strich springt, wenn eine Meldung das Blatt verschiebt', all.every((x) => x.p.every((v, i) => i % 2 === 0 || Math.abs(v - x.p[1]) < 6) && x.p[1] > 0), JSON.stringify(all).slice(0, 300));
    await page.getByRole('button', { name: 'Fertig' }).click();
    await page.getByRole('button', { name: 'Behalten' }).click();
    await page.locator('main .meldung--success').waitFor();
    check('das Bild ist behalten', kept === true);
  },
  /** Durchgang: Papierkorb und zurück, Titel, Ausschnitt, Malen. */
  async durchgang(page) {
    await page.goto(`${BASE}/designer#fotos/bild/beispiel-4.jpg`);
    await page.getByLabel('Titel').fill('Sommer');
    await page.getByLabel('Text im Bild').fill('Am Meer');
    await page.locator('.photos-stelle').click({ position: { x: 20, y: 20 } });
    await page.locator('.speicherleiste .knopf--main').click();
    await page.locator('.speicherleiste--ruhig').waitFor();
    const p = async () => (await (await fetch(`${BASE}/api/photos?limit=500`)).json()).photos.find((x) => x.filename === 'beispiel-4.jpg');
    const kept = await p();
    check('Titel, Text und Stelle gespeichert', kept.title === 'Sommer' && kept.caption === 'Am Meer' && kept.focus?.x < 0.3, JSON.stringify([kept.title, kept.caption, kept.focus]));
    await page.getByRole('button', { name: 'Nach rechts drehen' }).click();
    await page.locator('.rueckgaengig').waitFor();
    check('Drehen behält den Text', (await p()).rotate === 90 && (await p()).caption === 'Am Meer');
    await page.getByRole('button', { name: 'In den Papierkorb' }).click();
    await page.locator('.rueckgaengig').getByText('Papierkorb').waitFor();
    check('liegt im Papierkorb', !(await p()));
    await page.goto(`${BASE}/designer#fotos/papierkorb`);
    await page.locator('.photos-zeile').getByRole('button', { name: "Zurückholen", exact: true }).first().click();
    await page.locator('.rueckgaengig').getByText('Foto zurückgeholt').waitFor();
    check('kommt mit Text zurück', (await p())?.caption === 'Am Meer');
  },
};

async function run(engine, name, scheme) {
  const browser = await engine.launch(engine === webkit && process.env.WEBKIT ? { executablePath: process.env.WEBKIT } : {});
  try {
    for (const [title, test] of Object.entries(CASES)) {
      if (ONLY && !ONLY.split(',').includes(title)) continue;
      if (scheme === 'dark' && !['kaestchen', 'kreise', 'punkte', 'abstand'].includes(title)) continue;
      where = `${name} ${scheme} ${title}:`;
      await fetch(`${BASE}/dev/fotos`);
      const context = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, colorScheme: scheme, locale: 'de-DE' });
      const page = await context.newPage();
      page.setDefaultTimeout(8000);
      page.on('pageerror', (e) => check('kein Fehler im Browser', false, e.message));
      page.on('dialog', (d) => d.accept().catch(() => {}));
      if (ALT) await page.route(/\/static\/(js|css)\//, (r) => { const f = path.join(ALT, new URL(r.request().url()).pathname.slice(8)); return fs.existsSync(f) ? r.fulfill({ contentType: TYPES[path.extname(f)] || 'application/octet-stream', body: fs.readFileSync(f) }) : r.fallback(); });
      try { await test(page); } catch (error) { check('läuft durch', false, error.message.split('\n').slice(0, 4).join(' ')); if (shots) await page.screenshot({ path: `${shots}/fehl-${where.replace(/\W+/g, '-')}.png` }).catch(() => {}); }
      await context.close();
    }
  } finally { await browser.close(); }
}
(async () => {
  for (const scheme of ['light', 'dark']) { await run(webkit, 'WebKit', scheme); await run(chromium, 'Chromium', scheme); }
  console.log(`${good} gut, ${bad} schlecht`);
  process.exit(bad ? 1 : 0);
})();
