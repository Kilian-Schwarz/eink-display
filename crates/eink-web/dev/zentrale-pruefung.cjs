// "Von unterwegs über die Zentrale" im Browser gegen den Entwicklungsserver prüfen, mit Bildern.
//   PLAYWRIGHT=<ordner>/node_modules/playwright node dev/zentrale-pruefung.cjs <bilderordner> [port]
const { spawn } = require('node:child_process');
const path = require('node:path');
const { chromium } = require(process.env.PLAYWRIGHT || 'playwright');
const [shots, port = '4212'] = process.argv.slice(2);
if (!shots) { console.error('Aufruf: node zentrale-pruefung.cjs <bilderordner> [port]'); process.exit(2); }
const BASE = `http://127.0.0.1:${port}`;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (ok, what) => { if (!ok) bad++; console.log(ok ? 'ok  ' : 'FEHL', what); };
const set = (q) => fetch(`${BASE}/dev/geraet?${q}`).then((r) => r.json());

(async () => {
  const server = spawn(process.execPath, [path.join(__dirname, 'server.mjs'), port], { stdio: 'ignore' });
  let browser;
  try {
    for (let i = 0; i < 100; i++) { try { await fetch(`${BASE}/health`); break; } catch { await wait(200); } }
    browser = await chromium.launch();
    const errors = [];
    let calls = [];
    const open = async (width, hash = 'geraet', scheme = 'light') => {
      const context = await browser.newContext({ viewport: { width, height: width < 800 ? 844 : 900 }, colorScheme: scheme });
      // Unter bin/ruhig läuft der Browser gedrosselt.
      context.setDefaultTimeout(120000);
      const page = await context.newPage();
      await context.request.post(`${BASE}/api/auth/login`, { data: { password: 'rahmen' } });
      page.on('console', (m) => { if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text()); });
      page.on('pageerror', (e) => errors.push(String(e)));
      page.on('response', (r) => { const u = new URL(r.url()); if (u.pathname.startsWith('/api/')) calls.push({ path: u.pathname, method: r.request().method(), status: r.status() }); });
      await page.goto(`${BASE}/designer#${hash}`);
      await page.locator('#device-zustand').waitFor();
      return page;
    };
    const part = (page) => page.locator('#device-zentrale');
    const asks = () => calls.filter((c) => c.path === '/api/zentrale').length;
    const narrow = (page) => page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth);
    const openPart = async (page) => { await part(page).locator('summary').click(); await part(page).locator('.aufklapper__inhalt .feld, .aufklapper__inhalt .meldung').first().waitFor(); };

    // Bilder je Zustand
    await set('reset=1&away=aus');
    for (const [name, state, dark] of [['aus', 'neu'], ['abgelehnt', 'abgelehnt', true], ['verbunden', 'verbunden', true], ['ohne-passwort', 'ohne-passwort'], ['wartet', 'wartet']]) {
      await set(`zentrale=${state}`);
      for (const width of [390, 1440]) {
        for (const scheme of dark ? ['light', 'dark'] : ['light']) {
          const page = await open(width, 'geraet', scheme);
          await openPart(page);
          await wait(300);
          await part(page).screenshot({ path: `${shots}/${name}-${width}${scheme === 'dark' ? '-dunkel' : ''}.png`, animations: 'disabled' });
          check(await narrow(page), `${name} ${width} ${scheme}: kein seitliches Scrollen`);
          await page.context().close();
        }
      }
      const small = await open(320);
      await openPart(small);
      check(await narrow(small), `${name} 320: kein seitliches Scrollen`);
      await small.context().close();
    }

    // Abfragen nur bei offenem Aufklapper
    await set('zentrale=wartet');
    calls = [];
    let page = await open(390);
    await wait(11000);
    check(asks() === 0, `geschlossen: keine Abfrage (${asks()})`);
    await openPart(page);
    await wait(11000);
    check(asks() >= 2, `offen: fragt nach (${asks()})`);
    await part(page).locator('summary').click();
    const before = asks();
    await wait(11000);
    check(asks() === before, `wieder geschlossen: keine Abfrage (${asks() - before})`);

    // Einschalten, falsche Adresse, Getipptes bleibt, Erneut versuchen, Ausschalten, Kopieren
    await set('zentrale=neu');
    await page.reload();
    await page.locator('#device-zustand').waitFor();
    await openPart(page);
    const field = page.getByLabel('Adresse der Zentrale');
    const onButton = part(page).getByRole('button', { name: 'Einschalten' });
    check(await field.getAttribute('placeholder') === 'geraete.rahmen.example', 'Platzhalter');
    await onButton.click();
    check(await part(page).getByText('Bitte gib die Adresse der Zentrale ein.').isVisible(), 'leere Adresse: Fehler am Feld');
    await field.fill('falsch');
    await onButton.click();
    await part(page).getByText('Das ist keine Adresse.').waitFor();
    check(await field.inputValue() === 'falsch', 'falsche Adresse: Fehler am Feld, Eingabe bleibt');
    await part(page).locator('summary').click();
    await part(page).locator('summary').click();
    await wait(800);
    check(await field.inputValue() === 'falsch', 'Eingabe bleibt nach erneutem Abfragen');
    await field.fill('geraete.rahmen.example');
    await onButton.click();
    await part(page).getByText('Der Rahmen verbindet sich.').waitFor();
    await part(page).getByText('Verbunden', { exact: true }).last().waitFor({ timeout: 60000 });
    await part(page).getByRole('link', { name: 'https://k7m2x9qa.rahmen.example' }).waitFor();
    check(true, 'Einschalten führt zu Verbunden mit Adresse');
    await part(page).getByRole('button', { name: 'Kopieren' }).click();
    check(await part(page).getByText('Kopiert.').isVisible(), 'Kopieren');
    await part(page).getByRole('button', { name: 'Ausschalten' }).click();
    await onButton.waitFor();
    check(await field.inputValue() === 'geraete.rahmen.example', 'Ausschalten: Formular mit Adresse');
    for (const state of ['wartet', 'abgelehnt']) {
      await set(`zentrale=${state}`);
      await page.reload();
      await page.locator('#device-zustand').waitFor();
      await openPart(page);
      await part(page).getByRole('button', { name: 'Erneut versuchen' }).click();
      await part(page).getByText('Der Rahmen verbindet sich.').waitFor();
      const log = (await set('x=1')).zentrale;
      check(log.length === 1 && log[0].an === true, `${state}: Erneut versuchen sendet an=true`);
    }
    await set('zentrale=fehlt');
    await page.reload();
    await page.locator('#device-zustand').waitFor();
    await openPart(page);
    check(await part(page).getByText('Das gibt es auf diesem Rahmen nicht.').isVisible(), 'ohne Zentrale (503): Meldung im Abschnitt');
    await set('zentrale=ohne-passwort');
    await page.reload();
    await page.locator('#device-zustand').waitFor();
    await openPart(page);
    await part(page).getByRole('link', { name: 'Zum Passwort' }).click();
    await page.locator('#device-passwort.device-teil--ziel').waitFor({ timeout: 30000 }).then(() => check(true, 'Link zum Passwort springt hin'), () => check(false, 'Link zum Passwort springt hin'));
    await page.context().close();

    // Unterwegs
    await set('zentrale=verbunden&away=an');
    await fetch(`${BASE}/dev/rahmen?stand=gleich`);
    for (const width of [320, 390, 1440]) {
      for (const scheme of width === 320 ? ['light'] : ['light', 'dark']) {
        calls = [];
        page = await open(width, 'geraet', scheme);
        await page.locator('#device-zuhause').waitFor();
        for (const summary of await page.locator('.device details > summary').all()) await summary.click();
        await wait(1500);
        const gone = ['wlan', 'passwort', 'unterwegs', 'zentrale', 'homeassistant', 'sicherung', 'zuruecksetzen'];
        check(await page.locator(gone.map((id) => `#device-${id}`).join(',')).count() === 0, `unterwegs ${width}: gesperrte Abschnitte fehlen`);
        check(await page.getByRole('button', { name: /verbinden|trennen|Rahmen suchen/i }).count() === 0, `unterwegs ${width}: kein Verbinden oder Trennen`);
        check(await page.getByText('Im WLAN', { exact: true }).count() === 1 && !(await page.locator('main').innerText()).includes('null'), `unterwegs ${width}: "Im WLAN", kein null`);
        const refused = calls.filter((c) => c.status === 403 || /\/api\/(remote|zentrale|device\/wifi)/.test(c.path));
        check(refused.length === 0, `unterwegs ${width}: keine gesperrte Anfrage ${JSON.stringify(refused)}`);
        check(await narrow(page), `unterwegs ${width}: kein seitliches Scrollen`);
        if (width !== 320) {
          await page.evaluate(() => { for (const d of document.querySelectorAll('.device details')) d.open = false; });
          await page.evaluate(() => scrollTo(0, 0));
          await wait(300);
          await page.screenshot({ path: `${shots}/unterwegs-${width}${scheme === 'dark' ? '-dunkel' : ''}.png`, fullPage: true, animations: 'disabled' });
        }
        await page.context().close();
      }
    }
    page = await open(390, 'geraet/zugang');
    await page.getByRole('button', { name: 'Zugang ausschalten' }).click();
    await page.getByRole('dialog').getByText('Danach erreichst du den Rahmen nur noch zu Hause').waitFor();
    await page.getByRole('dialog').getByRole('button', { name: 'Ausschalten', exact: true }).click();
    await page.getByText('Der Zugang von unterwegs ist aus').waitFor();
    check((await set('x=1')).zentrale.join() === 'aus', 'unterwegs: Zugang ausgeschaltet, sonst nichts geändert');
    await page.context().close();
    await set('zentrale=verbunden&away=an');
    for (const id of ['wlan', 'passwort', 'zentrale', 'sicherung']) {
      page = await open(390, `geraet/${id}`);
      await page.locator('#device-zuhause.device-teil--ziel').waitFor({ timeout: 30000 }).then(() => check(true, `#geraet/${id} führt zum Satz`), () => check(false, `#geraet/${id} führt zum Satz`));
      await page.context().close();
    }

    // Unterwegs: Rahmen nicht verbunden und Netzfehler
    page = await open(390);
    await page.route('**/api/status', (r) => r.fulfill({ status: 503, contentType: 'application/json', body: JSON.stringify({ code: 'offline', message: 'Der Rahmen ist gerade nicht verbunden.' }) }));
    await page.evaluate(() => import('/static/js/core/status.js').then((m) => m.refreshStatus().catch(() => {})));
    await page.locator('#stoerung').getByRole('button', { name: 'Seite neu laden' }).waitFor();
    await page.screenshot({ path: `${shots}/unterwegs-stoerung-390.png`, animations: 'disabled' });
    const text = await page.evaluate(() => import('/static/js/core/api.js').then((m) => m.api.get('/api/status').catch((e) => `${e.kind}: ${e.message}`)));
    check(text === 'offline: Der Rahmen ist gerade nicht verbunden.', `503 offline: ${text}`);
    await page.unroute('**/api/status');
    await page.route('**/api/status', (r) => r.abort());
    const lost = await page.evaluate(() => import('/static/js/core/api.js').then((m) => m.api.get('/api/status').catch((e) => e.message)));
    check(lost.includes('Lade die Seite neu'), `Netzfehler unterwegs: ${lost}`);
    await page.context().close();

    // Zu Hause bleibt alles da
    await set('away=aus&zentrale=neu');
    page = await open(390);
    for (const id of ['wlan', 'passwort', 'unterwegs', 'zentrale', 'sicherung', 'zuruecksetzen']) check(await page.locator(`#device-${id}`).count() === 1, `zu Hause: ${id} da`);
    check(await page.locator('#device-zuhause').count() === 0, 'zu Hause: kein Satz');
    await page.context().close();
    check(errors.length === 0, `keine Konsolenfehler ${errors.slice(0, 3).join(' | ')}`);
  } finally {
    await browser?.close();
    server.kill();
  }
  console.log(bad ? `${bad} Fehler` : 'alles in Ordnung');
  process.exit(bad ? 1 : 0);
})().catch((e) => { console.error(e); process.exitCode = 1; });
