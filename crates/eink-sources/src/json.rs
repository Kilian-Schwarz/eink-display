//! Freie JSON- oder Textquellen.

use eink_core::FetchError;
use serde_json::Value;

const TEXT_CHARS: usize = 200;

/// JSON bleibt JSON. Reiner Text (etwa `21.5 °C`) wird zu einer Zeichenkette;
/// kaputtes JSON und Webseiten sind ein Fehler.
pub(crate) fn parse(body: &[u8]) -> Result<Value, FetchError> {
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    if let Ok(value) = serde_json::from_slice(body) {
        return Ok(value);
    }
    let text = std::str::from_utf8(body)
        .map_err(|_| FetchError::Invalid)?
        .trim();
    if text.is_empty() || text.starts_with(['{', '[', '<']) {
        return Err(FetchError::Invalid);
    }
    Ok(Value::String(match text.char_indices().nth(TEXT_CHARS) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_string(),
    }))
}

/// Pfad in Punktschreibweise, Listen über die Nummer: `data.werte.0`. Ein
/// leerer Pfad meint das ganze Dokument.
pub fn json_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() {
        return Some(value);
    }
    path.split('.')
        .try_fold(value, |current, part| match current {
            Value::Object(map) => map.get(part),
            Value::Array(list) => list.get(part.parse::<usize>().ok()?),
            _ => None,
        })
}

/// Wert ohne Anführungszeichen, wie er auf dem Bild stehen soll.
pub fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
