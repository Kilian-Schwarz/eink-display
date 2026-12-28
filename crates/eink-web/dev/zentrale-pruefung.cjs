// „Von unterwegs nutzen“ im Browser gegen den Entwicklungsserver prüfen, mit Bildern.
//   PLAYWRIGHT=<ordner>/node_modules/playwright AXE=<ordner>/axe-core/axe.min.js node dev/zentrale-pruefung.cjs <bilderordner> [port]
// Ohne AXE entfällt die Prüfung auf Barrieren.
const { spawn } = require('node:child_process');
const path = require('node:path');
const { chromium } = require(process.env.PLAYWRIGHT || 'playwright');
const [shots, port = '4261'] = process.argv.slice(2);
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
    const open = async (width, scheme = 'light') => {
      const context = await browser.newContext({ viewport: { width, height: width < 800 ? 844 : 900 }, colorScheme: scheme });
      // Unter bin/ruhig läuft der Browser gedrosselt.
      context.setDefaultTimeout(120000);
      const page = await context.newPage();
      await context.request.post(`${BASE}/api/auth/login`, { data: { password: 'rahmen' } });
      page.on('console', (m) => { if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) errors.push(m.text()); });
      page.on('pageerror', (e) => errors.push(String(e)));
      await page.goto(`${BASE}/designer#geraet/zentrale`);
      const part = page.locator('#device-zentrale');
      await part.waitFor();
      if (!(await part.evaluate((el) => (el.matches('details') ? el : el.querySelector('details')).open))) await part.locator('summary').first().click();
      return { context, page, part };
    };

    const barriers = async (page) => {
      if (!process.env.AXE) return [];
      // Nicht als Skript der Seite: Das verbietet deren Sicherheitsregel zu Recht.
      await page.evaluate(require('node:fs').readFileSync(process.env.AXE, 'utf8'));
      const r = await page.evaluate(() => window.axe.run(document, { runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'] }));
      if (r.passes.length < 15) return ['axe hat kaum etwas geprüft'];
      return r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).slice(0, 3).join(', ')}`);
    };

    // Jeder Zustand: der richtige Satz, kein seitliches Rollen, ein gefüllter Knopf.
    const cases = {
      neu: 'Einrichten', umstieg: 'Einmal neu einrichten', verbindet: 'Der Rahmen verbindet sich mit dem Server', link: 'Handy verbinden',
      verbunden: 'Von unterwegs erreichbar', dazu: 'Anna ist jetzt verbunden', gesichert: 'Von unterwegs erreichbar', diagnose: 'Von unterwegs erreichbar', aus: 'Einschalten', wartet: 'Gerade nicht verbunden', gesperrt: 'gesperrt', falsch: 'nichts übertragen', unbekannt: 'Neu einrichten', 'ohne-passwort': 'Zuerst ein Passwort', fehlt: 'Das gibt es auf diesem Rahmen nicht',
    };
    for (const [state, text] of Object.entries(cases)) {
      await set(`zentrale=${state}`);
      for (const [width, scheme] of [[390, 'light'], [1440, 'light'], [390, 'dark'], [1440, 'dark'], ...(['link', 'dazu', 'verbunden', 'diagnose'].includes(state) ? [[320, 'light']] : [])]) {
        const { context, page, part } = await open(width, scheme);
        await part.getByText(text).first().waitFor();
        if (state === 'gesichert') { await part.getByText('Einzelheiten').click(); await part.getByText('Zuletzt gemeldet am').waitFor(); }
        if (state === 'diagnose') {
          await part.getByText('Einzelheiten').click();
          await part.getByText('Das wird übertragen').click();
          await part.getByText('Gestartet: 2, Display hat nicht geantwortet: 1').waitFor();
          await part.getByText('Zuletzt abgerufen: ').waitFor();
        }
        const found = await barriers(page);
        check(!found.length, `${state} ${width} ${scheme}: keine Barrieren ${found.join(' | ')}`);
        const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
        const main = await part.locator('.knopf--main:visible').count();
        check(wide <= 0 && main <= 1, `${state} ${width} ${scheme}: Satz da, passt in die Breite, höchstens ein Hauptknopf (${wide}, ${main})`);
        await part.screenshot({ path: path.join(shots, `${state}-${width}${scheme === 'dark' ? '-dunkel' : ''}.png`) });
        await context.close();
      }
    }

    // Ein ganzer Durchgang.
    await set('zentrale=neu');
    const { page, part } = await open(390);
    const click = (name) => part.getByRole('button', { name }).click();
    await click('Einrichten');
    await part.getByText('Der Rahmen verbindet sich mit dem Server').waitFor();
    await part.getByText('Handy verbinden').waitFor();
    const href = await part.getByRole('link', { name: 'Auf diesem Gerät öffnen' }).getAttribute('href');
    check(href.includes('/einrichten#1.') && await part.locator('svg.device-qr').count() === 1, 'Link und QR-Code da');
    await set('zentrale=dazu');
    await part.getByText('Anna ist jetzt verbunden').waitFor();
    check(await part.locator('svg.device-qr').count() === 0, 'nach dem Einlösen kein Link mehr, niemand wird gefragt');
    check(await part.getByText('Verbunden über den Link von diesem Rahmen').isVisible() && await part.getByText('Kam über eine Einladung dazu').isVisible(), 'Link und Einladung sind zu unterscheiden');
    await part.getByRole('button', { name: 'In Ordnung' }).first().click();
    await part.getByText('Anna ist jetzt verbunden').waitFor({ state: 'detached' });
    await part.getByRole('button', { name: 'Trennen', exact: true }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'Trennen' }).click();
    await part.getByText('Hugo').first().waitFor({ state: 'detached' });
    check(true, 'der Hinweis verschwindet mit „In Ordnung“, „Trennen“ nimmt die Person weg');
    const tick = part.getByRole('switch', { name: 'Nutzung des Displays sichern' });
    await part.getByText('Einzelheiten').click();
    check(!(await tick.isChecked()), 'Haken ist von Haus aus aus');
    await part.getByRole('button', { name: 'Gerät abmelden' }).first().click();
    await page.getByRole('dialog').getByRole('button', { name: 'Gerät abmelden' }).click();
    await part.getByText('iPhone').waitFor({ state: 'detached' });
    check(await part.getByText('Computer').isVisible(), 'ein Gerät einzeln abgemeldet');
    await click('Anna trennen');
    check((await page.getByRole('dialog').innerText()).includes('Danach ist der Zugang von unterwegs aus'), 'letzte Person: Folge steht im Dialog');
    await page.getByRole('dialog').getByRole('button', { name: 'Trennen' }).click();
    await part.getByRole('button', { name: 'Einrichten' }).waitFor();
    check(true, 'danach wieder am Anfang');

    // Vom Hinweis auf der Startseite einmal tippen bis zum Link.
    await set('zentrale=neu');
    await page.goto(`${BASE}/designer#start`);
    await page.reload();
    await page.getByText('Den Rahmen auch unterwegs nutzen').waitFor();
    await page.getByRole('link', { name: 'Einrichten' }).click();
    await part.getByText('Handy verbinden').waitFor();
    check(await part.locator('svg.device-qr').count() === 1, 'ein Tipp von der Startseite bis zum Link');

    // Nur mit der Tastatur: Schalter und Aufklapper, der Fokus bleibt, wo er war.
    for (const width of [390, 1440]) {
      await set('zentrale=verbunden');
      const { context, page, part } = await open(width);
      await part.getByText('Von unterwegs erreichbar').waitFor();
      const at = () => page.evaluate(() => { const e = document.activeElement; return (e.labels?.[0]?.textContent || e.textContent).trim(); });
      const ring = () => page.evaluate(() => { const c = getComputedStyle(document.activeElement); return c.outlineStyle !== 'none' || c.boxShadow !== 'none'; });
      const tabTo = async (text) => {
        for (let i = 0; i < 80; i++) { if ((await at()).startsWith(text)) return ring(); await page.keyboard.press('Tab'); }
        throw new Error(`mit Tab nicht erreicht: ${text}`);
      };
      await page.locator('#titel').focus();
      check(await tabTo('Einzelheiten'), `Tastatur ${width}: Fokus auf Einzelheiten sichtbar`);
      await page.keyboard.press('Enter');
      check(await tabTo('Technische Diagnose erlauben'), `Tastatur ${width}: Fokus auf dem Schalter sichtbar`);
      const tick = part.getByRole('switch', { name: 'Technische Diagnose erlauben' });
      check(!(await tick.isChecked()) && await part.getByText('Noch nie abgerufen.').isVisible(), 'Diagnose ist von Haus aus aus');
      await page.keyboard.press('Space');
      await part.getByText('Erlaubt bis').waitFor();
      check(await tick.isChecked() && (await at()) === 'Technische Diagnose erlauben', `Tastatur ${width}: eingeschaltet, Fokus bleibt auf dem Schalter`);
      check(await tabTo('Das wird übertragen'), `Tastatur ${width}: Fokus auf der Liste sichtbar`);
      await page.keyboard.press('Enter');
      await part.getByText('Gestartet: 2').waitFor();
      await page.keyboard.press('Shift+Tab');
      await page.keyboard.press('Space');
      await part.getByText('Erlaubt bis').waitFor({ state: 'detached' });
      check(await part.getByText('Gestartet: 2').isVisible(), `Tastatur ${width}: ausgeschaltet, die Liste bleibt offen`);
      await tabTo('Ausschalten').catch(() => page.locator('#titel').focus().then(() => tabTo('Ausschalten')));
      await page.keyboard.press('Enter');
      await part.getByText('Ausgeschaltet').first().waitFor();
      check(await page.evaluate(() => document.activeElement !== document.body), `Tastatur ${width}: nach dem Ausschalten geht der Fokus nicht verloren`);
      await part.getByRole('button', { name: 'Anna trennen' }).focus();
      await page.keyboard.press('Enter');
      await page.getByRole('dialog').waitFor();
      check(await page.evaluate(() => !!document.activeElement.closest('dialog, [role=dialog]')), `Tastatur ${width}: Fokus im Dialog`);
      await page.keyboard.press('Escape');
      await page.getByRole('dialog').waitFor({ state: 'detached' });
      check((await at()) === 'Anna trennen', `Tastatur ${width}: Esc schließt und kehrt zum Knopf zurück`);
      await context.close();
    }

    await set('zentrale=neu');

    // Eigener Server.
    await part.getByText('Anderen Server verwenden').click();
    await click('Diesen Server verwenden');
    check(await part.getByText('Bitte gib die Adresse des Servers ein.').isVisible(), 'leere Adresse: Fehler am Feld');
    await part.getByLabel('Adresse des Servers').fill('10.0.0');
    await part.getByLabel('Adresse des Servers').fill('kein server');
    await click('Diesen Server verwenden');
    await part.getByText('Das ist keine Serveradresse').waitFor();
    await part.getByLabel('Adresse des Servers').fill('eink.freunde.example');
    await click('Diesen Server verwenden');
    await part.getByText('Ausgewählt: eink.freunde.example').waitFor();
    check(true, 'eigener Server ausgewählt, nicht verbunden');

    // Display getauscht: Rückfrage, null, Rückweg.
    await fetch(`${BASE}/dev/geraet?frueher=900`);
    for (const width of [390, 1440]) {
      const { context, page } = await open(width);
      await page.goto(`${BASE}/designer#geraet/display`);
      const shot = async (name) => {
        const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
        check(wide <= 0, `Display ${name} ${width}: passt in die Breite`);
        await page.screenshot({ path: path.join(shots, `display-${name}-${width}.png`) });
      };
      const go = page.getByRole('button', { name: 'Display getauscht' });
      await go.scrollIntoViewIfNeeded();
      check(await page.getByText('mit einer früheren Speicherkarte').isVisible(), 'frühere Karte wird erwähnt');
      await shot('zaehler');
      await go.click();
      await page.getByRole('dialog').getByRole('button', { name: 'Abbrechen' }).click();
      check(await page.getByRole('button', { name: 'Rückgängig machen' }).count() === 0, 'Abbrechen ändert nichts');
      await go.click();
      await page.waitForTimeout(400);
      await shot('rueckfrage');
      await page.getByRole('dialog').getByRole('button', { name: 'Ja, neues Display' }).click();
      const back = page.getByRole('button', { name: 'Rückgängig machen' });
      await back.scrollIntoViewIfNeeded();
      await page.waitForTimeout(400);
      await shot('getauscht');
      await back.click();
      await back.waitFor({ state: 'detached' });
      check(true, 'rückgängig gemacht');
      await context.close();
    }
    check(errors.length === 0, `keine Fehler in der Konsole ${errors.join(' | ')}`);
  } catch (error) { bad++; console.error(error); } finally {
    await browser?.close();
    server.kill();
  }
  console.log(bad ? `${bad} Fehler` : 'alles gut');
  process.exit(bad ? 1 : 0);
})();
