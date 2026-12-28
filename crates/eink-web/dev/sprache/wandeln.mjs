// Moves German sentences out of the code: English into the code, German into texte/de/<package>.json.
//   node --expose-internals dev/sprache/wandeln.mjs liste <list.json> <file.js> …     what to translate
//   node --expose-internals dev/sprache/wandeln.mjs einsetzen <list.json>             puts "en" into the code
//   node --expose-internals dev/sprache/wandeln.mjs pruefen                           missing, unused, leftovers
//   node --expose-internals dev/sprache/wandeln.mjs vergleich <old assets> <file.js> … German before and after
// Files are named below assets/: js/core/ui.js or portal/haushalt.js. Uses the parser that Node brings along.
import { createRequire } from 'node:module';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const acorn = createRequire(import.meta.url)('internal/deps/acorn/acorn/dist/acorn');
const HERE = dirname(fileURLToPath(import.meta.url));
const WEB = join(HERE, '../../assets');
const ROOTS = [WEB];
const rootOf = () => WEB;
/** One dictionary per work package, so that two people never edit the same one. */
const DICTS = [[/^portal\//, 'portal'], [/^js\/(core|fonts)\//, 'core'], [/^js\/device\/(frames|zentrale|remote|energy|maintenance)\.js/, 'geraet-gross'], [/^js\/device\//, 'geraet'],
  [/^js\/pages\/(catalog|inspector|editor)\.js/, 'seiten-editor'], [/^js\/(pages\/baukasten|diashow)\//, 'baukasten'], [/^js\/pages\//, 'seiten'], [/^js\/(plan|photos)\//, 'plan-fotos']];
const dictOf = (file) => join(rootOf(file), 'texte/de', `${DICTS.find(([p]) => p.test(file))[1]}.json`);
const readJson = (path, none = {}) => (existsSync(path) ? JSON.parse(readFileSync(path, 'utf8')) : none);
const oneLineEach = (o) => `{\n${Object.keys(o).sort().map((k) => `  ${JSON.stringify(k)}: ${JSON.stringify(o[k])}`).join(',\n')}\n}\n`;

const CALLS = new Set(['t', 'tn', 'tx', 'tDisplay']);
const quietKeys = new Set(['class', 'id', 'type', 'kind', 'icon', 'href', 'file', 'name', 'key', 'style', 'role', 'for', 'src', 'rel', 'method', 'd', 'viewBox', 'autocomplete', 'inputmode', 'data', 'area', 'symbol', 'fontFamily', 'textAlign', 'variant', 'cls', 'slot']);
const quietCalls = new Set(['addEventListener', 'removeEventListener', 'querySelector', 'querySelectorAll', 'closest', 'matches', 'getAttribute', 'setAttribute', 'hasAttribute', 'removeAttribute', 'icon', 'can', 'contains', 'remove', 'toggle', 'getElementById', 'createElement', 'Event', 'CustomEvent', 'startsWith', 'endsWith', 'includes', 'has', 'get', 'set', 'split', 'join', 'setProperty', 'url', 'loadCss', 'matchMedia', 'createElementNS', 'warn', 'log', 'error', 'TypeError']);
const GERMAN = /[äöüßÄÖÜ„“]|\b(aber|alle|als|am|an|auf|aus|bei|bis|bitte|das|dein|deine|den|der|die|dies|du|ein|eine|es|fertig|geht|gerade|hier|im|ist|jeder|jetzt|kein|keine|mit|nach|nicht|noch|nur|oder|seit|sich|sind|tippe|um|und|uhr|vom|von|vor|was|wird|zeigen|zu|zum|zur)\b/i;
const looks = (s) => {
  const x = s.replace(/\{\w*\}/g, '').trim();
  if (!/[A-Za-zÄÖÜäöüß]{2}/.test(x) || /^(\/|#|\.|https?:|--|image\/|text\/|application\/)/.test(x)) return false;
  return /[äöüßÄÖÜ„“…–]/.test(x) || (/^[A-Z][a-zA-Z]*[a-z]/.test(x) && !/^[A-Z]\w*[a-z][A-Z]/.test(x)) || (/[A-Za-z]{2,}[,.:]? [A-Za-z{]/.test(s) && !/[;=]|--/.test(x)) || (GERMAN.test(x) && / /.test(x));
};
const kids = (n) => Object.entries(n).flatMap(([k, v]) => (Array.isArray(v) ? v : [v]).filter((x) => x && typeof x.type === 'string').map((x) => [k, x]));
const parse = (src) => acorn.parse(src, { ecmaVersion: 'latest', sourceType: 'module', locations: true });
const names = (p) => (!p ? [] : p.type === 'Identifier' ? [p.name] : p.type === 'AssignmentPattern' ? names(p.left) : p.type === 'RestElement' ? names(p.argument) : p.type === 'ObjectPattern' ? p.properties.flatMap((x) => names(x.value || x)) : p.type === 'ArrayPattern' ? p.elements.flatMap(names) : []);
/** Names a function or block declares itself: a parameter `t` hides the import. */
const declared = (n) => [...(n.params || []).flatMap(names), ...names(n.param), ...(n.type === 'BlockStatement' ? n.body : [n.init, n.left].filter(Boolean)).flatMap((x) => (x.type === 'VariableDeclaration' ? x.declarations.flatMap((d) => names(d.id)) : []))];

/** Every string that may be read by people, and every call of t, tn, tx, tDisplay. */
function scan(src) {
  const found = []; const calls = [];
  (function visit(n, par, key, hidden) {
    const here = declared(n).filter((x) => CALLS.has(x));
    if (here.length) hidden = [...hidden, ...here];
    if (n.type === 'CallExpression' && CALLS.has(n.callee.name) && !hidden.includes(n.callee.name)) {
      const pair = n.callee.name === 'tn';
      const fixed = (pair ? n.arguments.slice(1, 3) : n.arguments.slice(0, 1)).map((a) => (a?.type === 'Literal' ? a.value : null));
      calls.push({ node: n, line: n.loc.start.line, key: fixed.length && fixed.every((x) => typeof x === 'string') ? fixed.join(' || ') : null, values: n.arguments[pair ? 3 : 1] });
      n.arguments.forEach((a, i) => { if (!(pair ? i === 1 || i === 2 : i === 0)) visit(a, n, 'arguments', hidden); });
      return;
    }
    // t.canvas: a leftover variable t that is now the function.
    if (n.type === 'MemberExpression' && CALLS.has(n.object.name) && !hidden.includes(n.object.name)) calls.push({ node: n, line: n.loc.start.line, key: null });
    let text = null; let values = [];
    if (n.type === 'Literal' && typeof n.value === 'string') text = n.value;
    if (n.type === 'TemplateLiteral') { values = n.expressions; text = n.quasis.map((q, i) => q.value.cooked + (i < values.length ? `{${i}}` : '')).join(''); }
    if (text !== null && looks(text)) {
      const call = par && /^(Call|New)Expression$/.test(par.type) && key === 'arguments' ? par.callee.name ?? par.callee.property?.name : null;
      const quiet = (par?.type === 'Property' && key === 'key') || ['ImportDeclaration', 'SwitchCase', 'TaggedTemplateExpression', 'MemberExpression'].includes(par?.type)
        || (par?.type === 'BinaryExpression' && /^[!=]==?$/.test(par.operator)) || (par?.type === 'Property' && quietKeys.has(par.key.name ?? par.key.value) && !/ /.test(text)) || quietCalls.has(call) || (call === 'h' && par.arguments[0] === n);
      if (!quiet) found.push({ node: n, line: n.loc.start.line, text, values, joined: par?.type === 'BinaryExpression', plural: call === 'plural', hidden: hidden.includes('t') });
    }
    for (const [k, v] of kids(n)) if (!(n.type === 'Property' && n.shorthand && k === 'key')) visit(v, n, k, hidden);
  })(parse(src), null, null, []);
  return { found, calls };
}
const walk = (dir, end) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.name.startsWith('.') ? [] : e.isDirectory() ? walk(join(dir, e.name), end) : e.name.endsWith(end) ? [join(dir, e.name)] : []));
const sources = () => walk(join(WEB, 'js'), '.js').map((p) => relative(WEB, p));
const source = (file, root = rootOf(file)) => readFileSync(join(root, file), 'utf8');
const placeholders = (s) => [...new Set(String(s).match(/\{\w+\}/g) || [])].sort().join();

function list(out, files) {
  const rows = [];
  for (const file of files) for (const f of scan(source(file)).found) {
    const used = [];
    const name = (e, i) => {
      const own = e.type === 'Identifier' ? e.name : e.type === 'MemberExpression' && !e.computed ? e.property.name : e.type === 'CallExpression' ? [...e.arguments.map((a) => a.name ?? a.property?.name), e.callee.name].find((x) => x && !CALLS.has(x)) : null;
      const pick = own && !used.includes(own) ? own : `x${i + 1}`;
      used.push(pick); return pick;
    };
    const vars = f.values.map(name);
    const why = [f.plural && 'plural', f.joined && 'joined', f.hidden && 't is hidden here', f.values.some((v) => !['Identifier', 'MemberExpression', 'CallExpression'].includes(v.type)) && 'has parts'].filter(Boolean).join(', ');
    rows.push({ f: file, z: f.line, at: f.node.start, de: f.text.replace(/\{(\d+)\}/g, (_, i) => `{${vars[i]}}`), en: '', ...(why ? { hand: why } : {}) });
  }
  writeFileSync(out, `[\n${rows.map((r) => JSON.stringify(r)).join(',\n')}\n]\n`);
  console.log(`${rows.length} texts, ${rows.filter((r) => r.hand).length} to look at by hand -> ${out}`);
}
const quote = (s) => `'${s.replace(/\\/g, '\\\\').replace(/'/g, "\\'").replace(/\n/g, '\\n')}'`;
function addImport(src, file, wanted) {
  const old = /^import \{ (.+) \} from '([^']*\/sprache\.js)';$/m.exec(src);
  if (old) return src.replace(old[0], `import { ${[...new Set([...old[1].split(', '), ...wanted])].join(', ')} } from '${old[2]}';`);
  const path = file.startsWith('portal/') ? '/static/js/core/sprache.js' : relative(dirname(file), 'js/core/sprache.js').replace(/^(?!\.)/, './');
  const line = `import { ${wanted.join(', ')} } from '${path}';\n`;
  const at = [...src.matchAll(/^import .*;$/gm)].at(-1);
  const pos = at ? at.index + at[0].length + 1 : /^(\/\/.*\n)*/.exec(src)[0].length;
  return src.slice(0, pos) + line + src.slice(pos);
}
function insert(path) {
  const rows = readJson(path).filter((r) => r.en && r.en !== '-');
  const work = [];
  for (const file of new Set(rows.map((r) => r.f))) {
    let src = source(file);
    const dict = work.find((w) => w.path === dictOf(file))?.dict || readJson(dictOf(file));
    const { found } = scan(src);
    for (const r of rows.filter((x) => x.f === file).sort((a, b) => b.at - a.at)) {
      const f = found.find((x) => x.node.start === r.at);
      const where = `${file}:${r.z}`;
      if (!f || f.text.replace(/\{\d+\}/g, '{}') !== r.de.replace(/\{\w+\}/g, '{}')) throw new Error(`${where}: the code has changed, make a new list`);
      if (rows.some((o) => o !== r && o.f === file && o.at > f.node.start && o.at < f.node.end)) throw new Error(`${where}: another text sits inside this one, do that by hand`);
      if (f.hidden) throw new Error(`${where}: t is something else here, rename that first`);
      if (placeholders(r.de) !== placeholders(r.en)) throw new Error(`${where}: placeholders differ`);
      if (dict[r.en] !== undefined && dict[r.en] !== r.de) throw new Error(`${where}: "${r.en}" already means "${dict[r.en]}", write "${r.en}|context"`);
      dict[r.en] = r.de;
      const vars = (r.de.match(/\{\w+\}/g) || []).map((x) => x.slice(1, -1));
      const values = f.values.map((v, i) => { const code = src.slice(v.start, v.end); return code === vars[i] ? code : `${vars[i]}: ${code}`; });
      src = `${src.slice(0, f.node.start)}t(${quote(r.en)}${values.length ? `, { ${values.join(', ')} }` : ''})${src.slice(f.node.end)}`;
    }
    work.push({ path: dictOf(file), dict, file, src: addImport(src, file, ['t']) });
  }
  for (const w of work) { writeFileSync(join(rootOf(w.file), w.file), w.src); writeFileSync(w.path, oneLineEach(w.dict)); }
  console.log(`${rows.length} texts put in, ${work.length} files`);
}

const OPEN = join(HERE, 'offen.json');
const EXCEPT = join(HERE, 'ausnahmen.json');
/** All complaints. offen.json lists the files nobody has translated yet; it only gets shorter. */
export function complaints() {
  const out = []; const used = new Set(); const dict = {};
  // The frame is built with its own dictionaries only, the cloud with both.
  const own = Object.assign({}, ...walk(join(WEB, 'texte/de'), '.json').map((p) => readJson(p)));
  for (const path of ROOTS.flatMap((r) => walk(join(r, 'texte/de'), '.json'))) for (const [k, v] of Object.entries(readJson(path))) {
    if (dict[k] !== undefined && JSON.stringify(dict[k]) !== JSON.stringify(v)) out.push(`two German texts for "${k}"`);
    dict[k] = v;
    const [en, de] = [k.split(' || '), [v].flat()];
    if (en.length !== de.length || en.some((x, i) => placeholders(x) !== placeholders(de[i]))) out.push(`placeholders or forms differ: "${k}"`);
  }
  const open = readJson(OPEN, []); const except = readJson(EXCEPT);
  for (const file of sources()) {
    const { found, calls } = scan(source(file));
    for (const c of calls) {
      const where = `${file}:${c.line}`;
      if (c.key === null) { out.push(`${where}: the sentence must stand in the call`); continue; }
      used.add(c.key);
      if ((file.startsWith('portal/') ? dict : own)[c.key] === undefined) out.push(`${where}: German missing for "${c.key}"`);
      if (c.values?.type === 'ObjectExpression' && !c.values.properties.some((p) => p.type === 'SpreadElement')) {
        const given = c.values.properties.map((p) => p.key.name ?? p.key.value);
        for (const p of placeholders(c.key).match(/\w+/g) || []) if (!given.includes(p) && !(p === 'n' && c.node.callee.name === 'tn')) out.push(`${where}: no value for {${p}}`);
      }
    }
    const rest = found.filter((f) => GERMAN.test(f.text) && except[file]?.[f.text] === undefined);
    if (!open.includes(file)) out.push(...rest.map((f) => `${file}:${f.line}: still German: ${f.text.slice(0, 80)}`));
    else if (!rest.length) out.push(`${file}: translated, take it out of offen.json`);
  }
  for (const f of open) if (!existsSync(join(rootOf(f), f))) out.push(`${f}: in offen.json but gone`);
  for (const path of ROOTS.flatMap((r) => readdirSync(r).filter((n) => n.endsWith('.html')).map((n) => join(r, n)))) for (const [, k] of readFileSync(path, 'utf8').matchAll(/\[\[(.+?)\]\]/g)) {
    used.add(k);
    if (dict[k] === undefined) out.push(`${path}: German missing for "${k}"`);
  }
  for (const k of Object.keys(dict)) if (!used.has(k)) out.push(`not used any more: "${k}"`);
  return { out, open: open.length, texts: Object.keys(dict).length };
}

/** German sentences of a file, translated calls put back. Values count as {}. */
function german(src, dict) {
  const { found, calls } = scan(src);
  return [...found.map((f) => f.text), ...calls.flatMap((c) => [dict[c.key] ?? `??? ${c.key}`].flat())].map((s) => s.replace(/\{\w+\}/g, '{}')).sort();
}
function compare(old, files) {
  let changed = 0;
  const dict = Object.assign({}, ...ROOTS.flatMap((r) => walk(join(r, 'texte/de'), '.json')).map((p) => readJson(p)));
  for (const file of files) {
    const [a, b] = [german(source(file, old), {}), german(source(file), dict)];
    const minus = (x, y) => { const rest = [...y]; return x.filter((s) => { const i = rest.indexOf(s); if (i >= 0) rest.splice(i, 1); return i < 0; }); };
    for (const [sign, l] of [['-', minus(a, b)], ['+', minus(b, a)]]) for (const s of l) { changed++; console.log(`${file} ${sign} ${s}`); }
  }
  console.log(changed ? `${changed} differences, look at each` : 'German is the same');
}

const [,, command, ...args] = process.argv;
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  if (command === 'liste') list(args[0], args.slice(1));
  else if (command === 'einsetzen') insert(args[0]);
  else if (command === 'vergleich') compare(args[0], args.slice(1));
  else if (command === 'offen') { writeFileSync(OPEN, `${JSON.stringify(sources().filter((f) => scan(source(f)).found.some((x) => GERMAN.test(x.text))), null, 1)}\n`); }
  else if (command === 'pruefen') { const r = complaints(); console.log(r.out.join('\n')); console.log(`${r.out.length} complaints, ${r.texts} texts, ${r.open} files still open`); process.exitCode = r.out.length ? 1 : 0; }
  else { console.error('liste | einsetzen | vergleich | pruefen'); process.exitCode = 2; }
}
