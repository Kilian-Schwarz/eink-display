//! Zeilenweises Lesen ohne Kopie der Datei. Umbrüche werden erst aufgelöst,
//! wenn die Zeile gebraucht wird; große Anhänge kosten so keinen Speicher.

use std::borrow::Cow;

/// Mehr braucht keine Eigenschaft, die hier gelesen wird.
const MAX_LINE: usize = 256 * 1024;

pub struct Lines<'a> {
    rest: &'a [u8],
}

/// Eine logische Zeile, Umbrüche noch enthalten.
#[derive(Clone, Copy)]
pub struct Raw<'a> {
    bytes: &'a [u8],
    /// Falsch, wenn die Datei mitten in der Zeile endet.
    pub complete: bool,
}

fn is_eol(b: u8) -> bool {
    b == b'\n' || b == b'\r'
}

impl<'a> Lines<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Lines {
            rest: bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes),
        }
    }
}

impl<'a> Iterator for Lines<'a> {
    type Item = Raw<'a>;

    fn next(&mut self) -> Option<Raw<'a>> {
        let start = self.rest.iter().position(|b| !is_eol(*b))?;
        let s = &self.rest[start..];
        let mut i = 0;
        loop {
            i += s[i..]
                .iter()
                .position(|b| is_eol(*b))
                .unwrap_or(s.len() - i);
            let end = i;
            // Auch `\r\r\n` und Leerzeilen zwischen den Teilen.
            i += s[i..]
                .iter()
                .position(|b| !is_eol(*b))
                .unwrap_or(s.len() - i);
            if !matches!(s.get(i), Some(b' ' | b'\t')) {
                self.rest = &s[i..];
                return Some(Raw {
                    bytes: &s[..end],
                    complete: end < s.len(),
                });
            }
        }
    }
}

impl Raw<'_> {
    /// Bytes ohne Umbrüche.
    fn unfolded(&self) -> impl Iterator<Item = u8> + '_ {
        let mut after_eol = false;
        self.bytes.iter().copied().filter(move |b| {
            if is_eol(*b) {
                after_eol = true;
                return false;
            }
            !std::mem::take(&mut after_eol)
        })
    }

    /// Name der Eigenschaft in Großbuchstaben, `""` wenn keiner erkennbar ist.
    pub fn name<'b>(&self, buf: &'b mut [u8; 32]) -> &'b str {
        for (n, b) in self.unfolded().enumerate() {
            if b == b':' || b == b';' {
                return std::str::from_utf8(&buf[..n]).unwrap_or("").trim();
            }
            if n == buf.len() {
                break;
            }
            buf[n] = b.to_ascii_uppercase();
        }
        ""
    }

    pub fn unfold_into(&self, buf: &mut Vec<u8>) {
        buf.clear();
        buf.extend(self.unfolded().take(MAX_LINE));
        if buf.len() == MAX_LINE {
            // Kein halbes UTF-8-Zeichen am Ende stehen lassen.
            while buf.last().is_some_and(|b| *b >= 0x80) {
                buf.pop();
            }
        }
    }
}

pub struct Prop<'a> {
    params: &'a [u8],
    pub value: &'a [u8],
}

/// Position des ersten `sep` außerhalb von Anführungszeichen.
fn find_unquoted(s: &[u8], sep: u8) -> Option<usize> {
    let mut quoted = false;
    s.iter().position(|b| {
        quoted ^= *b == b'"';
        !quoted && *b == sep
    })
}

impl<'a> Prop<'a> {
    pub fn parse(line: &'a [u8]) -> Option<Self> {
        let colon = find_unquoted(line, b':').or_else(|| line.iter().position(|b| *b == b':'))?;
        Some(Self::split_at(line, colon))
    }

    /// Für Zeitwerte: Zonennamen wie `(UTC+01:00) Berlin` stehen oft ohne
    /// Anführungszeichen da, dann trennt erst der letzte Doppelpunkt.
    pub fn parse_last_colon(line: &'a [u8]) -> Option<Self> {
        Some(Self::split_at(line, line.iter().rposition(|b| *b == b':')?))
    }

    fn split_at(line: &'a [u8], colon: usize) -> Self {
        let head = &line[..colon];
        let params = head
            .iter()
            .position(|b| *b == b';')
            .map_or(&[][..], |i| &head[i + 1..]);
        Prop {
            params,
            value: &line[colon + 1..],
        }
    }

    pub fn param(&self, name: &str) -> Option<Cow<'a, str>> {
        let mut rest = self.params;
        while !rest.is_empty() {
            let end = find_unquoted(rest, b';').unwrap_or(rest.len());
            let (one, tail) = rest.split_at(end);
            rest = tail.get(1..).unwrap_or(&[]);
            if let Some(eq) = one.iter().position(|b| *b == b'=') {
                if one[..eq].trim_ascii().eq_ignore_ascii_case(name.as_bytes()) {
                    let v = one[eq + 1..].trim_ascii();
                    let v = v.strip_prefix(b"\"").unwrap_or(v);
                    return Some(decode(v.strip_suffix(b"\"").unwrap_or(v)));
                }
            }
        }
        None
    }

    pub fn text(&self) -> Cow<'a, str> {
        decode(self.value)
    }
}

/// UTF-8, sonst Windows-1252.
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match std::str::from_utf8(bytes) {
        Ok(s) => Cow::Borrowed(s),
        Err(_) => Cow::Owned(
            bytes
                .iter()
                .map(|b| match b {
                    0x80..=0x9f => HIGH[usize::from(b - 0x80)],
                    _ => char::from(*b),
                })
                .collect(),
        ),
    }
}

/// Löst `\,`, `\;`, `\\` und `\n` auf. Umbrüche werden zu `newline`,
/// Leerraum wird zusammengefasst, nach `max` Zeichen ist Schluss.
pub fn plain_text(s: &str, newline: &str, max: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    // Trenner, der erst vor dem nächsten sichtbaren Zeichen geschrieben wird.
    let mut gap = "";
    let mut chars = s.chars().peekable();
    while let Some(mut c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some('n' | 'N') => {
                    chars.next();
                    c = '\n';
                }
                Some(',' | ';' | '\\' | ':' | '"') => c = chars.next().unwrap_or(c),
                _ => {}
            }
        }
        if c == '\n' {
            gap = newline;
        } else if c.is_whitespace() || c.is_control() {
            if gap.is_empty() {
                gap = " ";
            }
        } else {
            if !out.is_empty() {
                out.push_str(gap);
                count += gap.len();
            }
            gap = "";
            if count >= max {
                break;
            }
            out.push(c);
            count += 1;
        }
    }
    out.truncate(out.trim_end().len());
    out.shrink_to_fit();
    out
}
