//! Schriftmuster zum Ansehen: `EINK_SHEET=<Ordner> cargo test -p eink-render sheet`.

use eink_core::testing::DirMedia;

use crate::font::Fonts;

#[test]
fn sheet() {
    let Some(dir) = std::env::var_os("EINK_SHEET") else { return };
    let dir = std::path::PathBuf::from(dir);
    let media = DirMedia::new(".");
    for hard in [true, false] {
        for (name, family, bold) in
            [("regular", "", false), ("bold", "", true), ("serif", "Georgia", false)]
        {
            let (w, h) = (700usize, 190usize);
            let mut px = vec![255u8; w * h];
            let mut fonts = Fonts::new(&media);
            let face = fonts.face(family, bold, false);
            let mut base = 0;
            for size in [10u32, 13, 18, 24, 48] {
                base += size as i32 * 5 / 4 + 4;
                let run = fonts.run(face, size, "Nächster Urlaub: 12 Tage · Grüße, Jäger & Öl ÄÖÜ ß gjpqy 24.12. 10:47");
                for (face, id, x) in run.glyphs {
                    let g = fonts.glyph(face, size, id, hard);
                    for (row, line) in g.data.chunks(g.width.max(1)).enumerate() {
                        for (col, &v) in line.iter().enumerate() {
                            let (px_x, px_y) =
                                (4 + x + g.left + col as i32, base + g.top + row as i32);
                            if (0..w as i32).contains(&px_x) && (0..h as i32).contains(&px_y) {
                                let p = &mut px[px_y as usize * w + px_x as usize];
                                *p = (*p).min(255 - (f32::from(v) / 85.0).round() as u8 * 85);
                            }
                        }
                    }
                }
            }
            let mut out = format!("P5 {w} {h} 255\n").into_bytes();
            out.extend(&px);
            std::fs::write(dir.join(format!("{name}-{}.pgm", if hard { "sw" } else { "g4" })), out)
                .unwrap();
        }
    }
}
