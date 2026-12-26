//! Kleine Helfer, damit Go und Rust dieselben Dateien lesen und schreiben.

use serde::{Deserialize, Deserializer, Serializer};

/// Schreibt ganze Zahlen ohne Nachkommastelle (`10` statt `10.0`), wie Go.
pub fn number<S: Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        s.serialize_i64(*v as i64)
    } else {
        s.serialize_f64(*v)
    }
}

/// Liest `null` als Vorgabewert. Go schreibt leere Listen und Maps als `null`.
pub fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}
