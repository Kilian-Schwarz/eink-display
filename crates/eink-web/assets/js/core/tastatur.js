// Bildschirmtastatur und wenig Höhe. Auf dem iPhone behält die Seite beim Tippen ihre Höhe, nur der sichtbare Ausschnitt
// (visualViewport) wird kleiner: Was unten angeheftet ist, liegt dann hinter der Tastatur. Darum stehen an <html>
//   data-tastatur            solange sie offen ist, dazu --sicht (Höhe) und --sicht-oben (Anfang) des Ausschnitts
//   data-hoehe="knapp|winzig" wenn, gemessen an der Schriftgröße, wenig Höhe da ist: Leisten rollen dann mit (app.css)
//   data-eng                  ebenso für die Breite, also bei großer Schrift am Handy: Nebeneinander wird untereinander
// und das Feld mit der Eingabemarke rollt unter Leisten und Tastatur hervor.
const TYPED = 'textarea, input:not([type=checkbox], [type=radio], [type=range], [type=file], [type=color], [type=button], [type=submit])';
const BARS = '.dialog__kopf, .dialog__fuss, .haupt, .speicherleiste, .auswahlleiste, .rueckgaengig, .pages-flaeche, .bk-bild, .pages-eigenschaften, .pages-eigenschaften__kopf, .pages-reiter';
const AIR = 8;

/** So viel muss gerollt werden, damit das Feld (from bis to) zwischen top und bottom steht. Ein Feld höher als der Platz bleibt, solange genug davon zu sehen ist. */
export function shift({ from, to, label = from, top, bottom }) {
  const room = bottom - top;
  if (to - from > room) return from <= top && Math.min(to, bottom) - Math.max(from, top) > room / 2 ? 0 : from - top;
  const start = to - label > room ? from : label;
  const by = to > bottom ? to - bottom : 0;
  return start - by < top ? start - top : by;
}
/** knapp: Leisten fest, aber sparsam. winzig: Kopf und Fuß rollen mit. */
export const heightClass = (rem) => (rem < 32 ? 'winzig' : rem < 44 ? 'knapp' : '');

const page = () => document.scrollingElement;
function scroller(el) {
  for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) if (/auto|scroll/.test(getComputedStyle(p).overflowY) && (p.scrollHeight > p.clientHeight || p.matches('dialog'))) return p;
  return page();
}
function reveal(el, view) {
  if (!el?.isConnected || !el.matches(TYPED)) return;
  const box = scroller(el);
  // Zweimal: Eine Leiste klebt erst nach dem Rollen dort, wo sie stört.
  for (let i = 0; i < 2; i++) {
    const r = el.getBoundingClientRect(); const tag = el.labels?.[0]?.getBoundingClientRect();
    let top = view.offsetTop; let bottom = top + view.height;
    if (box !== page()) { const b = box.getBoundingClientRect(); top = Math.max(top, b.top); bottom = Math.min(bottom, b.bottom); }
    const middle = (top + bottom) / 2;
    for (const bar of (el.closest('dialog, .pages-eigenschaften') || document).querySelectorAll(BARS)) {
      if (bar.contains(el) || !['sticky', 'fixed'].includes(getComputedStyle(bar).position)) continue;
      const b = bar.getBoundingClientRect();
      if (!b.height || b.right <= r.left || b.left >= r.right || b.bottom <= top || b.top >= bottom) continue;
      if ((b.top + b.bottom) / 2 < middle) top = Math.max(top, b.bottom); else bottom = Math.min(bottom, b.top);
    }
    const by = shift({ from: r.top, to: r.bottom, label: tag?.height && tag.top < r.top ? tag.top : r.top, top: top + AIR, bottom: bottom - AIR });
    if (Math.abs(by) < 1) return;
    box.scrollBy({ top: by, behavior: 'instant' });
  }
}

export function watchKeyboard() {
  const view = window.visualViewport; const root = document.documentElement;
  if (!view) return;
  let full = 0; let width = 0; let open = false; let typed = 0;
  // Zweimal: Mit „Bewegung reduzieren“ gelten neue Maße in Chromium erst ein Bild später.
  let later;
  const show = () => {
    requestAnimationFrame(() => requestAnimationFrame(() => reveal(document.activeElement, view)));
    clearTimeout(later); later = setTimeout(() => reveal(document.activeElement, view), 120);
  };
  const look = () => {
    const [high, wide] = [view.height * view.scale, view.width * view.scale]; // Vergrößern mit zwei Fingern ist keine Tastatur
    if (Math.abs(wide - width) > 1) { width = wide; full = root.clientHeight; }
    full = Math.max(full, high);
    const before = open;
    // Zu geht sie erst, wenn der Platz wieder da ist, nicht schon beim Verlassen des Feldes: Sonst springt alles unter dem Finger weg.
    open = full - high > 150 && (open || !!document.activeElement?.matches(TYPED));
    root.toggleAttribute('data-tastatur', open);
    const rem = parseFloat(getComputedStyle(root).fontSize); const now = heightClass((open ? view.height : high) / rem);
    root.toggleAttribute('data-eng', root.clientWidth / rem < 18);
    if ((root.dataset.hoehe || '') !== now) { if (now) root.dataset.hoehe = now; else delete root.dataset.hoehe; }
    if (open) { root.style.setProperty('--sicht', `${view.height}px`); root.style.setProperty('--sicht-oben', `${view.offsetTop}px`); }
    if (open !== before && open) show();
  };
  view.addEventListener('resize', () => { look(); if (open) show(); });
  view.addEventListener('scroll', () => { if (open) look(); });
  // Ein Hinweis über dem Feld oder das neue Bild darf es beim Tippen nicht wegschieben.
  const grown = new ResizeObserver(() => { if (performance.now() - typed < 3000) show(); });
  document.addEventListener('focusin', ({ target }) => {
    grown.disconnect();
    if (!target.matches?.(TYPED)) return;
    look(); show();
    for (const child of scroller(target).children) grown.observe(child);
  });
  // Kein Feld mehr und der Platz kommt nicht wieder: Das Fenster selbst ist kleiner geworden, es war keine Tastatur.
  document.addEventListener('focusout', () => setTimeout(() => { if (open && !document.activeElement?.matches(TYPED)) { full = 0; look(); } }, 1000));
  document.addEventListener('input', () => { typed = performance.now(); if (open) show(); });
  look();
}
