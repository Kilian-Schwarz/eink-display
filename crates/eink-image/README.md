# eink-image

Makes photos look right on e-ink panels (black/white, four grays, six colors) and keeps text and
lines sharp. Pure library: no files, no network, no state, no `unsafe`, no dependencies.

## Use

```rust
use eink_image::{
    prepare_gray, quantize_gray, Adjust, Dither, GrayImage, Panel, RgbImage, GRAPHIC,
};

fn main() -> Result<(), eink_image::Error> {
    let panel = Panel::mono(); // or Panel::gray4(), Panel::gray(&[40, 90, 150, 215])?
    let (w, h) = (800, 480);

    // Canvas and mask: everything starts as white graphic.
    let mut canvas = GrayImage::from_raw(w, h, vec![255; w * h])?;
    let mut mask = vec![GRAPHIC; w * h];

    // Text, lines and areas: write gray values, leave the mask at GRAPHIC.
    canvas.data[10 * w..14 * w].fill(0);

    // Photo: crop for a "cover" fit, prepare at the final size, paste, mark in the mask.
    let photo = RgbImage::from_raw(640, 480, vec![40; 640 * 480 * 3])?;
    let visible = photo.crop(80, 0, 480, 480)?;
    let ready = prepare_gray(&visible, 300, 300, &Adjust::default(), &panel)?;
    let (left, top) = (480, 100);
    for (y, row) in ready.data.chunks_exact(ready.width()).enumerate() {
        let at = (top + y) * w + left;
        canvas.data[at..at + row.len()].copy_from_slice(row);
        mask[at..at + row.len()].fill(1); // photo number 1
    }

    let result = quantize_gray(&canvas, &mask, &panel, Dither::Auto)?;
    assert_eq!(result.data.len(), w * h); // level index per pixel, 0 = black
    let preview = result.preview_gray(&panel); // gray bytes for a PNG
    assert_eq!(preview.len(), w * h);
    Ok(())
}
```

Color panels work the same way with `prepare_rgb`, `RgbImage` and `quantize_rgb`. The index order
of `Panel::spectra6()` is black, white, red, yellow, green, blue. That is not the order of
`eink-panel`, the renderer has to translate.

## Mask

| Value | Meaning |
|---|---|
| `GRAPHIC` (0) | Text, lines, areas. Nearest level, never dithered. With two levels a hard threshold at 128, with four levels antialiased edges use the grays. On color panels the nearest pure ink color. |
| 1..=254 | Photo. Give every photo its own number. |
| `PATTERN` (255) | Gray area as a regular 4x4 dot pattern. |

Dither error never crosses between different mask values. Changing a text therefore never changes a
single photo pixel, unless the text is drawn on top of the photo.

## Photos

- `Adjust::default()` is automatic. It analyzes exactly the pixels it is given, so crop first and
  add borders afterwards.
- `Adjust::original()` only scales. The sliders `brightness`, `contrast` and `sharpness`
  (-100..=100, 0 neutral) work in both modes, `lift` (0..=100, default 50) only in automatic mode.
- Flatten transparent images onto their background before calling `prepare_*`.
- Use `resize` for icons and logos that are not photos.
- `prepare_*` depends on the panel: black/white needs brighter midtones and more local contrast
  than four grays, because its dots look darker than their share of white. Do not reuse a prepared
  photo for another panel type.
- The automatic mode measures the subject (middle first, skies and plain backdrops hardly count) and
  lifts it to `SUBJECT_LOW` in `src/photo.rs`. Drawings, codes and screenshots stay as they are.

## Panel calibration

`Panel::gray(&levels)` takes the measured look of each level as an sRGB gray value, dark to light.
Only the relation counts: the darkest level is treated as black and the lightest as white, in the
dither as well as in the preview. `with_dot_gain` (1.0..=3.0) corrects panels whose dots look larger
than their area; without a measurement leave it at 1.0. `prepare_*` already makes up for the dots of
black/white panels, so do not set it on top of that.

The epd7in5_V2 with the loaded waveform shows 0, 40, 146, 255: its light gray looks like 44 % white
dots, its dark gray like 7 %. Text and graphics keep the thresholds of 0, 75, 188, 255.

## Development

- `cargo test -p eink-image`
- `cargo run --release -p eink-image --example contact_sheet -- <out dir> <photo.png>[@WxH]...`
  writes comparison images and prints timings.
- `cargo run --release -p eink-image --example gen_blue_noise -- src/blue_noise_64.bin`
  regenerates the blue-noise tile (void-and-cluster, own implementation).
