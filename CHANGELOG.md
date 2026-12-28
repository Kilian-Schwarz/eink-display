# Changes

The section of a version becomes the text of its release.

## [Unreleased]

First version in Rust, will be 2.0.0.

- A single program for display, interface and schedule, also for the Pi Zero W
- Displays: Waveshare 7.5 inch V2 with 4 grays, Waveshare 7.3 inch E with 6 colors
- Setup with your phone through the frame's own hotspot
- Setup now takes two steps: your Wi-Fi and a password for the frame. The display shows one QR code instead of two, and the code after connecting signs your phone in
- The frame asks for its place once it is online. A postal code works too, and codes from your own country come first
- Type `http://eink.local` at home to reach a frame without knowing its address. The sign-in page lists the other frames on your network
- On the home network the cloud page talks to the frame directly. Larger photos still go through the server
- Shorter texts on the longest pages
- Colors of the 7.3 inch display follow values measured on a real one, greens are less blue
- Resetting keeps "picture is upside down"
- New help for the person who gets a frame and a separate building guide, both also for printing
- English and German: the interface follows your browser, the display follows its own setting, all 182 templates come in both languages
- The 7.3 inch color display does not report its type. A new frame now takes a ready display without an answer for the color one, so the setup codes appear without a choice
- A fresh memory card grows to its full size on the first start (it stayed at 1 GB before)
- Use without internet, with the frame's own hotspot only (not yet tested on a real frame)
- Clock every minute or, on the black and white display, with seconds. Seconds wear the display out quickly, so the frame asks first
- Photos are tuned to the measured gray levels of the display
- Photos have a title and, separately, a caption on the picture
- The frame brightens dark photos by itself
- Weather, calendar and other items change on their own on the black and white display, without a full refresh; on photos and gray they wait for the next one
- Two frames can only be connected after the other one has allowed it
- The setup Wi-Fi is called `E-Ink-Display-…`. Frames that are already set up keep their name and address
- Access from away without a VPN, off by default. The server for it is a separate, non-public project running as a trial
- Away from home you can edit pages, schedule and most settings. Wi-Fi, password, pairing and reset stay at home
- 16 landscape pictures come with a new frame and step aside for your own photos
- Photos, albums, pages from templates, schedule, counters, weather, calendar
- Birthdays and anniversaries from a list on the frame
- Up to five calendars in one field
- Waste collection dates from a calendar address or a calendar file
- Device page as an overview with subpages
- Signed updates at night, going back to the old version if the new one does not start
- A clock on grays changes only its digits, with its own waveform (not yet measured on a frame)
