# Paper Pictures

English · [Deutsch](README.de.md)

Photos, calendars and weather on a display that looks like printed paper and draws noticeable power only when the picture changes. You control the frame from your phone, on your own Wi-Fi and without an account. Where there is no internet, it is meant to open its own Wi-Fi.

![Six example pages: weather, photo with date, waste collection, clock, birthday, meal plan](docs/images/examples.png)

**There is no finished version to download yet.** The SD card image has been set up once on a Raspberry Pi 3 with the 7.3 inch color display, from writing the card to the home Wi-Fi. More testing is needed before it appears under [Releases](https://github.com/Kilian-Schwarz/eink-display/releases). The interface is in English and German.

## What you need

| Part | Supported |
|---|---|
| Raspberry Pi | Zero W, Zero 2 W, 3B |
| Display | Waveshare 7.5 inch V2 (black and white, 4 grays) or Waveshare 7.3 inch E (6 colors) |
| Also | SD card with 4 GB or more, power supply with 1.2 A or more |

Other displays of the same size often look identical and still do not work. Check the exact model name before you buy.

## Setting up

1. Write the image from the releases to the SD card with the Raspberry Pi Imager.
2. Put the card into the Pi, connect the power supply and wait a few minutes. The display shows a QR code.
3. Scan it with your phone. It connects you to the frame's Wi-Fi, which is called `Paper-Pictures-` plus four characters. A page opens: tap your own Wi-Fi, enter its password, then set a password for the frame.
4. Switch the phone back to your Wi-Fi, scan the new code on the display and upload photos.

If you have a finished frame, the [help page](docs/help.md) explains everything with pictures, including moving house and a forgotten password.

Building one yourself, to keep or to give away? The [building guide](docs/guide.md) covers parts, memory card, cables, fitting and a checklist, also [for printing](docs/print/building-guide-a4.pdf). Put the [leaflet](docs/print/leaflet-a4.pdf) in with every frame. One A4 sheet printed on both sides makes two.

## What else it does

**Without internet.** In a garden shed, or at the home of someone without internet, the frame runs its own hotspot and your phone connects to it directly. Weather, news and updates are not available then. This mode has not been tested on a real frame yet. [More in the guide](docs/guide.md#running-without-internet).

**Clock.** On the black and white display it can move on every minute, or show seconds if you want. Seconds wear the display out quickly, and the frame warns you before you turn them on. [What that means](docs/clock-and-photos.md).

**Weather, calendar and clock on their own.** If only the weather changes, the black and white display redraws just that area and the rest of the page does not flicker. If the weather sits on a photo or on gray, the change waits for the next full refresh. The color display cannot do this and always changes the whole picture. On a real frame we have only seen this with the clock so far, not with weather or calendar.

**Photos.** The frame brightens dark pictures by itself, tuned to the display. If that is not enough, there is a slider. Each photo can have a title, so you can find it again, and a caption shown at the bottom left of the picture.

**Birthdays and anniversaries.** You keep a list on the frame, and a page shows who is next.

**Several calendars.** One calendar field combines up to five calendars. Each event carries a short mark so you can see where it comes from. If one calendar cannot be reached, the others stay.

**Waste collection.** The frame shows which bin is collected next, as a notice or as a list. The dates come from a calendar address or from a calendar file provided by your waste company. It has not been checked with a real file from a waste company yet.

**Device overview.** The **Settings** page lists all settings in four groups, many of them with their current state. Problems are shown at the top.

**Two frames.** They can share photos and pages. A frame only accepts the connection after you allow it under **Settings** on that frame, and the permission expires after a few minutes.

**Away from home.** You can set up a VPN (NetBird, Tailscale or WireGuard) in the interface. There is also **Away from home** under **Settings**, which needs no VPN: the frame keeps a connection to a server, and you operate it through that server. It is off by default. The server is a separate project and not public; the preset one is running as a trial and is not open to everyone. Whoever operates it could technically see what you view while away. The frame tells you so before you turn it on.

## What data leaves the frame

Photos and settings are stored on the SD card in the frame. It goes online for what you turn on: weather, calendar, news. Each provider sees your internet address, and the weather service also sees the location. At night the frame asks its update service for a new version. Once a day it also reports its version, display type and Pi model, whether updates worked and where the program crashed. Photos, texts, names, place and Wi-Fi are never included. This is on by default. You can switch it off during setup, on the start page or later under **Settings**, **Updates**. If you build the program yourself without an update service, it neither asks nor reports. With **Away from home** the frame can also report to the server once a day how often the picture changed, how long it ran and how often it started, plus the display model and a checksum of the device number. You can switch that off there. The connection between phone and frame is not encrypted on your own Wi-Fi, so do not expose the frame to the internet.

## License

The source code is available to read. You may use, look at and adapt the program privately. Selling it or using it in a business is only possible by agreement, most easily through an [issue](https://github.com/Kilian-Schwarz/eink-display/issues). The text of the [PolyForm Noncommercial License 1.0.0](LICENSE) is what applies. Third-party parts are listed in [NOTICE](NOTICE), and the operating system in the SD image has [its own licenses](docs/sd-image-licenses.md).

"E Ink" is a trademark of E Ink Corporation. This project is not affiliated with it, nor with Waveshare or Raspberry Pi.

## For developers

Building and layout: [docs/technical.md](docs/technical.md). Contributing: [CONTRIBUTING.md](CONTRIBUTING.md). Found a security problem: [SECURITY.md](SECURITY.md).
