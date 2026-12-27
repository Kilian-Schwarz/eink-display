//! Fehlercodes des Portals. Die Oberfläche zeigt den Satz zum Code, nie einen
//! Text, der vom Rahmen kommt.

/// Fester Satz zu einem Code des Rahmens. Seine eigenen Sätze können Adressen
/// oder Pfade enthalten und bleiben zu Hause.
pub fn satz_vom_rahmen(code: &str) -> &'static str {
    match code {
        "nur_zuhause" => "Das geht nur zu Hause, im WLAN des Rahmens.",
        "nur_ansehen" => "Du kannst diesen Rahmen ansehen, aber nichts ändern.",
        "nur_besitzer" => "Das darf nur, wem der Rahmen gehört.",
        "marke_unbekannt" => "Diese Seite wurde inzwischen geändert. Lade sie neu.",
        "nur_oeffentlich" => "Diese Adresse geht von unterwegs nicht. Trag sie zu Hause ein.",
        "seite_zu_voll" => "Diese Seite ist für unterwegs zu umfangreich. Bearbeite sie zu Hause.",
        "element_doppelt" => "Zwei Elemente dieser Seite haben dieselbe Kennung. Lade die Seite neu.",
        "zu_gross" | "too_large" => "Das ist zu groß.",
        "zu_schnell" => "Das waren viele Anfragen auf einmal. Versuche es gleich noch einmal.",
        "zu_oft" => "Von unterwegs lässt sich das Bild nur begrenzt oft wechseln, das schont das Display. Versuche es später noch einmal. Zu Hause gibt es keine Grenze.",
        "busy" => "Der Rahmen ist gerade beschäftigt.",
        "superseded" => "Eine neuere Vorschau hat diese überholt.",
        "pending" => "Diese Vorschau wird noch gezeichnet.",
        "kennt_dich_nicht" => "Der Rahmen kennt dieses Gerät nicht. Verbinde es zu Hause am Rahmen.",
        "password_first" => "Von unterwegs geht es erst, wenn der Rahmen ein Passwort hat.",
        _ => "Das hat der Rahmen abgelehnt.",
    }
}

macro_rules! codes {
    ($($name:ident $code:literal $status:literal $satz:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Code { $($name),* }

        impl Code {
            pub const ALLE: &'static [Code] = &[$(Code::$name),*];
            pub const fn text(self) -> &'static str { match self { $(Code::$name => $code),* } }
            pub const fn status(self) -> u16 { match self { $(Code::$name => $status),* } }
            pub const fn satz(self) -> &'static str { match self { $(Code::$name => $satz),* } }
        }
    };
}

codes! {
    Anmelden "anmelden" 401 "Bitte melde dich an.";
    FrischBestaetigen "frisch_bestaetigen" 403 "Bitte bestätige kurz, dass du es bist.";
    Herkunft "herkunft" 403 "Diese Anfrage kam nicht von unserer Seite.";
    NurBesitzer "nur_besitzer" 403 "Das kann nur, wer den Haushalt verwaltet.";
    NurAnsehen "nur_ansehen" 403 "Du kannst diesen Rahmen ansehen, aber nichts ändern.";
    NurZuhause "nur_zuhause" 403 "Das geht nur zu Hause, im WLAN des Rahmens.";
    Unbekannt "unbekannt" 404 "Das gibt es hier nicht.";
    LinkVorbei "link_vorbei" 410 "Dieser Link gilt nicht mehr. Erzeuge zu Hause am Rahmen einen neuen.";
    LinkBenutzt "link_benutzt" 410 "Dieser Link wurde schon benutzt. Warst du das nicht, tippe am Rahmen auf Nein.";
    Abgelehnt "abgelehnt" 403 "Am Rahmen wurde Nein gewählt. Es hat sich nichts geändert.";
    HaushaltVoll "haushalt_voll" 409 "Euer Haushalt ist voll. Entferne zuerst jemanden.";
    LetzterBesitzer "letzter_besitzer" 409 "Bestimme zuerst, wer den Haushalt weiter verwaltet.";
    Wartet "wartet" 403 "Dein Zugang wird noch freigeschaltet. Zu Hause funktioniert dein Rahmen schon ganz.";
    Gesperrt "gesperrt" 403 "Dieser Zugang ist gesperrt. Zu Hause funktioniert dein Rahmen weiter.";
    KenntDichNicht "kennt_dich_nicht" 403 "Dieser Rahmen kennt dieses Gerät noch nicht.";
    Offline "offline" 503 "Der Rahmen ist gerade nicht erreichbar.";
    ZuAlt "zu_alt" 409 "Bitte aktualisiere den Rahmen zu Hause.";
    ZuLangsam "zu_langsam" 504 "Der Rahmen antwortet gerade nicht. Versuche es gleich noch einmal.";
    FalscheAntwort "falsche_antwort" 502 "Mit der Antwort des Rahmens stimmt etwas nicht.";
    ZuGross "zu_gross" 413 "Diese Datei ist zu groß.";
    ZuOft "zu_oft" 429 "Das war sehr oft hintereinander. Warte einen Moment.";
    Ungueltig "ungueltig" 400 "Das hat nicht gepasst. Bitte prüfe deine Eingabe.";
    Pause "pause" 503 "Der Zugang von unterwegs macht gerade Pause. Zu Hause läuft alles weiter.";
    Intern "intern" 500 "Da ist etwas schiefgegangen. Es hat sich nichts geändert.";
}

impl Code {
    /// Körper der Antwort: `{"code":"…","text":"…"}`.
    pub fn json(self) -> String {
        serde_json::json!({ "code": self.text(), "text": self.satz() }).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_only_one_means_signed_out() {
        let mut alle: Vec<_> = Code::ALLE.iter().map(|c| c.text()).collect();
        alle.sort_unstable();
        alle.dedup();
        assert_eq!(alle.len(), Code::ALLE.len());
        assert_eq!(Code::ALLE.iter().filter(|c| c.status() == 401).count(), 1);
        assert!(Code::Offline.json().starts_with(r#"{"code":"offline","text":""#));
    }
}
