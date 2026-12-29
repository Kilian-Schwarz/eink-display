//! Was von unterwegs geht. Server und Rahmen prüfen beide gegen diese Liste;
//! was hier fehlt, gibt es nur zu Hause.

/// Recht einer Person an einem Rahmen, aufsteigend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Recht {
    Ansehen,
    Aendern,
    /// Updates und Neustart.
    Besitzer,
}

/// Stand dieser Liste. Der Rahmen meldet ihn in `Stand::wege`; der Server lässt
/// einen Weg nur durch, wenn der Rahmen mindestens `Route::seit` meldet.
pub const WEGE: u32 = 5;

/// Ein Rahmen, der nichts meldet, kennt nur die erste Liste.
pub const fn erste() -> u32 {
    1
}

/// Was der Rahmen darauf antworten darf. Den Inhaltstyp setzt der Server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inhalt {
    Json,
    /// PNG oder JPEG, siehe [`crate::bild`].
    Bild,
}

impl Inhalt {
    pub const fn hoechstens(self) -> u64 {
        match self {
            Inhalt::Json => 4 << 20,
            Inhalt::Bild => 12 << 20,
        }
    }
}

#[derive(Debug)]
pub struct Route {
    pub methode: &'static str,
    /// Wie in `eink_web::api::router`.
    pub pfad: &'static str,
    pub recht: Recht,
    pub inhalt: Inhalt,
    /// Größte Anfrage in Bytes.
    pub anfrage: u64,
    /// Ab diesem Stand der Liste.
    pub seit: u32,
}

impl Route {
    /// Wegart für die Bremsen in Rahmen und Server; `None` bremst nicht.
    pub fn art(&self) -> Option<&'static str> {
        match (self.methode, self.pfad) {
            (_, "/api/render") => Some("vorschau"),
            ("POST", "/api/malen") => Some("malen"),
            // Holt Kalender, Nachrichten und Orte aus dem Internet.
            (_, "/api/widget_content" | "/location_search") => Some("abruf"),
            (_, "/api/device/restart" | "/api/device/update/install" | "/api/device/update/check") => Some("geraet"),
            // Jedes Speichern kann das Bild wechseln und legt eine Fassung ab.
            ("GET", _) => None,
            _ if self.seit > 1 => Some("speichern"),
            _ => None,
        }
    }
}

const KB: u64 = 1 << 10;
/// Ein Foto (der Rahmen nimmt 10 MB) samt Rand des Formulars.
pub const FOTO: u64 = 11 << 20;

const fn sehen(pfad: &'static str) -> Route {
    Route { methode: "GET", pfad, recht: Recht::Ansehen, inhalt: Inhalt::Json, anfrage: 0, seit: 1 }
}

const fn bild(pfad: &'static str) -> Route {
    Route { methode: "GET", pfad, recht: Recht::Ansehen, inhalt: Inhalt::Bild, anfrage: 0, seit: 1 }
}

const fn tun(methode: &'static str, pfad: &'static str, anfrage: u64) -> Route {
    Route { methode, pfad, recht: Recht::Aendern, inhalt: Inhalt::Json, anfrage, seit: 1 }
}

/// Mit Stand 2 dazugekommen.
const fn neu(methode: &'static str, pfad: &'static str, recht: Recht, anfrage: u64) -> Route {
    Route { methode, pfad, recht, inhalt: Inhalt::Json, anfrage, seit: 2 }
}

/// Mit Stand 3 dazugekommen: was ein zweiter Rahmen zeigt.
const fn zweiter(methode: &'static str, pfad: &'static str, anfrage: u64) -> Route {
    Route { methode, pfad, recht: Recht::Aendern, inhalt: Inhalt::Json, anfrage, seit: 3 }
}

/// Live malen: viele kleine Nachrichten.
const fn malen(methode: &'static str, anfrage: u64) -> Route {
    Route { methode, pfad: "/api/malen", recht: Recht::Aendern, inhalt: Inhalt::Json, anfrage, seit: 5 }
}

/// Mit Stand 4 dazugekommen: beim anderen Rahmen stöbern und übernehmen. Der
/// Schalter `/api/frames/shared` fehlt mit Absicht.
const fn stoebern(methode: &'static str, pfad: &'static str, anfrage: u64) -> Route {
    Route { methode, pfad, recht: Recht::Aendern, inhalt: Inhalt::Json, anfrage, seit: 4 }
}

/// Eine ganze Seite; Bilder stehen darin nur mit Namen.
const SEITE: u64 = 1 << 20;

pub static ROUTEN: &[Route] = &[
    sehen("/api/status"),
    sehen("/api/panel"),
    sehen("/api/leben"),
    bild("/api/shown.png"),
    sehen("/api/thumbs"),
    bild("/api/thumbs/image"),
    sehen("/api/photos"),
    bild("/api/media/images/thumb/{f}"),
    bild("/api/photos/{f}/panel.png"),
    bild("/image/{f}"),
    sehen("/api/albums"),
    sehen("/api/trash"),
    sehen("/api/designs"),
    sehen("/api/page-folders"),
    sehen("/api/plan"),
    sehen("/api/plan/timeline"),
    tun("POST", "/api/photos", FOTO),
    tun("PATCH", "/api/photos/{f}", 64 * KB),
    tun("POST", "/api/photos/bulk", 256 * KB),
    tun("POST", "/api/trash/{f}/restore", KB),
    tun("POST", "/api/albums", 16 * KB),
    tun("PATCH", "/api/albums/{id}", 16 * KB),
    tun("POST", "/api/show_now", 16 * KB),
    tun("DELETE", "/api/show_now", KB),
    tun("PUT", "/api/plan", 512 * KB),
    neu("GET", "/api/prefs", Recht::Ansehen, 0),
    neu("PATCH", "/api/prefs", Recht::Aendern, 64 * KB),
    neu("GET", "/settings", Recht::Aendern, 0),
    neu("POST", "/update_settings", Recht::Aendern, 16 * KB),
    neu("POST", "/api/designs", Recht::Aendern, SEITE),
    neu("GET", "/api/designs/{id}", Recht::Aendern, 0),
    neu("PUT", "/api/designs/{id}", Recht::Aendern, SEITE),
    neu("PATCH", "/api/designs/{id}", Recht::Aendern, 16 * KB),
    neu("DELETE", "/api/designs/{id}", Recht::Aendern, KB),
    neu("POST", "/api/designs/{id}/duplicate", Recht::Aendern, KB),
    neu("GET", "/api/designs/{id}/history", Recht::Aendern, 0),
    neu("GET", "/api/designs/{id}/history/{ts}", Recht::Aendern, 0),
    neu("POST", "/api/designs/{id}/history/{ts}/restore", Recht::Aendern, KB),
    neu("GET", "/api/gone-designs", Recht::Aendern, 0),
    neu("POST", "/api/gone-designs/{id}/restore", Recht::Aendern, KB),
    neu("GET", "/api/templates", Recht::Aendern, 0),
    neu("POST", "/api/templates", Recht::Aendern, SEITE),
    neu("GET", "/api/templates/{id}", Recht::Aendern, 0),
    neu("PATCH", "/api/templates/{id}", Recht::Aendern, 16 * KB),
    neu("DELETE", "/api/templates/{id}", Recht::Aendern, KB),
    neu("POST", "/api/templates/{id}/duplicate", Recht::Aendern, KB),
    neu("GET", "/api/gone-templates", Recht::Aendern, 0),
    neu("POST", "/api/gone-templates/{id}/restore", Recht::Aendern, KB),
    neu("POST", "/api/page-folders", Recht::Aendern, 16 * KB),
    neu("POST", "/api/page-folders/move", Recht::Aendern, 64 * KB),
    neu("PATCH", "/api/page-folders/{id}", Recht::Aendern, 16 * KB),
    neu("DELETE", "/api/page-folders/{id}", Recht::Aendern, KB),
    neu("POST", "/api/render", Recht::Aendern, SEITE),
    neu("POST", "/api/widget_content", Recht::Aendern, 64 * KB),
    neu("GET", "/api/widget_layouts/{type}", Recht::Aendern, 0),
    neu("GET", "/location_search", Recht::Aendern, 0),
    neu("GET", "/api/plan/history", Recht::Aendern, 0),
    neu("GET", "/api/plan/history/{ts}", Recht::Aendern, 0),
    neu("GET", "/api/photos/{f}/history", Recht::Aendern, 0),
    neu("DELETE", "/api/albums/{id}", Recht::Aendern, KB),
    neu("GET", "/api/media/images", Recht::Aendern, 0),
    neu("GET", "/api/media/fonts", Recht::Aendern, 0),
    neu("GET", "/api/device/energy", Recht::Aendern, 0),
    neu("PATCH", "/api/device/energy", Recht::Aendern, 16 * KB),
    neu("GET", "/api/device/storage", Recht::Aendern, 0),
    neu("GET", "/api/device/update", Recht::Aendern, 0),
    neu("POST", "/api/media/images/upload", Recht::Aendern, FOTO),
    neu("POST", "/api/pickups", Recht::Aendern, FOTO),
    neu("POST", "/api/trigger_refresh", Recht::Aendern, KB),
    neu("POST", "/api/clock/seconds", Recht::Aendern, KB),
    neu("DELETE", "/api/clock/seconds", Recht::Aendern, KB),
    neu("POST", "/api/device/update/check", Recht::Besitzer, KB),
    neu("POST", "/api/device/update/install", Recht::Besitzer, KB),
    neu("POST", "/api/device/restart", Recht::Besitzer, KB),
    zweiter("GET", "/api/frames", 0),
    zweiter("POST", "/api/frames/{id}/mirror", KB),
    stoebern("GET", "/api/frames/{id}/shelf/{what}", 0),
    stoebern("GET", "/api/frames/{id}/shelf/{what}/images", 0),
    stoebern("POST", "/api/frames/{id}/take", 64 * KB),
    stoebern("GET", "/api/frames/take", 0),
    stoebern("DELETE", "/api/frames/take", KB),
    stoebern("POST", "/api/frames/take/resume", KB),
    stoebern("POST", "/api/frames/take/undo", KB),
    malen("GET", 0),
    malen("POST", 32 * KB),
];

/// Ein Pfadteil, der für einen Platzhalter stehen darf: entschlüsselt weder
/// leer noch `.` oder `..`, ohne Schrägstriche und Steuerzeichen.
fn teil(t: &str) -> bool {
    let b = t.as_bytes();
    let mut klar = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let zahl = b.get(i + 1..i + 3).filter(|z| z.iter().all(u8::is_ascii_hexdigit)).and_then(|z| std::str::from_utf8(z).ok());
                let Some(z) = zahl.and_then(|z| u8::from_str_radix(z, 16).ok()) else { return false };
                klar.push(z);
                i += 3;
            }
            c if c.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@".contains(&c) => {
                klar.push(c);
                i += 1;
            }
            _ => return false,
        }
    }
    // Ein `%` im Klartext könnte beim nächsten Entschlüsseln etwas anderes werden.
    (1..=255).contains(&klar.len())
        && klar != b"."
        && klar != b".."
        && !klar.iter().any(|c| c.is_ascii_control() || b"/\\%".contains(c))
        && std::str::from_utf8(&klar).is_ok()
}

fn passt(muster: &str, pfad: &str) -> bool {
    let (mut m, mut p) = (muster.split('/'), pfad.split('/'));
    loop {
        match (m.next(), p.next()) {
            (None, None) => return true,
            (Some(m), Some(p)) if m.starts_with('{') && teil(p) => {}
            (Some(m), Some(p)) if m == p => {}
            _ => return false,
        }
    }
}

/// Die Route zu einer Anfrage, `None` bei allem, was nur zu Hause geht.
/// `pfad` ohne Abfrageteil und ohne `/r/<kennung>`. HEAD gibt es nicht.
pub fn finden(methode: &str, pfad: &str) -> Option<&'static Route> {
    ROUTEN.iter().find(|r| r.methode == methode && pfad.len() <= 1024 && passt(r.pfad, pfad))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_route_finds_itself_and_only_reading_is_free() {
        for (i, r) in ROUTEN.iter().enumerate() {
            let pfad = r.pfad.replace("{f}", "sommer%20am%20See.jpg").replace("{id}", "a1").replace("{ts}", "t1").replace("{type}", "x").replace("{what}", "photos");
            let g = finden(r.methode, &pfad).unwrap();
            assert!(std::ptr::eq(g, &ROUTEN[i]), "{pfad} trifft {}", g.pfad);
            assert!(r.recht != Recht::Ansehen || r.methode == "GET", "{}", r.pfad);
            assert!((1..=WEGE).contains(&r.seit) && (r.seit > 1 || r.recht != Recht::Besitzer), "{}", r.pfad);
            assert_eq!(r.anfrage == 0, r.methode == "GET", "{}", r.pfad);
        }
    }

    #[test]
    fn the_rest_stays_at_home() {
        for (m, p) in [
            ("GET", "/"),
            ("GET", "/api/device/backup"),
            ("POST", "/api/device/restore"),
            ("POST", "/api/device/reset"),
            ("POST", "/api/hass/config"),
            ("GET", "/api/hass/entities"),
            ("GET", "/api/device/wifi"),
            ("POST", "/api/auth/password"),
            ("POST", "/api/frames/pair"),
            ("PATCH", "/api/frames/shared"),
            ("DELETE", "/api/frames/a1"),
            ("POST", "/api/trash/erase"),
            ("DELETE", "/api/trash"),
            ("POST", "/api/device/power_off"),
            ("POST", "/api/panel/choose"),
            ("PATCH", "/api/zentrale"),
            ("POST", "/leitung/vorstellen"),
            ("HEAD", "/api/status"),
            ("get", "/api/status"),
            ("GET", "/api/status/"),
            ("GET", "//api/status"),
        ] {
            assert!(finden(m, p).is_none(), "{m} {p}");
        }
    }

    #[test]
    fn no_way_around_through_the_path() {
        for f in ["", ".", "..", "%2e%2e", "%2E.", "a%2fb", "a%5Cb", "a%00", "%252e%252e", "%", "%2", "%zz", "a?b", "a#b", "a b", "%ff"] {
            assert!(finden("GET", &format!("/image/{f}")).is_none(), "{f}");
        }
        assert!(finden("GET", &format!("/image/{}", "a".repeat(256))).is_none());
        assert!(finden("GET", "/image/gr%C3%BCn.jpg").is_some());
    }
}
