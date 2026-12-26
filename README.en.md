# E-Ink Display

Software for a picture frame with a paper-like display and a Raspberry Pi. It shows photos, calendars and weather, and you control it from your phone on your own Wi-Fi, without an account. Where there is no internet, it is meant to open its own Wi-Fi. The user interface is in German. [Deutsche Fassung](README.md)

There is no finished version to download yet: the SD card image has been built and checked on a computer, but never started on a Pi.

It supports the Raspberry Pi Zero W, Zero 2 W and 3B with the Waveshare 7.5 inch V2 (black and white, 4 grays) or the Waveshare 7.3 inch E (6 colors). Write the image to an SD card with the Raspberry Pi Imager, power the frame, scan the two QR codes on the display and follow the steps on your phone.

- **Without internet:** the frame runs its own hotspot. Weather, news and updates are not available then. Not yet tested on a real frame.
- **Clock:** on the black and white display it can change every minute, or show seconds. Seconds wear the display out quickly, so the frame warns you before you turn them on.
- **Photos:** you can brighten dark pictures and give each one a title (for finding it) and a caption shown on the picture.
- **Away from home:** you can set up a VPN (NetBird, Tailscale or WireGuard). Access through a relay server without a VPN is in development; the server is not part of this project.

Photos stay on the frame. It contacts the weather, calendar and news services you turn on, and GitHub once a night for updates.

The source is available, not open source. Private use and changes are fine; selling it or using it in a business needs an agreement first. The [PolyForm Noncommercial License 1.0.0](LICENSE) applies, third-party parts are listed in [NOTICE](NOTICE).

"E Ink" is a trademark of E Ink Corporation. This project is not affiliated with it.
