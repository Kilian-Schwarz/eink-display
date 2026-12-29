// Kleiner Ersatz für das Dokument: gerade genug, um Ansichten in node --test aufzubauen und zu bedienen.
const camel = (s) => s.replace(/-(\w)/g, (_, c) => c.toUpperCase());
class Node extends EventTarget {}
class Element extends Node {
  constructor(tag) {
    super();
    Object.assign(this, { tag, parentNode: null, childNodes: [], attrs: new Map(), dataset: {}, className: '', id: '', value: '', checked: false, hidden: false, style: { setProperty() {} } });
    const names = () => this.className.split(/\s+/).filter(Boolean);
    this.classList = { contains: (c) => names().includes(c), add: (...c) => { this.className = [...new Set([...names(), ...c])].join(' '); }, remove: (...c) => { this.className = names().filter((x) => !c.includes(x)).join(' '); }, toggle: (c, on = !names().includes(c)) => { this.classList[on ? 'add' : 'remove'](c); } };
  }
  get children() { return this.childNodes.filter((c) => c instanceof Element); }
  get firstChild() { return this.childNodes[0] ?? null; }
  get isConnected() { return this === document.documentElement || !!this.parentNode?.isConnected; }
  get textContent() { return this.childNodes.map((c) => (typeof c === 'string' ? c : c.textContent)).join(''); }
  set textContent(text) { this.replaceChildren(String(text)); }
  setAttribute(k, v) { v = String(v); this.attrs.set(k, v); if (k === 'id' || k === 'value') this[k] = v; else if (k === 'class') this.className = v; else if (k.startsWith('data-')) this.dataset[camel(k.slice(5))] = v; }
  getAttribute(k) { return this.attrs.get(k) ?? null; }
  removeAttribute(k) { this.attrs.delete(k); }
  append(...list) { for (const x of list) { x.remove?.(); if (x instanceof Element) x.parentNode = this; this.childNodes.push(x); } }
  prepend(...list) { const old = this.childNodes.splice(0); this.append(...list); this.childNodes.push(...old); }
  remove() { const p = this.parentNode; if (p) p.childNodes = p.childNodes.filter((x) => x !== this); this.parentNode = null; }
  replaceChildren(...list) { for (const x of this.children) x.parentNode = null; this.childNodes = []; this.append(...list); }
  #beside(step, list) { const p = this.parentNode; if (!p) return; for (const x of list) x.remove?.(); p.childNodes.splice(p.childNodes.indexOf(this) + step, 0, ...list); for (const x of list) if (x instanceof Element) x.parentNode = p; }
  before(...list) { this.#beside(0, list); }
  after(...list) { this.#beside(1, list); }
  replaceWith(...list) { this.#beside(0, list); this.remove(); }
  closest(what) { for (let e = this; e; e = e.parentNode) if (e.matches(what)) return e; return null; }
  matches(what) {
    return what.split(',').some((one) => {
      const parts = one.trim().split(/\s+(?![^[(]*[\])])/);
      if (!this.#is(parts.pop())) return false;
      let e = this.parentNode;
      for (const part of parts.reverse()) { while (e && !e.#is(part)) e = e.parentNode; if (!e) return false; e = e.parentNode; }
      return true;
    });
  }
  #is(what) {
    const no = /:not\((.*?)\)/.exec(what);
    if (no && this.#is(no[1])) return false;
    return (what.replace(/:not\(.*?\)/g, '').match(/\[[^\]]+\]|[.#:]?[\w-]+/g) ?? []).every((x) => {
      if (x[0] === '.') return this.classList.contains(x.slice(1));
      if (x[0] === '#') return this.id === x.slice(1);
      if (x[0] === ':') return false;
      if (x[0] !== '[') return this.tag === x;
      const [, k, v] = /^\[([\w-]+)(?:="?([^"\]]*)"?)?\]$/.exec(x) ?? [];
      const own = k?.startsWith('data-') ? this.dataset[camel(k.slice(5))] : this.attrs.get(k);
      return own !== undefined && (v === undefined || own === v);
    });
  }
  querySelectorAll(what) { return this.children.flatMap((c) => [...(c.matches(what) ? [c] : []), ...c.querySelectorAll(what)]); }
  querySelector(what) { return this.querySelectorAll(what)[0] ?? null; }
  showModal() { this.setAttribute('open', ''); }
  close() { this.removeAttribute('open'); }
  focus() { document.activeElement = this; }
  select() {} scrollIntoView() {} hidePopover() {}
}
globalThis.Node = Node;
export const document = globalThis.document = Object.assign(new EventTarget(), {
  hidden: false, title: '', cookie: '', documentElement: new Element('html'), body: new Element('body'), head: new Element('head'),
  createElement: (tag) => new Element(tag), createElementNS: (_, tag) => new Element(tag),
  querySelector: (what) => document.documentElement.querySelector(what), querySelectorAll: (what) => document.documentElement.querySelectorAll(what), getElementById: (id) => document.querySelector(`#${id}`),
});
document.documentElement.append(document.head, document.body);
document.activeElement = document.body;

export const turn = (ms = 0) => new Promise((r) => { setTimeout(r, ms); });
/** Tippt in ein Feld, so wie es der Browser meldet. */
export function type(input, text) { input.value = text; input.dispatchEvent(new Event('input')); }
/** Sucht einen Knopf nach seinem Text, zuletzt Geöffnetes zuerst. */
export const find = (label, root = document) => root.querySelectorAll('button').findLast((b) => b.textContent === label);
export async function press(label, root) { const b = find(label, root); if (!b) throw new Error(`Knopf „${label}“ fehlt`); b.dispatchEvent(new Event('click', { cancelable: true })); for (let i = 0; i < 5; i++) await turn(); }
