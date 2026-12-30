//! Fehlercodes des Portals. Die Oberfläche zeigt den Satz zum Code, nie einen
//! Text, der vom Rahmen kommt.

use eink_text::{say, Say};

/// Fester Satz zu einem Code des Rahmens. Seine eigenen Sätze können Adressen
/// oder Pfade enthalten und bleiben zu Hause.
pub fn satz_vom_rahmen(code: &str) -> Say {
    match code {
        "nur_zuhause" => say!(de: "Das geht nur zu Hause, im WLAN des Rahmens.", en: "This only works at home, on the frame’s Wi-Fi."),
        "nur_ansehen" => say!(de: "Du kannst diesen Rahmen ansehen, aber nichts ändern.", en: "You can view this frame but not change anything."),
        "nur_besitzer" => say!(de: "Das darf nur, wem der Rahmen gehört.", en: "Only the owner of the frame can do this."),
        "marke_unbekannt" | "seite_geaendert" => say!(de: "Diese Seite wurde inzwischen geändert. Lade sie neu.", en: "This page has been changed in the meantime. Reload it."),
        "nur_oeffentlich" => say!(de: "Diese Adresse geht von unterwegs nicht. Trag sie zu Hause ein.", en: "This address doesn’t work from away. Enter it at home."),
        "seite_zu_voll" => say!(de: "Diese Seite ist für unterwegs zu umfangreich. Bearbeite sie zu Hause.", en: "This page is too large to edit from away. Edit it at home."),
        "element_doppelt" => say!(de: "Zwei Elemente dieser Seite haben dieselbe Kennung. Lade die Seite neu.", en: "Two elements on this page have the same ID. Reload the page."),
        "zu_gross" | "too_large" => say!(de: "Das ist zu groß.", en: "That’s too big."),
        "zu_schnell" => say!(de: "Das waren viele Anfragen auf einmal. Versuche es gleich noch einmal.", en: "That was a lot of requests at once. Try again in a moment."),
        "zu_oft" => say!(de: "Von unterwegs lässt sich das Bild nur begrenzt oft wechseln, das schont das Display. Versuche es später noch einmal. Zu Hause gibt es keine Grenze.", en: "Away from home you can only change the picture so often, which is easier on the display. Try again later. At home there is no limit."),
        "busy" => say!(de: "Der Rahmen ist gerade beschäftigt.", en: "The frame is busy right now."),
        "superseded" => say!(de: "Eine neuere Vorschau hat diese überholt.", en: "A newer preview has replaced this one."),
        "pending" => say!(de: "Diese Vorschau wird noch gezeichnet.", en: "This preview is still being drawn."),
        "kennt_dich_nicht" => say!(de: "Der Rahmen kennt dieses Gerät nicht. Verbinde es zu Hause am Rahmen.", en: "The frame doesn’t know this device. Connect it at home on the frame."),
        "unreachable" => say!(de: "Der andere Rahmen hat nicht geantwortet. Sieh gleich noch einmal nach. Hat sich nichts geändert, versuche es noch einmal.", en: "The other frame didn’t respond. Check again in a moment. If nothing has changed, try once more."),
        "chain" => say!(de: "Das geht hier nicht. Ein Rahmen, der einem anderen folgt, kann nicht selbst vorgeben, und er kann nur einem folgen.", en: "That isn’t possible here. A frame that follows another one can’t lead, and it can only follow one."),
        "not_following" => say!(de: "Dieser Rahmen folgt gerade keinem anderen.", en: "This frame isn’t following another one right now."),
        "needs_update" => say!(de: "Die beiden Rahmen haben verschiedene Programmversionen. Bitte aktualisiere erst beide.", en: "The two frames have different software versions. Please update both first."),
        "password_first" => say!(de: "Von unterwegs geht es erst, wenn der Rahmen ein Passwort hat.", en: "Away from home only works once the frame has a password."),
        _ => say!(de: "Das hat der Rahmen abgelehnt.", en: "The frame declined this."),
    }
}

macro_rules! codes {
    ($($name:ident $code:literal $status:literal $satz:literal $english:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Code { $($name),* }

        impl Code {
            pub const ALLE: &'static [Code] = &[$(Code::$name),*];
            pub const fn text(self) -> &'static str { match self { $(Code::$name => $code),* } }
            pub const fn status(self) -> u16 { match self { $(Code::$name => $status),* } }
            pub fn satz(self) -> Say { match self { $(Code::$name => say!(de: $satz, en: $english)),* } }
        }
    };
}

codes! {
    Anmelden "anmelden" 401 "Bitte melde dich an." "Please sign in.";
    FrischBestaetigen "frisch_bestaetigen" 403 "Bitte bestätige kurz, dass du es bist." "Please confirm briefly that it is you.";
    Herkunft "herkunft" 403 "Diese Anfrage kam nicht von unserer Seite." "This request did not come from our page.";
    NurBesitzer "nur_besitzer" 403 "Das kann nur, wer den Haushalt verwaltet." "Only the household manager can do that.";
    NurAnsehen "nur_ansehen" 403 "Du kannst diesen Rahmen ansehen, aber nichts ändern." "You can view this frame but not change anything.";
    NurZuhause "nur_zuhause" 403 "Das geht nur zu Hause, im WLAN des Rahmens." "That only works at home, on the frame’s Wi-Fi.";
    Unbekannt "unbekannt" 404 "Das gibt es hier nicht." "That does not exist here.";
    LinkVorbei "link_vorbei" 410 "Dieser Link gilt nicht mehr. Erzeuge zu Hause am Rahmen einen neuen." "This link is no longer valid. Create a new one at home on the frame.";
    LinkBenutzt "link_benutzt" 410 "Dieser Link wurde schon benutzt. Warst du das nicht, trenne die neue Verbindung zu Hause am Rahmen unter „Gerät“." "This link has already been used. If that was not you, disconnect the new person at home on the frame under “Settings”.";
    Abgelehnt "abgelehnt" 403 "Der Rahmen hat die Verbindung nicht angenommen. Wer verbunden ist, steht zu Hause am Rahmen unter „Gerät“." "The frame did not accept the connection. At home, the frame shows who is connected under “Settings”.";
    HaushaltVoll "haushalt_voll" 409 "Euer Haushalt ist voll. Entferne zuerst jemanden." "Your household is full. Remove someone first.";
    GehoertSchon "gehoert_schon" 409 "Dieser Rahmen gehört schon zu einem Haushalt. Öffne den Link noch einmal." "This frame already belongs to a household. Open the link again.";
    NurEinladung "nur_einladung" 403 "In diesen Haushalt kommt man nur mit einer Einladung. Bitte jemanden darum, der ihn verwaltet." "You can only join this household with an invitation. Ask someone who manages it.";
    LetzterBesitzer "letzter_besitzer" 409 "Bestimme zuerst, wer den Haushalt weiter verwaltet." "First choose who will manage the household from now on.";
    Wartet "wartet" 403 "Dein Zugang wird noch freigeschaltet. Zu Hause funktioniert dein Rahmen schon ganz." "Your access is still waiting for approval. At home your frame already works fully.";
    Gesperrt "gesperrt" 403 "Dieser Zugang ist gesperrt. Zu Hause funktioniert dein Rahmen weiter." "This access is blocked. At home your frame keeps working.";
    KenntDichNicht "kennt_dich_nicht" 403 "Dieser Rahmen kennt dieses Gerät noch nicht." "This frame does not know this device yet.";
    Offline "offline" 503 "Der Rahmen ist gerade nicht erreichbar." "The frame cannot be reached right now.";
    ZuAlt "zu_alt" 409 "Bitte aktualisiere den Rahmen zu Hause." "Please update the frame at home.";
    ZuLangsam "zu_langsam" 504 "Der Rahmen antwortet gerade nicht. Versuche es gleich noch einmal." "The frame is not answering right now. Try again in a moment.";
    FalscheAntwort "falsche_antwort" 502 "Mit der Antwort des Rahmens stimmt etwas nicht." "Something is wrong with the frame’s answer.";
    ZuGross "zu_gross" 413 "Diese Datei ist zu groß." "This file is too large.";
    ZuOft "zu_oft" 429 "Das war sehr oft hintereinander. Warte einen Moment." "That was a lot in a short time. Wait a moment.";
    Ungueltig "ungueltig" 400 "Das hat nicht gepasst. Bitte prüfe deine Eingabe." "That did not fit. Please check what you entered.";
    Pause "pause" 503 "Der Zugang von unterwegs macht gerade Pause. Zu Hause läuft alles weiter." "Access away from home is paused right now. Everything at home keeps running.";
    Intern "intern" 500 "Da ist etwas schiefgegangen. Es hat sich nichts geändert." "Something went wrong. Nothing has changed.";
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
