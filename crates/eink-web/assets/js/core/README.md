# Bausteine der Oberfläche

ES-Module ohne Framework und ohne fremde Adressen. Beim Entwickeln laufen die Einzeldateien; `build.rs` setzt sie für das
Programm zu einem Bündel zusammen. Damit das geht: `import … from '…';` in einer Zeile, `export` nur vor `const`, `function`,
`async function` und `class`, keine Module im Kreis, kein `url(…)` in Bereichsstilen. Verstöße brechen den Bau ab. Alles ansehen:

    node crates/eink-web/dev/server.mjs      # http://127.0.0.1:4173/dev/  und  /designer
                                                  # Passwort: rahmen

Oben auf der Musterseite lassen sich Störfälle einschalten (leer, langsam, Fehler, kein Strom, abgemeldet …).
Jeder Bereich muss in allen bestehen. Per Skript: `GET /dev/fall?name=fehler`. Vorlage der Antworten: `fixtures/api/`.

## Regeln, die das Gerüst durchsetzt

| Fehler der alten Oberfläche | So ist er hier ausgeschlossen |
|---|---|
| „Gespeichert“ trotz Serverfehler | `api.*` wirft bei jedem Fehlschlag. „Gespeichert um …“ schreibt nur `saveBar`, nur nach Erfolg. Eigene Erfolgsmeldungen erst nach `await`. |
| Änderungen still verloren | Alles Bearbeitbare liegt in `ctx.draft()`. Menü, Zurück und Neuladen fragen nach, nach einer Zwangspause des Handys ist der Entwurf noch da. |
| Sitzung abgelaufen, Eingabe weg | Anmeldung erscheint im Dialog, danach läuft dieselbe Anfrage weiter. Bereiche müssen dafür nichts tun. |
| Wichtiges im Menü versteckt | Hauptaktion als sichtbarer Knopf. `menu()` nur für Nebensachen, ab 2 Einträgen. |
| Am Handy nicht erreichbar | Keine Aktion nur bei Überfahren, Ziehen oder Rechtsklick. |

Dazu: nur Variablen aus `css/app.css` statt eigener Farben und Maße, Du-Anrede, keine Fachwörter, Knöpfe nennen die Handlung,
höchstens ein `kind: 'main'` je Ansicht. Texte immer über `h()`, nie `innerHTML`. Die Seite läuft über http: kein
`crypto.subtle`, `crypto.randomUUID`, keine Zwischenablage. `style="…"` im HTML ist gesperrt, `h(…, { style: { '--x': '4px' } })` geht.

## Ein Bereich

`js/<bereich>/index.js`, geladen beim ersten Aufruf:

```js
import { api, url } from '../core/api.js';
import { textField } from '../core/fields.js';
import { card, load, saveBar } from '../core/ui.js';

export async function mount(root, ctx) {
  await ctx.loadCss(import.meta.url, './pages.css');           // Klassen mit eigener Vorsilbe: "pages-…"
  const [id] = ctx.route.path;                                 // #seiten/d-kueche?x=1 -> path ['d-kueche'], query { x: '1' }
  ctx.setHeader({ title: 'Seite bearbeiten', back: { label: 'Alle Seiten', href: ctx.link('seiten') }, actions: [] });
  await load(root, (signal) => api.get(url`/api/designs/${id}`, { signal }), {
    signal: ctx.signal,
    render: (design) => {
      const draft = ctx.draft({
        key: `seite:${id}`, label: `Seite „${design.name}“`, value: design,
        save: (value) => api.put(url`/api/designs/${id}`, value),
      });
      const name = textField({ label: 'Name', value: draft.value.name, onChange: (v) => draft.set({ name: v }) });
      draft.onReset(() => { name.value = draft.value.name; });  // Verwerfen und Rückgängig füllen neu
      return [card(name), saveBar(draft)];
    },
  });
  return { update: (route) => false, unmount() {} };            // beides freiwillig
}
```

`ctx`: `route`, `from` (vorige Adresse mit #), `signal` (endet beim Verlassen), `setHeader`, `draft`, `navigate(hash, { replace })`, `link(…teile, { suche })`, `loadCss`.
`update(route)` liefert `true`, wenn der Bereich den Adresswechsel selbst erledigt hat, sonst wird neu eingehängt.
`draft` gilt für seine Adresse und alles darunter. Wechselt der Bereich ohne Rückfrage weiter weg, `scope` setzen.

## api.js

```js
const { photos } = await api.get(`/api/photos${query({ album, page: 2 })}`, { signal });
await api.patch(url`/api/photos/${name}`, { hidden: true });    // url kodiert die Werte
const blob = await api.blob(url`/api/photos/${name}/panel.png`);
await api.upload('/api/photos', formData, { signal, onProgress: (teil) => bar.set(teil) });  // bricht nach 30 s Stillstand ab
```

Zeitlimit 15 s (`timeout` ändert es). `ApiError`: `message` (deutsch, anzeigbar), `status`, `code`, `data` (z. B. `problems`, `used_by`), `uncertain`
(Schreiben ohne Antwort: Stand neu laden statt blind wiederholen) und `kind`:
`offline`, `timeout`, `session`, `rejected` (4xx), `conflict` (409), `server`, `invalid`, `aborted` (nie anzeigen, `isAborted(error)`).

## Anzeigen und Melden (ui.js)

| Baustein | Wofür |
|---|---|
| `button({ label, icon, kind, onClick, busy, href, small })` | `onClick` darf async sein: Knopf sperrt sich, zeigt `busy`, ein geworfener Fehler steht darunter |
| `iconButton`, `buttonRow`, `menu({ items })` | nur bekannte Zeichen ohne Wort; Reihe; „Weitere Aktionen“ |
| `load(bereich, (signal) => …, { render, empty, placeholder, signal })` | Laden, Leer, Fehler mit „Erneut versuchen“, veraltete Antworten |
| `notice({ kind, title, text, actions })`, `problem(error, { retry })` | bleibende Meldung am Ort |
| `undoBar({ text, undo })` | Umkehrbares sofort tun, 10 s „Rückgängig“ statt Rückfrage. Am unteren Rand klebende Teile rechnen `var(--ablage)` ein |
| `confirmDialog({ title, text, confirm, danger, onConfirm })` | nur für Endgültiges, liefert `true`/`false` |
| `openDialog({ title, body, actions, wide, mayClose })` | `await d.result`; am Handy Blatt von unten |
| `saveBar(draft, { extra })` | `extra: { label: 'Speichern und anzeigen', run }` läuft nur nach gelungenem Speichern |
| `emptyState`, `skeleton('kacheln' \| 'zeilen' \| 'bild', n)`, `spinner`, `progress` | Zustände |
| `section`, `card`, `row`, `disclosure` | Aufbau; keine Karte in der Karte |
| `copyRow(label, text)` | Wert zum Kopieren, geht auch über http |

```js
const old = photo.hidden;
await api.patch(url`/api/photos/${name}`, { hidden: true });
undoBar({ text: 'Foto ausgeblendet', undo: () => api.patch(url`/api/photos/${name}`, { hidden: old }) });
```

## Felder (fields.js)

`textField`, `textArea`, `passwordField`, `selectField` (5 bis 15), `choiceField` (2 bis 4), `switchField`, `checkField`, `numberField`,
`sliderField`, `dateField`, `timeField`, `timeRangeField`, `weekdayField`, `filePicker`, `form`.
Jedes Feld ist ein Element mit `.value`, `.setError(text)`, `.input`; Setzen von `.value` löst kein `onChange` aus.
Werte haben das Format des Vertrags: Tage `['mo','tu']` (leer = jeden Tag), Zeitraum `{ from: '22:00', to: '06:00' }` oder `null`.
`weekdayField` und `timeRangeField` haben `problem()`: Text oder `null`, vor dem Speichern prüfen.

```js
const name = textField({ label: 'Name des Albums' });
form({ fields: [name], submit: 'Album anlegen', busy: 'Wird angelegt',
  check: () => [!name.value.trim() && [name, 'Gib dem Album einen Namen.']],
  onSubmit: () => api.post('/api/albums', { name: name.value, photos: [] }) });
```

## Kacheln (tiles.js)

`tileGrid({ label, tile, onOpen | href, actions })`, dann `grid.update(liste)`. Mit `actions: (ids) => [knopf]` gibt es Mehrfachauswahl samt Leiste.
Nach dem Anlegen `grid.focusItem(id)`.

## Fotos hinzufügen (photos/source.js)

```js
const source = photoSource({ signal: ctx.signal, label: 'Fotos hinzufügen', onFiles: (files) => add(files, albumId, (name) => {}) });   // add aus photos/upload.js
```

Der eine Weg für neue Fotos, überall gleich: am Handy Galerie, Kamera und Dateien, am Computer Knopf, Ziehen und Einfügen auf der ganzen Seite
(liegt ein Dialog darüber, gilt der oberste). Welche Auswahl das System öffnet, hängt am `accept`; die Regeln und ihre Quellen stehen oben in der Datei.
Den Fortschritt zeigt `uploadPanel({ signal, onStored })` daneben. Ein Foto für eine Seite aussuchen: `choosePhoto(context)` (pages/choose.js).

## Panelbild (panel.js)

```js
const view = panelView({ alt: 'Foto „See“' });                  // mode: 'gross' | 'thumb' | 'bare'
await view.show(await renderPage({ photo: { name, extra } }, { clientId: 'fotos', signal }));  // auch Adresse oder Blob
```

Ein Panelpunkt belegt immer ganze Bildschirmpunkte; das Passepartout füllt den Rest. Nur wenn der Bildschirm weniger als 800 Punkte
breit ist, wird gemittelt (`dataset.genau === 'nein'`), dann führt „Größer ansehen“ zum unverkleinerten Bild.
Das Bild nie selbst per CSS skalieren. Für den Editor: `mode: 'bare'`, `view.overlay` (liegt deckungsgleich, Klicks nur auf Kindern),
`view.toPanel(clientX, clientY)`, `view.scale`, `view.setZoom(k)`, Ereignis `panelsize`.
Eine neuere Anfrage mit derselben `clientId` verdrängt die ältere (409: ignorieren). Das gilt je Fenster: `renderPage` hängt eine Fensterkennung an, damit zwei offene Fenster einander kein Bild wegnehmen.

## Vorschaubild einer Seite (thumbs.js)

```js
pageImage({ design: id }, { alt: 'Seite „Küche“', signal: ctx.signal });   // auch { photo: name }, { version: [id, zeit] }, 'builtin'
hint(view, { design: id }, { signal: ctx.signal });                        // in panelView, bis das echte Bild kommt
```

| Was | Aufruf |
|---|---|
| Seite | `pageImage({ design: id })` |
| Foto, so wie das Display es zeigt | `pageImage({ photo: dateiname })` |
| Album | `pageImage({ photo: album.photos[0] })`, mehrere Fotos nebeneinander ebenso; leeres Album: Symbol `folder` |
| Abfolge | das erste Element davon |

Liefert ein `span.seitenbild` im Format 5:3, 100 % breit, mit eigenem Gerüst. Fürs Raster in `tileGrid` als `node` übergeben.
Das reine Foto ohne Displaywirkung ist weiter `/api/media/images/thumb/<name>`.

Der Rahmen zeichnet diese kleinen Bilder (400 x 240) nach dem Speichern und im Leerlauf. Das vorhandene steht sofort da, auch
wenn es veraltet ist, und wird still ersetzt. Für Übersichten immer `pageImage` nehmen, `renderPage` nur für ein großes, genaues Bild.

Vorlage: `h('img', { src: templateImage(eintrag) })`, `eintrag` aus `index.json`. Bilder, die nicht laden, ersetzt `guardImages()` überall
selbst durch einen Platzhalter, eigene `error`-Behandlung ist nicht nötig.

Listen, die man oft wieder öffnet: `load(…, { keep: 'name' })` zeigt beim nächsten Besuch sofort den letzten Stand.

## Jetzt anzeigen (status.js)

```js
await showNow({ show: { type: 'photo', name }, until: null }, ({ phase, text }) => fill(zeile, notice({ kind: phase === 'error' ? 'error' : phase === 'done' ? 'success' : 'info', text })), { signal: ctx.signal });
```

Begleitet den Wechsel bis zur Bestätigung vom Display. `showNow(null)` kehrt zum Plan zurück, `{ show: { hold: true } }` hält an.
`frame.status`, `refreshStatus()` und `onStatus(fn)` teilen den Zustand; nie selbst in einer Schleife abfragen.

## Weiteres

`format.js`: `time`, `date`, `day`, `dayTime`, `number`, `plural`, `bytes`, `minutes`, `weekdays`, `shorten`, alles in der Zeitzone des Rahmens.
`session.js`: `logout()`. `start.js`: `pageTitle(ziel, designs, label)`, `reasonText(grund, { plan, override })`.
Neues Symbol: Zeile in `icons.js` aus Lucide ergänzen. Fehlt ein Baustein in zwei Bereichen, gehört er hierher: im eigenen Bericht vorschlagen.

## Aussuchen, Diashow, Rückweg

- `plan/pick.js`: `contentPicker` / `pickDialog(data, { title, current, ask, now, playlists, back })` zeigt Vorschläge, Seiten nach Ordnern, Fotosammlungen und Fotos als Kacheln. `data` kommt aus `loadData()` (plan/store.js).
- `diashow/dialog.js`: `slideshowDialog()` für jeden Ort, an dem Fotos wechseln sollen; das Album entsteht dabei von selbst. `diashow/rotation.js` rechnet, welches Foto wann dran ist, genau wie `eink-render`.
- `core/way.js`: Abstecher „Neue Seite“. `begin({ slot, label, known })` vor dem Wechsel, `finish({ show })` in der neuen Seite, `take(slot)` beim Wiederkommen. Einen offenen Entwurf vorher mit `draft.park()` ablegen, sonst fragt der Wechsel nach.
