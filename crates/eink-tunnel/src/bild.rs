//! Prüft den Anfang eines Bildes, ohne es zu dekodieren. Der Inhaltstyp folgt
//! aus den Bytes, nie aus einer Angabe des Rahmens.

/// Wie im Rahmen selbst (`eink-core/src/decode.rs`).
pub const MAX_PUNKTE: u64 = 24_000_000;
/// So viel Anfang reicht; dahinter wird nicht weiter nach der Größe gesucht.
pub const KOPF: usize = 64 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
}

impl Format {
    pub const fn typ(self) -> &'static str {
        match self {
            Format::Png => "image/png",
            Format::Jpeg => "image/jpeg",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urteil {
    Gut(Format),
    /// Es fehlen noch Bytes. Am Ende des Bildes oder ab [`KOPF`] ist es schlecht.
    Mehr,
    Schlecht,
}

fn mass(f: Format, b: u32, h: u32) -> Urteil {
    if b > 0 && h > 0 && u64::from(b) * u64::from(h) <= MAX_PUNKTE { Urteil::Gut(f) } else { Urteil::Schlecht }
}

pub fn pruefen(d: &[u8]) -> Urteil {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let n = d.len().min(PNG.len());
    if d[..n] == PNG[..n] {
        let zahl = |i: usize| Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?));
        return match (zahl(16), zahl(20)) {
            (Some(b), Some(h)) => mass(Format::Png, b, h),
            _ => Urteil::Mehr,
        };
    }
    if !d.starts_with(&[0xff, 0xd8]) {
        return if d == [0xff] { Urteil::Mehr } else { Urteil::Schlecht };
    }
    let mut i = 2;
    loop {
        let (Some(&ff), Some(&art)) = (d.get(i), d.get(i + 1)) else { return Urteil::Mehr };
        if ff != 0xff {
            return Urteil::Schlecht;
        }
        match art {
            0xff => i += 1,
            // SOF0 bis SOF15 ohne DHT, JPG und DAC.
            0xc0..=0xcf if !matches!(art, 0xc4 | 0xc8 | 0xcc) => {
                let Some(m) = d.get(i + 5..i + 9) else { return Urteil::Mehr };
                return mass(Format::Jpeg, u16::from_be_bytes([m[2], m[3]]).into(), u16::from_be_bytes([m[0], m[1]]).into());
            }
            // Bilddaten oder Ende vor der Größe.
            0x00 | 0x01 | 0xd0..=0xda => return Urteil::Schlecht,
            _ => {
                let Some(l) = d.get(i + 2..i + 4) else { return Urteil::Mehr };
                let l = usize::from(u16::from_be_bytes([l[0], l[1]]));
                if l < 2 {
                    return Urteil::Schlecht;
                }
                i += 2 + l;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(b: u32, h: u32) -> Vec<u8> {
        [b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice(), &b.to_be_bytes(), &h.to_be_bytes()].concat()
    }

    fn jpeg(b: u16, h: u16) -> Vec<u8> {
        [&[0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc4, 0, 2, 0xff, 0xff, 0xc2, 0, 11, 8][..], &h.to_be_bytes(), &b.to_be_bytes()].concat()
    }

    #[test]
    fn only_real_pictures_of_sane_size() {
        assert_eq!(pruefen(&png(800, 480)), Urteil::Gut(Format::Png));
        assert_eq!(pruefen(&jpeg(800, 480)), Urteil::Gut(Format::Jpeg));
        for schlecht in [png(60_000, 60_000), png(0, 5), jpeg(0, 1), jpeg(9000, 9000)] {
            assert_eq!(pruefen(&schlecht), Urteil::Schlecht);
        }
        for text in ["<svg xmlns", "<!doctype html>", "GIF89a", "RIFF....WEBP"] {
            assert_eq!(pruefen(text.as_bytes()), Urteil::Schlecht, "{text}");
        }
        assert_eq!(pruefen(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), Urteil::Schlecht);
    }

    #[test]
    fn every_beginning_asks_for_more_and_never_panics() {
        for ganz in [png(800, 480), jpeg(800, 480)] {
            for n in 0..ganz.len() {
                assert_eq!(pruefen(&ganz[..n]), Urteil::Mehr, "{n}");
            }
        }
    }
}
