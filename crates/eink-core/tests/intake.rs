//! Aufnahme von Bildern: Größe, Format, Drehung, Zusatzangaben.

use eink_core::intake::{intake, is_turned, EDGE};
use eink_core::*;

mod common;
use common::png;

fn encode(w: u16, h: u16, quality: u8, progressive: bool, f: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut rgb = Vec::new();
    for y in 0..u32::from(h) {
        for x in 0..u32::from(w) {
            rgb.extend(f(x, y));
        }
    }
    let mut out = Vec::new();
    let mut e = jpeg_encoder::Encoder::new(&mut out, quality);
    e.set_progressive(progressive);
    e.encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

fn wave(x: u32, y: u32) -> [u8; 3] {
    let v = |k: f32| ((x as f32 / 37.0 * k).sin() * 60.0 + (y as f32 / 23.0).cos() * 50.0 + 128.0) as u8;
    [v(1.0), v(1.3), v(0.6)]
}

/// EXIF mit Ausrichtung, Aufnahmezeit, Zeitversatz und Standort.
fn with_exif(jpeg: &[u8], orientation: u16, offset: &str, big: bool) -> Vec<u8> {
    let n16 = |v: u16| if big { v.to_be_bytes() } else { v.to_le_bytes() };
    let n32 = |v: u32| if big { v.to_be_bytes() } else { v.to_le_bytes() };
    let mut t = if big { b"MM\0*".to_vec() } else { b"II*\0".to_vec() };
    let entry = |tag: u16, kind: u16, count: u32, value: [u8; 4]| {
        [&n16(tag)[..], &n16(kind), &n32(count), &value].concat()
    };
    let o = n16(orientation);
    t.extend(n32(8));
    t.extend(n16(3));
    t.extend(entry(0x0112, 3, 1, [o[0], o[1], 0, 0]));
    t.extend(entry(0x8769, 4, 1, n32(50)));
    t.extend(entry(0x8825, 4, 1, n32(110)));
    t.extend(n32(0));
    assert_eq!(t.len(), 50);
    t.extend(n16(2));
    t.extend(entry(0x9003, 2, 20, n32(80)));
    t.extend(entry(0x9011, 2, 7, n32(100)));
    t.extend(n32(0));
    t.extend(b"2026:08:02 14:30:00\0");
    t.extend(offset.as_bytes());
    t.resize(110, 0);
    t.extend(b"GEHEIMER-ORT");
    let mut out = vec![0xff, 0xd8, 0xff, 0xe1];
    out.extend(((t.len() + 8) as u16).to_be_bytes());
    out.extend(b"Exif\0\0");
    out.extend(t);
    out.extend(&jpeg[2..]);
    out
}

fn has(bytes: &[u8], what: &[u8]) -> bool {
    bytes.windows(what.len()).any(|w| w == what)
}

#[test]
fn fitting_jpegs_keep_their_pixels_and_lose_their_place() {
    let plain = encode(900, 600, 85, false, wave);
    let mut full = with_exif(&plain, 1, "+02:00\0", false);
    full.extend(b"\xff\xd8 angehaengter Film GEHEIMER-ORT");
    let r = intake(full.clone()).unwrap();
    assert_eq!((r.mime, r.width, r.height), ("image/jpeg", 900, 600));
    assert_eq!(decode_image(&r.bytes).unwrap().rgb, decode_image(&plain).unwrap().rgb);
    assert!(has(&full, b"GEHEIMER-ORT"));
    assert!(!has(&r.bytes, b"GEHEIMER-ORT") && !has(&r.bytes, b"Exif"));
    let when = r.taken.unwrap().at("Europe/Berlin").unwrap();
    assert_eq!(when.to_string(), "2026-08-02T12:30:00Z");
    // Ohne Versatz gilt die Zeitzone des Rahmens, auch bei der anderen Bytefolge.
    let r = intake(with_exif(&plain, 1, "", true)).unwrap();
    let when = r.taken.unwrap().at("America/New_York").unwrap();
    assert_eq!(when.to_string(), "2026-08-02T18:30:00Z");
}

#[test]
fn turned_photos_stand_upright() {
    let quarter = |x: u32, y: u32| match (x < 60, y < 40) {
        (true, true) => [255, 90, 90],
        (true, false) => [150, 0, 0],
        (false, true) => [90, 90, 255],
        (false, false) => [0, 0, 150],
    };
    let plain = encode(120, 80, 95, false, quarter);
    // Welche Ecke der Datei beim aufrechten Bild links oben liegt.
    let corners = [(1, (0, 0)), (2, (119, 0)), (3, (119, 79)), (4, (0, 79)), (5, (0, 0)), (6, (0, 79)), (7, (119, 79)), (8, (119, 0))];
    for (o, (x, y)) in corners {
        let want = quarter(x, y);
        let r = intake(with_exif(&plain, o, "", false)).unwrap();
        assert_eq!((r.width, r.height), if o >= 5 { (80, 120) } else { (120, 80) }, "{o}");
        let d = decode_image(&r.bytes).unwrap();
        let near = d.rgb[..3].iter().zip(want).all(|(a, b)| a.abs_diff(b) < 20);
        assert!(near, "{o}: {:?} statt {want:?}", &d.rgb[..3]);
        assert_eq!(is_turned(&with_exif(&plain, o, "", false)), o > 1);
    }
}

#[test]
fn large_images_shrink_by_content() {
    let r = intake(encode(4000, 3000, 92, false, wave)).unwrap();
    assert_eq!((r.mime, r.width, r.height), ("image/jpeg", EDGE, 1200));
    assert!(r.bytes.len() < 700_000, "{}", r.bytes.len());

    // Foto als PNG wird JPEG.
    let mut px = Vec::new();
    for (x, y) in (0..1000).flat_map(|y| (0..2500).map(move |x| (x, y))) {
        px.extend(wave(x, y).map(|v| v ^ ((x * 7 + y * 13) % 5) as u8));
    }
    let r = intake(png(2500, 1000, png::ColorType::Rgb, &px)).unwrap();
    assert_eq!((r.mime, r.width, r.height), ("image/jpeg", 1600, 640));

    // Zeichnung mit wenigen Farben bleibt verlustfrei und winzig.
    let mut px = Vec::new();
    for (x, y) in (0..700).flat_map(|y| (0..1200).map(move |x| (x, y))) {
        px.extend([if (x / 40 + y / 40) % 3 == 0 { 0 } else { 255 }; 3]);
    }
    let old = png(1200, 700, png::ColorType::Rgb, &px);
    let r = intake(old.clone()).unwrap();
    assert_eq!(r.mime, "image/png");
    assert!(r.bytes.len() < old.len() && r.bytes.len() < 4000, "{}", r.bytes.len());
    assert_eq!(decode_image(&r.bytes).unwrap(), decode_image(&old).unwrap());

    // Transparenz bleibt, auch beim Verkleinern.
    let mut px = Vec::new();
    for (x, y) in (0..1000u32).flat_map(|y| (0..2000u32).map(move |x| (x, y))) {
        px.extend([200, (x / 10) as u8, 10, if x < 1000 { 0 } else { (y / 4) as u8 | 1 }]);
    }
    let r = intake(png(2000, 1000, png::ColorType::Rgba, &px)).unwrap();
    assert_eq!((r.mime, r.width, r.height), ("image/png", 1600, 800));
    let mut d = png::Decoder::new(std::io::Cursor::new(&r.bytes)).read_info().unwrap();
    let mut buf = vec![0; d.output_buffer_size().unwrap()];
    assert_eq!(d.next_frame(&mut buf).unwrap().color_type, png::ColorType::Rgba);
    assert_eq!(buf[3], 0, "links durchsichtig");
}

#[test]
fn hostile_and_huge_files_are_refused_not_fatal() {
    let small = encode(64, 48, 90, true, wave);
    assert_eq!(intake(small.clone()).unwrap().mime, "image/jpeg", "progressiv geht");
    // Progressiv und groß bräuchte mehr Speicher, als der Rahmen hat.
    let huge = encode(6000, 3800, 60, true, |x, _| [x as u8; 3]);
    assert_eq!(intake(huge).unwrap_err(), ImageError::TooLarge);
    let exif = with_exif(&small, 6, "+02:00\0", false);
    for i in 0..exif.len().min(400) {
        for v in [0, 0x7f, 0xff] {
            let mut bad = exif.clone();
            bad[i] = v;
            let _ = intake(bad);
        }
        let _ = intake(exif[..i].to_vec());
    }
    let p = png(30, 20, png::ColorType::Rgb, &[7; 1800]);
    for i in 0..p.len() {
        let _ = intake(p[..i].to_vec());
        let mut bad = p.clone();
        bad[i] ^= 0x41;
        let _ = intake(bad);
    }
}
