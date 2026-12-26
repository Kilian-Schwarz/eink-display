//! Renders photos in all panel modes and prints the time needed.
//!
//! `cargo run --release -p eink-image --example contact_sheet -- <out dir> <photo.png>[@WxH]...`
//!
//! Each photo is fitted into the given box (default 800x480). Files are named
//! `<n>-<panel>-<settings>-<dither>.png`; `...-reference.png` is the prepared
//! photo that the dithered images should resemble from a distance.

use eink_image::*;
use std::path::Path;
use std::time::{Duration, Instant};

const DITHERS: [Dither; 4] =
    [Dither::FloydSteinberg, Dither::Sierra, Dither::Atkinson, Dither::BlueNoise];

fn load(path: &str) -> RgbImage {
    let file = std::io::BufReader::new(std::fs::File::open(path).expect("open"));
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().expect("png header");
    let mut buf = vec![0; reader.output_buffer_size().expect("png size")];
    let info = reader.next_frame(&mut buf).expect("png data");
    let over_white = |v: u8, a: u8| (255 - u32::from(255 - v) * u32::from(a) / 255) as u8;
    let rgb = buf[..info.buffer_size()]
        .chunks_exact(info.color_type.samples())
        .flat_map(|p| match *p {
            [v] => [v; 3],
            [v, a] => [over_white(v, a); 3],
            [r, g, b, a] => [r, g, b].map(|v| over_white(v, a)),
            _ => [p[0], p[1], p[2]],
        })
        .collect();
    RgbImage::from_raw(info.width as usize, info.height as usize, rgb).expect("size")
}

fn save(path: &Path, w: usize, h: usize, color: png::ColorType, data: &[u8]) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("create"));
    let mut encoder = png::Encoder::new(file, w as u32, h as u32);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut e| e.write_image_data(data)).expect("write");
}

/// Runs `f` several times and returns the result with the shortest time.
fn timed<T>(f: impl Fn() -> T) -> (T, Duration) {
    let once = || {
        let start = Instant::now();
        let result = f();
        (result, start.elapsed())
    };
    (0..9).map(|_| once()).min_by_key(|r| r.1).expect("at least one run")
}

fn split_box(arg: &str) -> (&str, f32, f32) {
    let parsed = arg.rsplit_once('@').and_then(|(path, size)| {
        let (w, h) = size.split_once('x')?;
        Some((path, w.parse().ok()?, h.parse().ok()?))
    });
    parsed.unwrap_or((arg, 800.0, 480.0))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = Path::new(args.first().expect("output directory"));
    std::fs::create_dir_all(out).expect("mkdir");
    for (n, arg) in args[1..].iter().enumerate() {
        let (path, bw, bh) = split_box(arg);
        let photo = load(path);
        let (pw, ph) = (photo.width() as f32, photo.height() as f32);
        let scale = (bw / pw).min(bh / ph);
        let w = ((pw * scale).round() as usize).max(1);
        let h = ((ph * scale).round() as usize).max(1);
        let mask = vec![1; w * h];
        let file = |name: String| out.join(format!("{n}-{}.png", name.to_lowercase()));

        for (mode, panel) in [("bw", Panel::mono()), ("gray4", Panel::gray4())] {
            for (label, adjust) in [("auto", Adjust::default()), ("original", Adjust::original())] {
                let (gray, t) = timed(|| prepare_gray(&photo, w, h, &adjust, &panel).expect("prepare"));
                println!("{n} {w}x{h} {mode} {label}: prepare {t:.1?}");
                save(&file(format!("{mode}-{label}-reference")), w, h, png::ColorType::Grayscale, &gray.data);
                for dither in DITHERS {
                    let (result, t) = timed(|| quantize_gray(&gray, &mask, &panel, dither).expect("quantize"));
                    println!("{n} {w}x{h} {mode} {label} {dither:?}: quantize {t:.1?}");
                    let name = file(format!("{mode}-{label}-{dither:?}"));
                    save(&name, w, h, png::ColorType::Grayscale, &result.preview_gray(&panel));
                }
            }
        }
        let panel = Panel::spectra6();
        let (result, t) = timed(|| {
            let rgb = prepare_rgb(&photo, w, h, &Adjust::default(), &panel).expect("prepare");
            quantize_rgb(&rgb, &mask, &panel, Dither::Auto).expect("quantize")
        });
        println!("{n} {w}x{h} spectra6: total {t:.1?}");
        save(&file("spectra6".into()), w, h, png::ColorType::Rgb, &result.preview_rgb(&panel));
    }
}
