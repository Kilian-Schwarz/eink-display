//! Behavior checks on synthetic images.

use eink_image::*;

const W: usize = 160;
const H: usize = 96;
const DIFFUSION: [Dither; 3] = [Dither::Auto, Dither::FloydSteinberg, Dither::Sierra];

fn gray(f: impl Fn(usize, usize) -> u8) -> GrayImage {
    let data = (0..W * H).map(|i| f(i % W, i / W)).collect();
    GrayImage::from_raw(W, H, data).unwrap()
}

fn rgb(f: impl Fn(usize, usize) -> [u8; 3]) -> RgbImage {
    let data = (0..W * H).flat_map(|i| f(i % W, i / W)).collect();
    RgbImage::from_raw(W, H, data).unwrap()
}

/// Cheap deterministic texture in 0..n.
fn grain(x: usize, y: usize, n: usize) -> usize {
    (x * 7919 + y * 104_729 + x * y * 31) % 1009 % n
}

fn linear(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn mean_linear(bytes: impl IntoIterator<Item = u8>) -> f64 {
    let (sum, n) = bytes.into_iter().fold((0.0, 0), |(s, n), v| (s + linear(v), n + 1));
    sum / f64::from(n)
}

/// What the eye sees of prepared tones: dots of black and white turn out darker
/// than their share of white.
fn shown(data: &[u8], panel: &Panel) -> Vec<u8> {
    let gain = if panel.len() == 2 { 1.5 } else { 1.0 };
    let srgb = |l: f64| if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    data.iter().map(|&v| (srgb(linear(v).powf(gain)) * 255.0).round() as u8).collect()
}

fn percentile(data: &[u8], p: f64) -> u8 {
    let mut sorted = data.to_vec();
    sorted.sort_unstable();
    sorted[((sorted.len() - 1) as f64 * p) as usize]
}

#[test]
fn flat_tones_keep_their_brightness() {
    for panel in [Panel::mono(), Panel::gray4(), Panel::gray(&[30, 100, 140, 220]).unwrap()] {
        for dither in DIFFUSION {
            for tone in [0u8, 40, 70, 128, 180, 230, 255] {
                let result = quantize_gray(&gray(|_, _| tone), &[1; W * H], &panel, dither).unwrap();
                let got = mean_linear(result.preview_gray(&panel));
                assert!((got - linear(tone)).abs() < 0.012, "{dither:?} {tone}: {got}");
            }
        }
    }
}

#[test]
fn gradient_is_reproduced_locally() {
    let image = gray(|x, _| (x * 255 / (W - 1)) as u8);
    for panel in [Panel::mono(), Panel::gray4()] {
        let shown = quantize_gray(&image, &[1; W * H], &panel, Dither::Auto).unwrap().preview_gray(&panel);
        for x0 in (0..W).step_by(16) {
            let block = |d: &[u8]| {
                mean_linear((0..H).flat_map(|y| d[y * W + x0..y * W + x0 + 16].to_vec()))
            };
            assert!((block(&image.data) - block(&shown)).abs() < 0.02, "column {x0}");
        }
    }
}

#[test]
fn black_and_white_stay_clean() {
    for dither in [Dither::Auto, Dither::Sierra, Dither::Atkinson, Dither::BlueNoise] {
        for (tone, index) in [(0, 0), (255, 1)] {
            let result = quantize_gray(&gray(|_, _| tone), &[1; W * H], &Panel::mono(), dither).unwrap();
            assert!(result.data.iter().all(|&i| i == index), "{dither:?} {tone}");
        }
    }
}

/// Dark flat areas: dots must be spread evenly, without rows or worms.
#[test]
fn dark_areas_are_even() {
    let result = quantize_gray(&gray(|_, _| 60), &[1; W * H], &Panel::mono(), Dither::Auto).unwrap();
    let mut counts = Vec::new();
    for y in (16..H).step_by(16) {
        for x in (0..W).step_by(16) {
            let dots: u32 = (0..256).map(|i| u32::from(result.data[(y + i / 16) * W + x + i % 16])).sum();
            counts.push(f64::from(dots));
        }
    }
    let mean = counts.iter().sum::<f64>() / counts.len() as f64;
    let spread = counts.iter().map(|c| (c - mean).abs()).fold(0.0, f64::max);
    assert!(mean > 8.0 && spread <= 4.5, "mean {mean}, spread {spread}");
}

#[test]
fn graphics_never_get_dithered() {
    // Antialiased edge plus photo next to it.
    let image = gray(|x, y| match x {
        0..=39 => 255,
        40 => 150,
        41 => 90,
        42..=79 => 0,
        _ => (60 + grain(x, y, 90)) as u8,
    });
    let mask: Vec<u8> = (0..W * H).map(|i| u8::from(i % W >= 80)).collect();
    let mono = quantize_gray(&image, &mask, &Panel::mono(), Dither::Auto).unwrap();
    let four = quantize_gray(&image, &mask, &Panel::gray4(), Dither::Auto).unwrap();
    for y in 0..H {
        for x in 0..80 {
            assert_eq!(mono.data[y * W + x], u8::from(x <= 40));
            let expected = match x { 0..=39 => 3, 40 => 2, 41 => 1, _ => 0 };
            assert_eq!(four.data[y * W + x], expected);
        }
    }
}

#[test]
fn no_error_leaks_between_regions() {
    let mask: Vec<u8> = (0..W * H)
        .map(|i| match (i % W, i / W) {
            (30..=60, 20..=70) => 1,
            (61..=120, 20..=70) => 2,
            _ => GRAPHIC,
        })
        .collect();
    let base = gray(|x, y| (x + y) as u8);
    let color = rgb(|x, y| [(x + y) as u8, y as u8, x as u8]);
    let spectra = Panel::spectra6();
    for dither in [Dither::Auto, Dither::Sierra, Dither::Atkinson, Dither::BlueNoise] {
        for changed in [GRAPHIC, 1, 2] {
            let mut other = base.clone();
            let mut other_color = color.clone();
            for i in (0..W * H).filter(|&i| mask[i] == changed) {
                other.data[i] = 201;
                other_color.data[i * 3..i * 3 + 3].copy_from_slice(&[201, 90, 30]);
            }
            let a = quantize_gray(&base, &mask, &Panel::mono(), dither).unwrap();
            let b = quantize_gray(&other, &mask, &Panel::mono(), dither).unwrap();
            let c = quantize_rgb(&color, &mask, &spectra, dither).unwrap();
            let d = quantize_rgb(&other_color, &mask, &spectra, dither).unwrap();
            for i in (0..W * H).filter(|&i| mask[i] != changed) {
                assert_eq!(a.data[i], b.data[i], "{dither:?}, region {changed}, pixel {i}");
                assert_eq!(c.data[i], d.data[i], "{dither:?}, region {changed}, pixel {i}");
            }
        }
    }
}

#[test]
fn pattern_is_regular_and_ordered() {
    let mask = [PATTERN; W * H];
    let mut last = 0;
    for tone in [0u8, 40, 90, 128, 170, 200, 230, 255] {
        let result = quantize_gray(&gray(|_, _| tone), &mask, &Panel::mono(), Dither::Auto).unwrap();
        for i in 0..(W - 4) * H {
            if i % W < W - 4 {
                assert_eq!(result.data[i], result.data[i + 4]);
            }
        }
        let dots: usize = result.data.iter().map(|&i| i as usize).sum();
        assert!(dots > last || tone == 0, "{tone}");
        last = dots;
    }
    assert_eq!(last, W * H);
}

#[test]
fn dark_photo_becomes_visible() {
    let photo = rgb(|x, y| [(4 + x / 10 + grain(x, y, 6)) as u8; 3]);
    let result = prepare_gray(&photo, W, H, &Adjust::default(), &Panel::mono()).unwrap();
    let median = percentile(&result.data, 0.5);
    assert!((60..=150).contains(&median), "{median}");
    // Order of tones survives.
    let column = |x0: usize| (0..H).map(|y| u32::from(result.data[y * W + x0])).sum::<u32>();
    assert!(column(8) < column(80) && column(80) < column(150));
}

#[test]
fn good_photo_changes_little() {
    let photo = rgb(|x, _| [(x * 255 / (W - 1)) as u8; 3]);
    for panel in [Panel::mono(), Panel::gray4()] {
        let before = prepare_gray(&photo, W, H, &Adjust::original(), &panel).unwrap();
        let after = prepare_gray(&photo, W, H, &Adjust::default(), &panel).unwrap();
        for (a, b) in before.data.iter().zip(&shown(&after.data, &panel)) {
            // Half gray counts as a slightly dark subject (SUBJECT_LOW).
            assert!(a.abs_diff(*b) <= 40, "{a} -> {b}");
        }
    }
}

#[test]
fn bright_and_flat_photos_do_not_tip_over() {
    let bright = rgb(|x, y| [(200 + x / 4 + grain(x, y, 10)) as u8; 3]);
    let flat = rgb(|x, y| [(110 + x / 8 + grain(x, y, 6)) as u8; 3]);
    for photo in [&bright, &flat] {
        let out = prepare_gray(photo, W, H, &Adjust::default(), &Panel::mono()).unwrap();
        let (low, mid, high) =
            (percentile(&out.data, 0.02), percentile(&out.data, 0.5), percentile(&out.data, 0.98));
        assert!((90..=225).contains(&mid), "{mid}");
        assert!(high - low > 50 && high - low < 235, "{low}..{high}");
    }
    let single = rgb(|_, _| [128; 3]);
    let out = prepare_gray(&single, W, H, &Adjust::default(), &Panel::gray4()).unwrap();
    assert!(out.data.iter().all(|&v| v.abs_diff(128) < 24), "{}", out.data[0]);
}

#[test]
fn settings_have_the_expected_direction() {
    let photo = rgb(|x, y| [(20 + x + grain(x, y, 20)) as u8; 3]);
    let mean = |a: Adjust| {
        let out = prepare_gray(&photo, W, H, &a, &Panel::mono()).unwrap();
        mean_linear(out.data)
    };
    let auto = Adjust::default();
    assert!(mean(Adjust { brightness: 40, ..auto }) > mean(auto));
    assert!(mean(Adjust { brightness: -40, ..auto }) < mean(auto));
    assert!(mean(Adjust { lift: 100, ..auto }) > mean(Adjust { lift: 0, ..auto }));
    let spread = |contrast| {
        let a = Adjust { contrast, ..Adjust::original() };
        let out = prepare_gray(&photo, W, H, &a, &Panel::mono()).unwrap().data;
        percentile(&out, 0.9) - percentile(&out, 0.1)
    };
    assert!(spread(60) > spread(0) && spread(0) > spread(-60));
}

#[test]
fn original_keeps_tones_and_resize_keeps_brightness() {
    let photo = rgb(|x, y| [grain(x, y, 256) as u8; 3]);
    let same = prepare_gray(&photo, W, H, &Adjust::original(), &Panel::mono()).unwrap();
    for (a, b) in photo.data.iter().step_by(3).zip(&same.data) {
        assert!(a.abs_diff(*b) <= 1, "{a} {b}");
    }
    // Same image tiled up, then scaled down by integer and odd factors.
    let big: Vec<u8> = (0..W * 6 * H * 6).flat_map(|i| [((i / 3) % 2 * 255) as u8; 3]).collect();
    let big = RgbImage::from_raw(W * 6, H * 6, big).unwrap();
    for (w, h) in [(W, H), (131, 77), (900, 500), (1, 1)] {
        let small = resize(&big, w, h).unwrap();
        assert_eq!((small.width(), small.height()), (w, h));
        assert!((mean_linear(small.data) - 0.5).abs() < 0.02, "{w}x{h}");
    }
}

#[test]
fn color_panel_uses_matching_inks() {
    let panel = Panel::spectra6();
    let inks = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [255, 255, 0], [0, 255, 0], [0, 0, 255]];
    let image = rgb(|x, _| inks[x * 6 / W]);
    let graphic = quantize_rgb(&image, &[GRAPHIC; W * H], &panel, Dither::Auto).unwrap();
    for (i, &index) in graphic.data.iter().enumerate() {
        assert_eq!(index as usize, i % W * 6 / W);
    }
    let gray_photo = rgb(|_, _| [128; 3]);
    let shown = quantize_rgb(&gray_photo, &[1; W * H], &panel, Dither::Auto).unwrap().preview_rgb(&panel);
    for c in 0..3 {
        let got = mean_linear(shown.iter().skip(c).step_by(3).copied());
        assert!((got - linear(128)).abs() < 0.02, "channel {c}: {got}");
    }
}

#[test]
fn results_are_deterministic() {
    let photo = rgb(|x, y| [grain(x, y, 200) as u8, x as u8, y as u8]);
    let run = || {
        let panel = Panel::gray4();
        let gray = prepare_gray(&photo, 100, 60, &Adjust::default(), &panel).unwrap();
        quantize_gray(&gray, &[1; 6000], &panel, Dither::Auto).unwrap()
    };
    assert_eq!(run(), run());
}

#[test]
fn extreme_sizes_and_bad_input() {
    let photo = rgb(|x, _| [x as u8; 3]);
    for (w, h) in [(1, 1), (1, 300), (300, 1), (3, 5), (17, 2)] {
        for panel in [Panel::mono(), Panel::spectra6()] {
            prepare_gray(&photo, w, h, &Adjust::default(), &panel).unwrap();
            let out = prepare_rgb(&photo, w, h, &Adjust::default(), &panel).unwrap();
            quantize_rgb(&out, &vec![1; w * h], &panel, Dither::Sierra).unwrap();
        }
    }
    let dot = RgbImage::from_raw(1, 1, vec![9; 3]).unwrap();
    prepare_gray(&dot, 40, 30, &Adjust::default(), &Panel::mono()).unwrap();

    assert_eq!(prepare_gray(&photo, 0, 5, &Adjust::default(), &Panel::mono()), Err(Error::Size));
    assert_eq!(RgbImage::from_raw(2, 2, vec![0; 11]), Err(Error::Size));
    assert_eq!(photo.crop(W - 1, 0, 2, 1), Err(Error::Size));
    assert_eq!(photo.crop(5, 1, 2, 1).unwrap().data, [5, 5, 5, 6, 6, 6]);
    assert_eq!(Panel::gray(&[10, 10, 20]), Err(Error::Panel));
    let canvas = gray(|_, _| 0);
    assert_eq!(quantize_gray(&canvas, &[0; 5], &Panel::mono(), Dither::Auto), Err(Error::Size));
    assert_eq!(quantize_gray(&canvas, &[0; W * H], &Panel::spectra6(), Dither::Auto), Err(Error::Panel));
}

/// Dots that differ from all eight neighbors.
fn lone(out: &Indexed) -> usize {
    let at = |x: usize, y: usize| out.data[y * W + x];
    let inner = (1..H - 1).flat_map(|y| (1..W - 1).map(move |x| (x, y)));
    inner
        .filter(|&(x, y)| {
            let around = [(0, 0), (1, 0), (2, 0), (0, 1), (2, 1), (0, 2), (1, 2), (2, 2)];
            around.iter().all(|&(dx, dy)| at(x + dx - 1, y + dy - 1) != at(x, y))
        })
        .count()
}

#[test]
fn almost_black_and_white_carry_no_lone_dots() {
    let mask = [1; W * H];
    let four = Panel::gray(&[0, 40, 146, 255]).unwrap();
    // The next level of a gray panel is much closer: 23 is already an eighth of
    // the way to 75 and a shade worth showing.
    for (panel, tone, spread) in [(&four, 0usize, 3), (&four, 254, 2)] {
        let image = gray(|x, y| (tone + grain(x, y, spread)) as u8);
        let out = quantize_gray(&image, &mask, panel, Dither::Auto).unwrap();
        assert_eq!(lone(&out), 0, "{tone} gray");
    }
    for (tone, spread) in [(0usize, 24), (253, 3)] {
        let image = gray(|x, y| (tone + grain(x, y, spread)) as u8);
        let out = quantize_gray(&image, &mask, &Panel::mono(), Dither::Auto).unwrap();
        assert_eq!(lone(&out), 0, "{tone} mono");
        let color = rgb(|x, y| [(tone + grain(x, y, spread)) as u8; 3]);
        let out = quantize_rgb(&color, &mask, &Panel::spectra6(), Dither::Auto).unwrap();
        assert_eq!(lone(&out), 0, "{tone} color");
    }
}

#[test]
fn gradients_keep_every_shade() {
    // Shares rise strictly outside the calm ends, no step is swallowed.
    let mask = [1; W * H];
    let mut last = -1.0;
    for tone in (0..=255).step_by(5) {
        let out = quantize_gray(&gray(|_, _| tone as u8), &mask, &Panel::mono(), Dither::Auto);
        let white = out.unwrap().data.iter().map(|&i| f64::from(i)).sum::<f64>();
        let share = white / (W * H) as f64;
        assert!(share >= last && (share > last || tone <= 30 || tone >= 250), "{tone}: {share}");
        last = share;
    }
}

#[test]
fn neutral_grays_use_black_and_white_only() {
    let panel = Panel::spectra6();
    let ramp = rgb(|x, y| [(x * 254 / (W - 1) + y % 2) as u8; 3]);
    let out = quantize_rgb(&ramp, &[1; W * H], &panel, Dither::Auto).unwrap();
    assert!(out.data.iter().all(|&i| i < 2));
    // Real colors keep their hue on average.
    for color in [[90, 120, 160], [170, 110, 70], [110, 130, 80], [200, 190, 120]] {
        let out = quantize_rgb(&rgb(|_, _| color), &[1; W * H], &panel, Dither::Auto).unwrap();
        let shown = out.preview_rgb(&panel);
        for (c, &v) in color.iter().enumerate() {
            let got = mean_linear(shown.iter().skip(c).step_by(3).copied());
            assert!((got - linear(v)).abs() < 0.035, "{color:?} {c}: {got} {}", linear(v));
        }
    }
}

#[test]
fn a_view_equals_a_crop() {
    let photo = rgb(|x, y| [grain(x, y, 256) as u8, x as u8, y as u8]);
    let view = RgbView::new(&photo.data, W, [11, 7, 90, 60]).unwrap();
    let crop = photo.crop(11, 7, 90, 60).unwrap();
    assert_eq!(resize(view, 33, 21), resize(&crop, 33, 21));
    for rect in [[W - 1, 0, 2, 1], [0, H, 1, 1], [0, 0, 0, 1], [usize::MAX, 0, 2, 1]] {
        assert_eq!(RgbView::new(&photo.data, W, rect).err(), Some(Error::Size));
    }
}

// Automatic mode: what it must achieve and what it must never do. A larger
// size, because the metering works on cells of 4x4 pixels.
const BW: usize = 400;
const BH: usize = 240;

fn scene(f: impl Fn(usize, usize) -> f64) -> RgbImage {
    let data = (0..BW * BH).flat_map(|i| [f(i % BW, i / BW).clamp(0.0, 255.0) as u8; 3]).collect();
    RgbImage::from_raw(BW, BH, data).unwrap()
}

fn auto(photo: &RgbImage, panel: &Panel) -> Vec<u8> {
    prepare_gray(photo, BW, BH, &Adjust::default(), panel).unwrap().data
}

fn panels() -> [Panel; 2] {
    [Panel::mono(), Panel::gray(&[0, 40, 146, 255]).unwrap()]
}

fn mean_in(data: &[u8], x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> f64 {
    let n = (x.len() * y.len()) as f64;
    y.map(|y| data[y * BW..][x.clone()].iter().map(|&v| f64::from(v)).sum::<f64>()).sum::<f64>() / n
}

/// A figure in the shade in the middle, `sky` around it.
fn backlit(sky: f64) -> RgbImage {
    scene(|x, y| {
        let figure = (140..260).contains(&x) && y >= 60;
        let texture = grain(x, y, 14) as f64 + (x % 40) as f64 / 2.0;
        if figure { 60.0 + texture } else { sky - y as f64 / 20.0 }
    })
}

#[test]
fn a_figure_in_the_shade_is_lifted_whatever_is_behind_it() {
    for panel in panels() {
        for sky in [255.0, 235.0, 205.0] {
            let photo = backlit(sky);
            let before = mean_in(&photo.data.iter().step_by(3).copied().collect::<Vec<_>>(), 150..250, 80..230);
            let after = mean_in(&auto(&photo, &panel), 150..250, 80..230);
            assert!(after > before + 20.0 && after < 175.0, "{sky}: {before} -> {after}");
        }
    }
}

#[test]
fn lifting_leaves_no_halo_and_burns_nothing_out() {
    for panel in panels() {
        let photo = backlit(215.0);
        let out = shown(&auto(&photo, &panel), &panel);
        // The sky next to the figure looks like the sky far away from it.
        for (near, far) in [(262..268, 330..380), (132..138, 20..70)] {
            let (near, far) = (mean_in(&out, near, 100..200), mean_in(&out, far, 100..200));
            assert!((near - far).abs() < 9.0, "{} levels: {near} {far}", panel.len());
        }
        let white = |d: &[u8]| d.iter().filter(|&&v| v >= 250).count() as f64 / d.len() as f64;
        let before: Vec<u8> = photo.data.iter().step_by(3).copied().collect();
        assert!(white(&out) <= white(&before) + 0.03, "{}", white(&out));
    }
}

#[test]
fn lighter_areas_stay_lighter() {
    // 16 flat steps in shuffled order.
    let tone = |x: usize, y: usize| ((x / 100 + y / 60 * 4) * 7 % 16) as f64 * 16.0 + 6.0;
    for panel in panels() {
        let out = auto(&scene(tone), &panel);
        let mut steps: Vec<(f64, f64)> = (0..16)
            .map(|i| {
                let (x, y) = (i % 4 * 100, i / 4 * 60);
                (tone(x, y), mean_in(&out, x + 25..x + 75, y + 15..y + 45))
            })
            .collect();
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in steps.windows(2) {
            assert!(pair[1].1 >= pair[0].1, "{steps:?}");
        }
    }
}

#[test]
fn night_stays_night_and_grain_stays_hidden() {
    let light = |x: usize, y: usize| x % 50 < 3 && y % 40 < 3 && y > 100;
    let night = scene(|x, y| if light(x, y) { 240.0 } else { 14.0 + grain(x, y, 9) as f64 });
    for panel in panels() {
        let out = shown(&auto(&night, &panel), &panel);
        assert!(percentile(&out, 0.5) <= 45, "{}", percentile(&out, 0.5));
        let (low, high) = (percentile(&out, 0.1), percentile(&out, 0.9));
        assert!(high - low <= 24, "grain {low}..{high}");
        assert!(percentile(&out, 0.999) > 180);
    }
}

#[test]
fn drawings_codes_and_text_stay_as_they_are() {
    // Slightly uneven, as after a round of JPEG.
    let code = scene(|x, y| if grain(x / 9, y / 9, 2) == 0 { grain(x, y, 4) as f64 } else { 252.0 + grain(x, y, 4) as f64 });
    let text = scene(|x, y| {
        let ink = y % 20 < 11 && x % 9 < 2 + grain(x / 9, y / 20, 3) && x % 90 < 75;
        (if ink { 40.0 } else { 244.0 }) + grain(x, y, 3) as f64
    });
    for photo in [&code, &text] {
        for panel in panels() {
            let out = auto(photo, &panel);
            let far = photo.data.iter().step_by(3).zip(&out).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(far <= Some(2), "{far:?}");
        }
    }
}

#[test]
fn the_ends_of_the_sliders_stay_usable() {
    let photo = scene(|x, y| 25.0 + (x / 2) as f64 + grain(x, y, 20) as f64);
    for auto in [true, false] {
        for end in [-100, 100] {
            for part in 0..4 {
                let mut a = Adjust { auto, ..Adjust::default() };
                match part {
                    0 => a.brightness = end,
                    1 => a.contrast = end,
                    2 => a.sharpness = end,
                    _ => a.lift = if end > 0 { 100 } else { 0 },
                }
                for panel in panels() {
                    let out = prepare_gray(&photo, BW, BH, &a, &panel).unwrap().data;
                    let (low, mid, high) = (percentile(&out, 0.1), percentile(&out, 0.5), percentile(&out, 0.9));
                    assert!(high - low >= 70 && (60..=215).contains(&mid), "{a:?}: {low} {mid} {high}");
                }
            }
        }
    }
}
