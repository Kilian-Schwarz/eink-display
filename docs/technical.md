# Technical notes

English · [Deutsch](technical.de.md)

`cargo test --workspace` runs on Mac and Linux without a display. To try the interface, with the pictures written as PNG files to a folder:

```
cargo run -p eink-app -- serve --data /tmp/eink --port 5080 --panel png:/tmp/bild
```

For the Pi you need `cargo-zigbuild` and Zig: `cargo zigbuild --locked --release -p eink-app --target arm-unknown-linux-musleabihf` (Zero W) or `aarch64-unknown-linux-musl` (3B and Zero 2 W with 64 bit). The program is statically linked. The Zero W only understands ARMv6; a single ARMv7 instruction ends the program, which is why `packaging/release/check_elf.py` checks every build.

| Crate | Task |
|---|---|
| `eink-app` | program, main loop |
| `eink-core` | data, storage, settings |
| `eink-image` | preparing photos for few colors |
| `eink-render` | drawing pages, fonts |
| `eink-panel` | driving the displays |
| `eink-schedule` | schedule |
| `eink-sources` | weather, calendar, news |
| `eink-device` | Wi-Fi, setup, updates |
| `eink-sync` | several frames together |
| `eink-web` | interface and API |
| `eink-tunnel` | **Von unterwegs**: protocol and the frame's end of the connection to the server. The server itself is not included |

`packaging/` holds system services, SD image and publishing, `fixtures/` holds sample data for tests. How a release works (in German): [packaging/release/README.md](../packaging/release/README.md).
