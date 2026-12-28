//! Which language a browser gets, the same on the frame and in the cloud app.

pub use eink_text::Lang;

/// The choice made with the switch, `Cookie` header.
pub fn chosen(cookies: &str) -> Option<Lang> {
    cookies.split(';').find_map(|c| match c.trim() {
        "eink_sprache=de" => Some(Lang::De),
        "eink_sprache=en" => Some(Lang::En),
        _ => None,
    })
}

/// What the browser asks for, `Accept-Language` header: the better placed of
/// the two, English for any other language, nothing without a usable header.
pub fn wanted(accept: &str) -> Option<Lang> {
    let mut best: Option<(f32, Lang)> = None;
    let mut other = false;
    for part in accept.split(',') {
        let mut it = part.split(';').map(str::trim);
        let tag = it.next().unwrap_or("").to_ascii_lowercase();
        let q = it.find_map(|p| p.strip_prefix("q=")).map_or(1.0, |q| q.parse().unwrap_or(0.0));
        if q <= 0.0 || tag.is_empty() || tag == "*" {
            continue;
        }
        let lang = match tag.split('-').next() {
            Some("de") => Lang::De,
            Some("en") => Lang::En,
            _ => {
                other = true;
                continue;
            }
        };
        if best.is_none_or(|(b, _)| q > b) {
            best = Some((q, lang));
        }
    }
    best.map(|(_, l)| l).or(other.then_some(Lang::En))
}

pub fn choose(cookies: &str, accept: &str) -> Lang {
    chosen(cookies).or_else(|| wanted(accept)).unwrap_or(Lang::De)
}

/// Sent again with every page: browsers drop cookies set by a script after days.
pub fn cookie(lang: Lang, secure: bool) -> String {
    format!("eink_sprache={}; Path=/; Max-Age=31536000; SameSite=Lax{}", lang.code(), if secure { "; Secure" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_then_browser_then_german() {
        for (cookies, accept, want) in [
            ("", "", Lang::De),
            ("", "*", Lang::De),
            ("", "de-DE,de;q=0.9,en;q=0.8", Lang::De),
            ("", "en-US,en;q=0.9,de;q=0.8", Lang::En),
            ("", "fr-FR,fr;q=0.9", Lang::En),
            ("", "fr, en;q=0.4, de;q=0.6", Lang::De),
            ("", "de;q=0, it", Lang::En),
            ("a=1; eink_sprache=en", "de", Lang::En),
            ("eink_sprache=de;b=2", "en", Lang::De),
            ("eink_sprache=fr", "de", Lang::De),
            ("xeink_sprache=en", "", Lang::De),
        ] {
            assert_eq!(choose(cookies, accept), want, "{cookies:?} {accept:?}");
        }
    }
}
