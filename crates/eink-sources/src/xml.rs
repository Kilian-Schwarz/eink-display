//! Gerade genug XML für Feeds: Marken, Text, CDATA. Nachsichtig, wo Feeds es
//! nötig haben.

use crate::text::unescape;

#[derive(Debug, PartialEq)]
pub(crate) enum Token<'a> {
    /// `empty` steht für `<name/>`.
    Open {
        name: &'a str,
        empty: bool,
    },
    Close(&'a str),
    Text(String),
}

pub(crate) struct Tokens<'a> {
    rest: &'a str,
}

pub(crate) fn tokens(xml: &str) -> Tokens<'_> {
    Tokens { rest: xml }
}

impl<'a> Tokens<'a> {
    /// Überspringt bis hinter `end`; fehlt es, ist die Datei zu Ende.
    fn skip(&mut self, end: &str) -> &'a str {
        let rest = self.rest;
        match rest.find(end) {
            Some(i) => {
                self.rest = &rest[i + end.len()..];
                &rest[..i]
            }
            None => {
                self.rest = "";
                ""
            }
        }
    }

    /// Ende einer Marke; `>` in Attributwerten zählt nicht.
    fn tag_end(tag: &str) -> Option<usize> {
        let mut quote = None;
        for (i, b) in tag.bytes().enumerate() {
            match (quote, b) {
                (None, b'>') => return Some(i),
                (None, b'"' | b'\'') => quote = Some(b),
                (Some(q), _) if b == q => quote = None,
                _ => {}
            }
        }
        None
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        loop {
            if self.rest.is_empty() {
                return None;
            }
            if let Some(after) = self.rest.strip_prefix("<![CDATA[") {
                self.rest = after;
                return Some(Token::Text(self.skip("]]>").to_string()));
            }
            if self.rest.starts_with("<!--") {
                self.skip("-->");
            } else if self.rest.starts_with("<?") {
                self.skip("?>");
            } else if self.rest.starts_with("<!") {
                self.skip(">");
            } else if let Some(tag) = self.rest.strip_prefix('<') {
                let Some(end) = Self::tag_end(tag) else {
                    self.rest = "";
                    return None;
                };
                self.rest = &tag[end + 1..];
                let tag = &tag[..end];
                if let Some(name) = tag.strip_prefix('/') {
                    return Some(Token::Close(name.trim()));
                }
                let empty = tag.ends_with('/');
                let name = tag
                    .trim_end_matches('/')
                    .split_ascii_whitespace()
                    .next()
                    .unwrap_or_default();
                return Some(Token::Open { name, empty });
            } else {
                let end = self.rest.find('<').unwrap_or(self.rest.len());
                let (text, rest) = self.rest.split_at(end);
                self.rest = rest;
                return Some(Token::Text(unescape(text)));
            }
        }
    }
}
