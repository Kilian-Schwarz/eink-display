//! RSS 2.0, RSS 1.0 (RDF) und Atom.

use eink_core::{FetchError, NewsItem};
use jiff::Timestamp;

use crate::text::{decode, plain};
use crate::xml::{tokens, Token};

const MAX_ITEMS: usize = 50;
const TITLE_CHARS: usize = 300;
const SUMMARY_CHARS: usize = 500;
/// So viel Text wird je Feld höchstens gesammelt.
const FIELD_BYTES: usize = 16 * 1024;

const TITLE: usize = 0;
const SUMMARY: usize = 1;
const DATE: usize = 2;

/// Feld und Rang: Bei mehreren gewinnt der kleinere Rang.
fn field(name: &str) -> Option<(usize, u8)> {
    Some(match name {
        "title" => (TITLE, 0),
        "description" | "summary" => (SUMMARY, 0),
        "content" | "content:encoded" => (SUMMARY, 1),
        "pubDate" | "published" => (DATE, 0),
        "dc:date" => (DATE, 1),
        "updated" => (DATE, 2),
        _ => return None,
    })
}

#[derive(Default)]
struct Draft {
    values: [Option<(u8, String)>; 3],
    /// Offene fremde Marken zwischen Eintrag und Feld.
    depth: usize,
    open: Option<(usize, u8, String)>,
}

impl Draft {
    fn finish(mut self) -> Option<NewsItem> {
        let mut take = |i: usize| self.values[i].take().map(|(_, v)| v).unwrap_or_default();
        let title = plain(&take(TITLE), TITLE_CHARS);
        let summary = plain(&take(SUMMARY), SUMMARY_CHARS);
        let published = date(take(DATE).trim());
        (!title.is_empty()).then_some(NewsItem {
            title,
            summary,
            published,
        })
    }
}

fn date(s: &str) -> Option<Timestamp> {
    if let Ok(t) = s.parse() {
        return Some(t);
    }
    // `jiff` kennt nur die Zonennamen aus dem Mailstandard.
    let s = s.replace("CEST", "+0200").replace("CET", "+0100");
    jiff::fmt::rfc2822::parse(&s).ok().map(|z| z.timestamp())
}

fn local(name: &str) -> &str {
    name.strip_prefix("atom:")
        .or_else(|| name.strip_prefix("rss:"))
        .unwrap_or(name)
}

pub(crate) fn parse(body: &[u8]) -> Result<Vec<NewsItem>, FetchError> {
    let xml = decode(body);
    let mut root: Option<&str> = None;
    let mut closed = false;
    let mut draft: Option<Draft> = None;
    let mut items = Vec::new();

    for token in tokens(&xml) {
        let Some(root_name) = root else {
            match token {
                Token::Open { name, .. } if matches!(local(name), "rss" | "feed" | "rdf:RDF") => {
                    root = Some(name);
                }
                Token::Text(t) if t.trim().is_empty() => {}
                _ => return Err(FetchError::Invalid),
            }
            continue;
        };
        let Some(d) = draft.as_mut() else {
            match token {
                Token::Open { name, empty: false } if matches!(local(name), "item" | "entry") => {
                    draft = Some(Draft::default());
                }
                Token::Close(name) if name == root_name => closed = true,
                _ => {}
            }
            continue;
        };
        match token {
            Token::Close(name) if matches!(local(name), "item" | "entry") => {
                items.extend(draft.take().and_then(Draft::finish));
                if items.len() == MAX_ITEMS {
                    return Ok(items);
                }
            }
            Token::Text(text) => {
                if let Some((_, _, value)) = d.open.as_mut() {
                    if value.len() < FIELD_BYTES {
                        value.push_str(&text);
                    }
                }
            }
            Token::Open { name, empty } => {
                if d.open.is_some() {
                    // Markup im Feld (Atom „xhtml“): Text weiter sammeln.
                    if let Some((_, _, value)) = d.open.as_mut() {
                        value.push(' ');
                    }
                } else if !empty {
                    match field(local(name)) {
                        Some((i, rank)) if d.depth == 0 => d.open = Some((i, rank, String::new())),
                        _ => d.depth += 1,
                    }
                }
            }
            Token::Close(name) => match &d.open {
                Some((i, rank, _)) if field(local(name)) == Some((*i, *rank)) => {
                    if let Some((i, rank, value)) = d.open.take() {
                        let better = d.values[i].as_ref().is_none_or(|(old, _)| rank < *old);
                        if better && !value.trim().is_empty() {
                            d.values[i] = Some((rank, value));
                        }
                    }
                }
                Some(_) => {}
                None => d.depth = d.depth.saturating_sub(1),
            },
        }
    }
    if closed {
        Ok(items)
    } else {
        Err(FetchError::Invalid)
    }
}
