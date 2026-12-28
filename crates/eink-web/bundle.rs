//! Macht aus einem ES-Modul einen Funktionsrumpf für das Bündel (`build.rs`);
//! die Tests laufen mit denen von `eink-web`.

use std::fmt::Write as _;

/// Quelltext ohne Kommentare, Einrückung und Leerzeilen. `code[i]` ist `false`
/// für Bytes in Zeichenketten, Vorlagen-Zeichenketten und regulären Ausdrücken.
struct Slim {
    text: String,
    code: Vec<bool>,
}

impl Slim {
    fn push(&mut self, s: &str, code: bool) {
        self.text.push_str(s);
        self.code.resize(self.text.len(), code);
    }

    /// Leerraum am Zeilenende weg, höchstens ein Umbruch.
    fn line_end(&mut self) {
        while self.code.last() == Some(&true) && self.text.ends_with([' ', '\t', '\r']) {
            self.text.pop();
            self.code.pop();
        }
        if !self.text.is_empty() && !(self.code.last() == Some(&true) && self.text.ends_with('\n')) {
            self.push("\n", true);
        }
    }

    /// Beginnt nach dem bisher Gelesenen mit `/` ein regulärer Ausdruck?
    fn regex_may_start(&self) -> bool {
        let before = self.text.trim_end();
        let Some(last) = before.chars().last() else { return true };
        if !self.code[before.len() - last.len_utf8()] {
            return false; // Zeichenkette davor: geteilt durch
        }
        if last.is_alphanumeric() || "_$".contains(last) {
            let word = before.rsplit(|c: char| !(c.is_alphanumeric() || "_$".contains(c))).next();
            const WORDS: [&str; 11] = [
                "return", "typeof", "case", "in", "of", "delete", "void", "throw", "else", "do", "await",
            ];
            return word.is_some_and(|w| WORDS.contains(&w));
        }
        !")]}".contains(last)
    }
}

/// Länge der Zeichenkette ab `s[0]` samt Anführungszeichen.
fn quoted(s: &str) -> usize {
    let quote = s.as_bytes()[0];
    let mut escaped = false;
    for (i, b) in s.bytes().enumerate().skip(1) {
        match b {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b if b == quote => return i + 1,
            _ => {}
        }
    }
    panic!("Zeichenkette ohne Ende: {:.60}", s);
}

/// Länge des regulären Ausdrucks ab `s[0]` ohne die Schalter dahinter.
fn regex(s: &str) -> usize {
    let (mut escaped, mut class) = (false, false);
    for (i, b) in s.bytes().enumerate().skip(1) {
        match b {
            b'\n' => break,
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => return i + 1,
            _ => {}
        }
    }
    panic!("Regulärer Ausdruck ohne Ende: {:.60}", s);
}

/// Text einer Vorlagen-Zeichenkette bis einschließlich `` ` `` oder `${`.
fn template(s: &str) -> (usize, bool) {
    let mut escaped = false;
    for (i, b) in s.bytes().enumerate() {
        match b {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'`' => return (i + 1, false),
            b'$' if s.as_bytes().get(i + 1) == Some(&b'{') => return (i + 2, true),
            _ => {}
        }
    }
    panic!("Vorlagen-Zeichenkette ohne Ende: {:.60}", s);
}

fn slim(source: &str) -> Slim {
    let mut out = Slim { text: String::new(), code: Vec::new() };
    // Offene Klammern je `${`, in dem wir stecken.
    let mut inside: Vec<u32> = Vec::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        let mut take = c.len_utf8();
        if rest.starts_with("//") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
            continue;
        }
        if let Some(body) = rest.strip_prefix("/*") {
            let end = body.find("*/").expect("Kommentar ohne Ende");
            rest = &body[end + 2..];
            if body[..end].contains('\n') {
                out.line_end();
                rest = rest.trim_start_matches([' ', '\t']);
            } else if !out.text.is_empty() && !out.text.ends_with('\n') {
                out.push(" ", true);
            } else {
                rest = rest.trim_start_matches([' ', '\t']);
            }
            continue;
        }
        let mut resume = c == '`';
        match c {
            '\n' => {
                out.line_end();
                rest = rest.trim_start();
                continue;
            }
            '\'' | '"' => {
                take = quoted(rest);
                out.push(&rest[..take], false);
            }
            '/' if out.regex_may_start() => {
                take = regex(rest);
                out.push(&rest[..take], false);
            }
            '}' if inside.last() == Some(&0) => {
                inside.pop();
                out.push("}", true);
                resume = true;
            }
            _ => {
                match (c, inside.last_mut()) {
                    ('{', Some(n)) => *n += 1,
                    ('}', Some(n)) => *n -= 1,
                    _ => {}
                }
                out.push(&rest[..take], c != '`');
            }
        }
        rest = &rest[take..];
        if resume {
            let (len, opens) = template(rest);
            out.push(&rest[..len], false);
            rest = &rest[len..];
            if opens {
                inside.push(0);
            }
        }
    }
    out.line_end();
    out
}

/// Ein ES-Modul als Funktionsrumpf samt den Modulen, die es braucht. Verstanden
/// wird nur, was unsere Dateien benutzen: Einfuhren in einer Zeile, `export`
/// vor `const`, `function`, `async function` und `class`. Alles andere bricht
/// den Bau ab.
#[allow(dead_code)]
pub fn module(name: &str, source: &str) -> (String, Vec<String>) {
    let dir = name.rsplit_once('/').map_or("", |(d, _)| d);
    let slim = slim(source);
    let (mut out, mut exports, mut needs) = (String::new(), Vec::new(), Vec::new());
    let mut start = 0;
    while start < slim.text.len() {
        // Umbrüche in Vorlagen-Zeichenketten gehören zum Text.
        let end = (start..slim.text.len())
            .find(|&i| slim.code[i] && slim.text.as_bytes()[i] == b'\n')
            .unwrap_or(slim.text.len());
        let (line, code) = (&slim.text[start..end], &slim.code[start..end]);
        start = end + 1;
        let bad = || -> ! { panic!("{name}: build.rs versteht diese Zeile nicht: {line}") };
        let statement = code.first() == Some(&true);
        if let Some(rest) = line.strip_prefix("import ").filter(|_| statement) {
            let Some((what, from)) = rest.split_once(" from '") else { bad() };
            let Some((from, "")) = from.split_once("';") else { bad() };
            let target = resolve(dir, from);
            let what = match what.strip_prefix("* as ") {
                Some(all) => all.to_string(),
                None if what.starts_with('{') && what.ends_with('}') => what.replace(" as ", ": "),
                None => bad(),
            };
            writeln!(out, "const {what} = need({target:?});").unwrap();
            needs.push(target);
            continue;
        }
        let mut at = 0;
        if let Some(rest) = line.strip_prefix("export ").filter(|_| statement) {
            let decl = rest.strip_prefix("async ").unwrap_or(rest);
            let decl = ["const ", "function ", "class "].iter().find_map(|k| decl.strip_prefix(k));
            let Some(decl) = decl else { bad() };
            let id: String =
                decl.chars().take_while(|c| c.is_alphanumeric() || "_$".contains(*c)).collect();
            if id.is_empty() {
                bad();
            }
            exports.push(id);
            at = "export ".len();
        }
        // Eigene Adresse und nachgeladene Bereiche; die stecken schon im Bündel.
        while let Some(i) = (at..line.len()).find(|&i| code[i] && line.as_bytes()[i..].starts_with(b"import")) {
            let rest = &line[i..];
            let word = |c: char| c.is_alphanumeric() || "_$.".contains(c);
            out.push_str(&line[at..i]);
            at = if line[..i].ends_with(word) {
                out.push_str("import");
                i + "import".len()
            } else if rest.starts_with("import.meta.url") {
                out.push_str("here");
                i + "import.meta.url".len()
            } else if rest.starts_with("import(area.file)") {
                out.push_str("Promise.resolve().then(() => need(new URL(area.file, 'http://x/js/core/').pathname.slice(1)))");
                i + "import(area.file)".len()
            } else if let Some((file, _)) = rest.strip_prefix("import('").and_then(|r| r.split_once("')")) {
                write!(out, "Promise.resolve().then(() => need({:?}))", resolve(dir, file)).unwrap();
                i + "import('')".len() + file.len()
            } else {
                bad()
            };
        }
        out.push_str(&line[at..]);
        out.push('\n');
    }
    // Erst am Ende: `const` und Klassen haben vorher keinen Wert.
    write!(out, "Object.assign(out, {{ {} }});", exports.join(", ")).unwrap();
    (out, needs)
}

/// First string of every `t(`, `tx(`, `tDisplay(` and the pair of every `tn(`.
pub fn texts(source: &str) -> Vec<String> {
    let slim = slim(source);
    let (text, bytes) = (slim.text.as_str(), slim.text.as_bytes());
    let string = |at: usize| -> Option<(String, usize)> {
        let start = at + text[at..].len() - text[at..].trim_start().len();
        if slim.code.get(start) != Some(&false) || !matches!(bytes[start], b'\'' | b'"') {
            return None;
        }
        let len = quoted(&text[start..]);
        let mut out = String::new();
        let mut chars = text[start + 1..start + len - 1].chars();
        while let Some(c) = chars.next() {
            out.push(match c {
                '\\' => match chars.next() {
                    Some('n') => '\n',
                    Some('u' | 'x') => panic!("write the character itself: {}", &text[start..start + len]),
                    Some(c) => c,
                    None => break,
                },
                c => c,
            });
        }
        Some((out, start + len))
    };
    let mut out = Vec::new();
    for (i, _) in text.match_indices('(').filter(|&(i, _)| slim.code[i]) {
        let name = text[..i].rsplit(|c: char| !(c.is_alphanumeric() || "_$.".contains(c))).next().unwrap_or("");
        match name {
            "t" | "tx" | "tDisplay" => out.extend(string(i + 1).map(|(s, _)| s)),
            "tn" => {
                // Skip the count up to the comma on the same level.
                let mut depth = 0;
                let comma = (i + 1..text.len()).filter(|&k| slim.code[k]).find(|&k| {
                    match bytes[k] {
                        b'(' | b'[' | b'{' => depth += 1,
                        b')' | b']' | b'}' => depth -= 1,
                        _ => {}
                    }
                    depth < 0 || depth == 0 && bytes[k] == b','
                });
                let one = comma.and_then(|k| string(k + 1));
                let many = one.as_ref().and_then(|&(_, end)| string(end + text[end..].find(',')? + 1));
                if let (Some((one, _)), Some((many, _))) = (one, many) {
                    out.push(format!("{one} || {many}"));
                }
            }
            _ => {}
        }
    }
    out
}

fn resolve(dir: &str, file: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').collect();
    for p in file.split('/') {
        match p {
            "." => {}
            ".." => drop(parts.pop()),
            p => parts.push(p),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(source: &str) -> String {
        let (out, _) = module("js/pages/x.js", source);
        out.strip_suffix("Object.assign(out, {  });").expect("keine Ausfuhr").trim_end().to_string()
    }

    #[test]
    fn texts_are_found_only_in_real_calls() {
        let source = "const a = [t('It\\'s {x}', { x: t(\"in\") }), tx('b'), tDisplay('c'), at('no'), x.t('no')]; // t('no')\n\
                      const b = `${t('ü')} t('no')`; tn(list.filter((x) => f(x, 'a')).length, '{n} day', '{n} days'); t(name);";
        assert_eq!(texts(source), ["It's {x}", "in", "b", "c", "ü", "{n} day || {n} days"]);
    }

    #[test]
    fn imports_and_exports_become_plain_code() {
        let (out, needs) = module(
            "js/pages/x.js",
            "// Kopf\nimport { a, b as c } from '../core/dom.js';\nimport * as m from './model.js';\n\
             export const one = 1;\nexport async function two() {\n  return (await import('./list.js')).x;\n}\n\
             loadCss(import.meta.url, './x.css');\n",
        );
        assert_eq!(needs, ["js/core/dom.js", "js/pages/model.js"]);
        assert_eq!(
            out,
            "const { a, b: c } = need(\"js/core/dom.js\");\nconst m = need(\"js/pages/model.js\");\n\
             const one = 1;\nasync function two() {\n\
             return (await Promise.resolve().then(() => need(\"js/pages/list.js\"))).x;\n}\n\
             loadCss(here, './x.css');\nObject.assign(out, { one, two });"
        );
    }

    #[test]
    fn text_that_only_looks_like_code_stays_untouched() {
        for keep in [
            "const a = 'import(x) from // kein Kommentar';",
            "const a = \"it's /* auch keiner */ import.meta.url\";",
            "const a = `import(x) from ${b ? `// ${c}` : '}'} /* bleibt */`;",
            "const a = `\n  export const x\n  import y from 'z';\n\n  Ende`;",
            "const a = /import\\(x\\) from [/'\"`]\\/\\/ /gi.test(b);",
            "const a = b.replace(/\"/g, '').split(/[/]/);",
            "const a = (b + c) / d / e; const f = g[0] / 2; const h = '4' / 2;",
            "const a = { b: { c: `${{ d: 1 }.d}` } };",
            "obj.import(x); reimport(y);",
        ] {
            assert_eq!(body(keep), keep);
        }
    }

    /// Mehrbyte-Zeichen an jeder Stelle, an der geschnitten oder zurückgeschaut wird.
    #[test]
    fn umlauts_survive_everywhere() {
        for keep in [
            "const größe = 'Übergröße „ä“ – ü'; const ß = größe / 2;",
            "const a = `Ä${ü ? `ö${'é'}` : 'ß'}–`;",
            "const a = /[äöüß–]/gu.test('ü') / 2;",
            "const a = 'ü' / 2; const b = \"\\ä\" + '😀';",
            "return /ö/.test(ä);",
        ] {
            assert_eq!(body(keep), keep);
        }
        assert_eq!(body("/* größer */ä(); // schön – ü\n  /* Ä\n ö */ ü();"), "ä();\nü();");
    }

    #[test]
    fn comments_and_indentation_are_dropped() {
        let source = "/** import() scheitert, from 'x' */\n// import() auch\n  // export let\n\
                      if (a) { // import(x)\n    b(); /* from */ c();\n\n\n  /* zwei\n   Zeilen */ d();\n}\n\
                      const u = 'http://x'; // Ende";
        assert_eq!(body(source), "if (a) {\nb();   c();\nd();\n}\nconst u = 'http://x';");
    }

    #[test]
    #[should_panic(expected = "versteht diese Zeile nicht")]
    fn unknown_forms_stop_the_build() {
        module("js/x.js", "export { a };");
    }

    #[test]
    #[should_panic(expected = "versteht diese Zeile nicht")]
    fn unknown_dynamic_imports_stop_the_build() {
        module("js/x.js", "const a = import(name);");
    }
}
