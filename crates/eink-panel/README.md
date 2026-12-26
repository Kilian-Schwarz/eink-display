# eink-panel

Rust driver for the Waveshare `epd7in5_V2` (800x480, black/white or 4 gray) and
`epd7in3e` (800x480, 6 colors) panels on a Raspberry Pi. It replaces the Python
client's use of the Waveshare library and sends the same bytes.

## Usage

```rust,no_run
use eink_panel::{Mode, Model, Options, Panel, Trigger, PIXELS};

# #[cfg(target_os = "linux")]
# fn main() -> eink_panel::Result<()> {
let mut panel = Panel::open(Model::Epd7in5V2)?; // panel stays unpowered

// One byte per pixel, row major, 0 = black.
let frame = vec![3u8; PIXELS];
panel.show(Mode::Gray4, &frame, Options::default())?; // ends asleep, PWR off

// Small change in black/white, triggered by a person.
let options = Options { partial: true, trigger: Trigger::Manual };
panel.show(Mode::Mono, &vec![1u8; PIXELS], options)?;

println!("next automatic full refresh in {:?}", panel.time_until_full_allowed());
panel.clear(Trigger::Manual)?;
# Ok(())
# }
# #[cfg(not(target_os = "linux"))]
# fn main() {}
```

| Mode | Level indices |
| --- | --- |
| `Mono` | 0 black, 1 white |
| `Gray4` | 0 black, 1 dark gray, 2 light gray, 3 white |
| `Color6` | 0 black, 1 white, 2 yellow, 3 red, 4 blue, 5 green |

Frames are always 800x480. Rotate before calling `show`.

## Rules the `Panel` type enforces

- After every operation the panel is in deep sleep and PWR is off, also when an
  error occurs (BUSY is given up after 60 s).
- Automatic full refreshes are at least 180 s apart (`Error::TooSoon` tells how
  long to wait). `Trigger::Manual` skips the check.
  `restore_last_full` continues the interval after a restart.
- After 5 partial refreshes the next one is a full refresh. Without a known
  previous image, with gray in the changed area, or on a 4 gray frame, a
  partial request also becomes a full refresh.

`Model::limits` returns the limits with their sources, `None` if no
manufacturer states one.

Power is cut in `Drop`. That does not happen if the process is killed by a
signal or panics with `panic = "abort"`, so the application should handle
`SIGTERM` and let a running refresh finish.

`Epd7in5V2` and `Epd7in3e` expose the single steps of the reference driver
(`init`, `init_fast`, `init_part`, `init_4gray`, `display`, ...). They do not
guard the power supply.

## Which panel is it?

`detect` asks the panel. It neither switches on a voltage nor refreshes, so the
image stays, and the panel is without power afterwards.

```rust,no_run
use eink_panel::{detect, Confidence, Model, Recorder, Verdict};

# fn main() -> eink_panel::Result<()> {
let mut transport = Recorder::default(); // on the device: LinuxTransport::open()?
let (probe, detection) = detect(&mut transport)?;
match detection.verdict {
    Verdict::Found { model, confidence: Confidence::Certain, .. } => println!("{}", model.driver()),
    Verdict::Found { model, .. } => println!("{}? Please confirm", model.driver()),
    Verdict::Unsupported(name) => println!("no driver for {name}"),
    Verdict::Unknown(why) => println!("ask the user: {why:?}, {:?}", probe.fingerprint()),
}
# Ok(())
# }
```

The black/white 7.5 inch panel is recognised by its controller (UC8179) and by
color mode and size in the controller's memory. What the 6 color panel answers
is not published, so it is `Unknown` until an answer has been recorded and a
rule added to `judge` in `src/detect.rs`. HATs of this kind have no ID EEPROM.

## 4 gray

Panels sold after 2023-10-24 have a waveform for it in their memory. Older ones
run their fast black/white waveform instead: dark gray becomes black, light gray
white. `Panel` therefore reads the memory before the first 4 gray frame and, if
there is no gray waveform, loads a published one (`GRAY4_FACTORY`, or
`GRAY4_DEMO`) into the registers. `Panel::set_source` overrides this. Every
register waveform is checked: no direct voltage left over in any table, constant
VCOM, 15 V, 10 s at most. They are made for room temperature; only the full
black/white refresh adapts to the temperature.

The two bit planes are:

| level | code | plane `0x10` | plane `0x13` |
| --- | --- | --- | --- |
| black | 00 | 1 | 1 |
| dark gray | 01 | 0 | 1 |
| light gray | 10 | 1 | 0 |
| white | 11 | 0 | 0 |

## Partial refresh

```rust
use eink_panel::{Error, Mode, Model, Panel, Recorder, Window, PIXELS, WIDTH};

# fn main() -> eink_panel::Result<()> {
let mut panel = Panel::with_transport(Model::Epd7in5V2, Recorder::default());
let old = vec![1u8; PIXELS];
panel.restore_shown(Mode::Mono, &old, 0)?; // only in a new process

let clock = Window::around(83, 40, 150, 60).expect("on the panel");
let mut new = old;
new[50 * WIDTH + 100] = 0;
match panel.show_windows(Mode::Mono, &new, &[clock]) {
    Err(Error::NeedsFull(why)) => println!("show a full frame: {why}"),
    result => println!("{} refreshes", result?),
}
# Ok(())
# }
```

A window starts and ends at multiples of 8 pixels in x. The reference driver
keeps the panel powered between partial refreshes. This crate powers it off,
which loses the controller's image memory, so it writes the previous and the
new image completely (commands `0x10` and `0x13`) and then refreshes only the
window. In this mode 1 means white in both memories; the derivation is in the
documentation of `Epd7in5V2::refresh_window`.

Over a 4 gray frame a waveform from the registers is used
(`PARTIAL_OVER_GRAY`, 0.7 s, derived in this crate), which applies no voltage to unchanged pixels; the one in the
panel's memory drives them for one frame. Checked on one device (panel from
before 2023-10): after 6 partial refreshes the gray around the clock was
unchanged, the digits black and without a shadow. Turn it off with `set_partial_over_gray(false)`; check another panel
with `panel_test gray-clock`.

## Hardware

`/dev/spidev0.0` (4 MHz, mode 0), BCM GPIO 17 (RST), 25 (DC), 18 (PWR),
24 (BUSY, pull-down); CS is GPIO 8, driven by the SPI controller. The GPIO chip
is found by its label (`pinctrl-*`). The user needs access to the `spi` and
`gpio` groups. No other program may hold these lines at the same time.

## Device check

```sh
cargo zigbuild --release --target arm-unknown-linux-musleabihf -p eink-panel --examples
./panel_test gray4-bars        # four labelled bars and a ramp
./panel_test mono-bars
./panel_test image photo.pgm   # 800x480 PGM, add --mono for 1 bit
./panel_test clear
./panel_test detect dump.txt   # which panel? no refresh, saves all answers
./panel_test sensor            # no refresh, reads temperature and waveforms
./panel_test fast
./panel_test partial-clock     # one full and 5 partial refreshes
./panel_test gray4-then-partial
./panel_test --dry-run clear   # print the command sequence only
```

`sensor` reads over the MOSI line. This works only if the adapter connects it
to the panel in both directions. In `partial-clock` the left field has to be
white and the right one black at odd steps; if it is the other way round, the
polarity is wrong.

If `gray4-bars` does not show four clearly different bars, try `--gray demo`,
`--vcom 12` and `--slow`.
