//! German and English, and sentences that carry both until it is known who
//! reads them.
#![forbid(unsafe_code)]

use std::cell::Cell;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    De,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        self.pick("de", "en")
    }

    /// `None` for anything but `de` and `en`.
    pub fn parse(code: &str) -> Option<Lang> {
        match code {
            "de" => Some(Lang::De),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    pub fn pick<T>(self, de: T, en: T) -> T {
        match self {
            Lang::De => de,
            Lang::En => en,
        }
    }
}

/// One sentence in both languages. Keep it whole for as long as possible:
/// a stored or forwarded single string has lost the other language.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Say {
    pub de: String,
    pub en: String,
}

impl Say {
    pub fn new(de: impl Into<String>, en: impl Into<String>) -> Say {
        Say { de: de.into(), en: en.into() }
    }

    /// A name, or anything else that reads the same in both languages.
    pub fn name(s: impl Into<String>) -> Say {
        let s = s.into();
        Say { de: s.clone(), en: s }
    }

    pub fn get(&self, lang: Lang) -> &str {
        lang.pick(&self.de, &self.en)
    }

    pub fn is_empty(&self) -> bool {
        self.de.is_empty()
    }

    /// Both sentences the same: a name, or a text not translated yet.
    pub fn same(&self) -> bool {
        self.de == self.en
    }
}

/// `say!(de: "{n} Tage", en: "{n} days")`, with the arguments of `format!`:
/// `say!(de: "{} fehlt", en: "{} is missing"; name)`.
#[macro_export]
macro_rules! say {
    (de: $de:literal, en: $en:literal $(; $($arg:tt)*)?) => {
        $crate::Say { de: ::std::format!($de $(, $($arg)*)?), en: ::std::format!($en $(, $($arg)*)?) }
    };
}

// For names, and for texts that are not translated yet.
impl From<String> for Say {
    fn from(s: String) -> Say {
        Say { de: s.clone(), en: s }
    }
}

impl From<&str> for Say {
    fn from(s: &str) -> Say {
        Say::new(s, s)
    }
}

impl From<&String> for Say {
    fn from(s: &String) -> Say {
        Say::new(s, s)
    }
}

thread_local!(static SPOKEN: Cell<Lang> = const { Cell::new(Lang::De) });

/// Language in which [`Say`] is written to JSON on this thread. German unless
/// [`speaking`] says otherwise.
pub fn spoken() -> Lang {
    SPOKEN.get()
}

pub fn speaking<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    struct Back(Lang);
    impl Drop for Back {
        fn drop(&mut self) {
            SPOKEN.set(self.0);
        }
    }
    let _back = Back(SPOKEN.replace(lang));
    f()
}

/// Becomes one plain string, the form every reader of the API knows.
impl Serialize for Say {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.get(spoken()))
    }
}

impl<'de> Deserialize<'de> for Say {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Say, D::Error> {
        String::deserialize(d).map(Say::name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sentences_take_the_same_values() {
        let n = 3;
        let s = say!(de: "{n} Tage, {}", en: "{n} days, {}"; "Ben");
        assert_eq!((s.get(Lang::De), s.get(Lang::En)), ("3 Tage, Ben", "3 days, Ben"));
        assert!(!s.same() && Say::name("Ben").same());
    }

    #[test]
    fn the_language_returns_after_a_panic() {
        let r = std::panic::catch_unwind(|| speaking(Lang::En, || panic!("x")));
        assert!(r.is_err() && spoken() == Lang::De);
        speaking(Lang::En, || {
            assert_eq!(spoken(), Lang::En);
            speaking(Lang::De, || assert_eq!(spoken(), Lang::De));
            assert_eq!(spoken(), Lang::En);
        });
    }
}
