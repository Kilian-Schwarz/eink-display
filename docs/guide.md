# Paper Pictures: building a frame and passing it on

English · [Deutsch](guide.de.md)

This guide is for you if you build frames and give them away. You do not need to write any code. If you were given a finished frame, all you need is the [help page](help.md).

**Want to sell frames? Please ask and check first.** The [license](../LICENSE) of the program only allows noncommercial use, so you need our agreement before selling. The easiest way is an [issue](https://github.com/Kilian-Schwarz/eink-display/issues). Anyone who sells electrical devices also has duties of their own. We cannot tell you which ones apply to you; ask an advice service.

- [Parts](#parts)
- [Writing the memory card](#writing-the-memory-card)
- [Putting it together](#putting-it-together)
- [First test on the table](#first-test-on-the-table)
- [Fitting it into the case](#fitting-it-into-the-case)
- [Testing the setup once](#testing-the-setup-once)
- [Resetting and packing](#resetting-and-packing)
- [If something does not work](#if-something-does-not-work)
- [Running without internet](#running-without-internet)
- [Checklist before you hand it over](#checklist-before-you-hand-it-over)

## Parts

| Part | What to look for |
|---|---|
| Raspberry Pi: Zero W, Zero 2 W or 3B | This is the small computer inside the frame. The Zero is sold with and without a pin header. Take the one with pins, or you will have to solder. |
| Display: Waveshare 7.5 inch V2 or Waveshare 7.3 inch E | The first shows black, white and gray, the second six colors. Buy it with the board for the Raspberry Pi, called "HAT" on the box. |
| Memory card (microSD) | 4 GB or more, better 16 or 32 GB. |
| Power supply for the Raspberry Pi | At least 1.2 A. The number is printed on the supply. |
| For writing the card: a computer with a card reader | You only need it for the memory card. |

Other displays of the same size often look alike and still do not work. Compare the exact name before you buy.

## Writing the memory card

Download the file `bilderrahmen-….img.xz` from the [releases](https://github.com/Kilian-Schwarz/eink-display/releases). If there is none yet, no finished version is out. Leave the file as it is and do not unpack it. You also need the free program Raspberry Pi Imager from raspberrypi.com/software.

Everything already on the card will be erased.

1. Put the card into the computer and open the Imager.
2. Choose your Raspberry Pi as the model, for example "Raspberry Pi Zero" for the Zero W.
3. When choosing the operating system, scroll to the very bottom. Click "Use custom" and select the file.
4. Choose the card as the target. Check name and size: an external hard disk in this list would be erased just the same.
5. If the Imager asks about settings such as Wi-Fi or user name, decline. The frame ignores them.
6. Start writing and wait until the check has finished too. If Windows then wants to "format" the drive, always cancel.

Every frame gets its own freshly written card. Do not copy a card from a finished frame: you would hand over your Wi-Fi password and your photos with it.

## Putting it together

Leave the power supply off until everything is connected.

<img src="images/help/aufbau.svg" width="640" alt="Order of the parts: display, orange cable, adapter, white cable, board on the Raspberry Pi with memory card, power supply">

1 display, 2 orange cable, 3 adapter, 4 white cable, 5 board on the Raspberry Pi, 6 memory card, 7 power supply

1. Slide the memory card into the Raspberry Pi.
2. Push the display's board onto the pins. All pins have to be in, and no row may stick out.
3. If the board has small switches, set them as shown on the sheet that came with the display.
4. Connect display, adapter and board with the flat cables.

**The white cable is where things go wrong most often.** It fits both ways but only works one way.

<img src="images/help/kabel.svg" width="420" alt="Left, wrong: a blue strip shows at the connector. Right, correct: printed text and silver strips show">

Look at both ends. On the side with the connectors you must see printed text and silver strips. If you see a blue strip there, that end is the wrong way round. To turn it over:

1. Flip up the black latch.
2. Pull the cable straight out and turn it over.
3. Push it in all the way and press the latch down again.

Leave the orange cable where it is. The colors here are those of the 7.3 inch display. The cable may look different on others.

## First test on the table

Test before you screw or glue anything.

1. Plug in the power supply. The first time takes a few minutes.
2. The display flickers. Then it shows "Connect the frame to Wi-Fi" and a QR code.
3. Unplug it again. The QR code stays, because the display keeps its picture without power.

If there is nothing to see after 15 minutes, go to [If something does not work](#if-something-does-not-work).

## Fitting it into the case

The frame shows its pictures in landscape format. If the picture is upside down after fitting, turn on "Picture is upside down" under "Settings". It stays that way even after a reset.

- **No pressure on the display.** It just rests there and is held at the edge.
- **No moisture.** Let glue, oil and varnish dry completely before you put the display in.
- **Do not fold the flat cables.** Lay them in a wide curve.
- **Keep the plug within reach.** Anyone who forgets the password unplugs it three times. That must work without tools.
- **Keep the memory card accessible.** Plan a back panel that you can unscrew.
- **No metal around the Raspberry Pi.** It blocks the Wi-Fi.

The display is made for 0 to 50 °C. Strong sun harms it.

Plug the frame in once more after fitting it. A cable easily slips when you close the case.

## Testing the setup once

Go the same way as the person who will get the frame, ideally with the [leaflet](print/leaflet-a4.pdf) in your hand. Use your own Wi-Fi and any password. You will erase both afterwards.

1. Follow the three steps on the leaflet until the display says "Connected".
2. Put your phone back on your own Wi-Fi, scan the new code and upload a photo.
3. Open the photo and tap "Show now". Is it straight on the display, and is nothing cut off?

## Resetting and packing

Always reset the frame before you give it away. Otherwise your Wi-Fi password and your photos are still on it.

1. Open the frame's page and tap "Settings" at the bottom.
2. Tap "Reset" and then "Reset frame".
3. Clear the box "Keep my photos".
4. Tick the box below it and tap "Reset now".
5. Leave it plugged in until the display shows the setup QR code again. Then wait another 5 minutes and unplug it.

The QR code stays on the display inside the box. That is fine. It only works once the frame has power again.

Print the leaflet [in English](print/leaflet-a4.pdf) or [in German](print/beipackzettel-a4.pdf): on both sides, flip on the short edge, at 100 % size. One sheet makes two leaflets. Write your name and phone number on the back. For anything about cables and the memory card, the help page sends people to you.

Include the power supply you tested with. With a weaker one the display may stay blank.

## If something does not work

### The display stays blank

Go through these in order, and unplug the frame every time before you reach into the case.

1. Look at the white cable, at [both ends](#putting-it-together). Plugging it in the wrong way rarely breaks anything.
2. Check the power supply. It needs at least 1.2 A.
3. Write the card again, preferably a different one.

Once it has power, the display should flicker within 5 minutes.

If the power went out during the first start, just plug the frame in again. It carries on.

### It does not find the Wi-Fi

- **It is missing from the list:** Older frames such as the one with the Zero W only know 2.4 GHz Wi-Fi. You turn that on in the router, usually under "Wireless".
- **The password was wrong:** After a short while the frame opens its own Wi-Fi again. The display names the reason.
- **The router only allows WPA3:** Set it to "WPA2 + WPA3". The frame cannot use WPA3 alone.

### The display is broken and the password is lost

Normally [unplugging three times](help.md#forgot-the-password) is enough for a new password. If the display stays dark, use the memory card:

1. Unplug the frame, take out the card and put it into a computer.
2. On the drive "bootfs", create an empty file named `zuruecksetzen.txt`.
3. Put the card back and leave the frame plugged in for 5 minutes. It forgets only the sign-in password.

If it was running without internet, put the card into the computer once more. The file `zugang.txt` contains the name and password of its Wi-Fi. Connect to it, open `http://10.42.0.1` and set a new password.

## Running without internet

This mode has not been tested on a real frame yet. Expect that something may not work.

In a garden shed or with people who have no internet, the frame permanently runs its own small Wi-Fi, the hotspot. Photos, pages and the schedule work as usual. Weather, online calendars, news, Home Assistant, syncing with a second frame, remote access and updates are not available this way. Security updates also stop until the frame is back on a Wi-Fi.

**During setup:** Tap "Use without Wi-Fi" below the list of networks.

**Switching later:** Open the frame's page on your phone, tap "Settings" and then "Use without internet". Set a name and a password. The display then shows two QR codes. Scan the one next to 1, then the one next to 2, and sign in with the frame's password; only then does the change take effect. If nobody signs in within ten minutes, the frame reverts everything.

**Back to Wi-Fi:** Choose "Back to Wi-Fi" in the same place. The frame still knows the old Wi-Fi, or you pick a new one from the list. If the connection fails, the hotspot comes back.

**When it transmits:** You can set a daily time window, for example 5 pm to 9 pm, or let the hotspot run only after plugging in. After every plug-in it is on for 30 minutes in any case. Outside the window, unplug it once and plug it back in.

**Time:** After a power cut the frame no longer knows the time. Until the next sign-in it shows neither time nor date. Photos keep changing, entries in the schedule with a day or time wait, and quiet hours do not apply. When you sign in with your phone, it takes over the phone's time.

**Passwords:** Such a frame has two, one for its hotspot and one for signing in. [Unplugging three times](help.md#forgot-the-password) helps with both. Under "Settings", "Wi-Fi and hotspot" you can print an access card. Keep it behind the frame.

If phones say "no internet", stay connected. For the range, expect the same room and perhaps the next one.

## Checklist before you hand it over

- [ ] The picture appears, straight and the right way up.
- [ ] I went through the whole setup once, up to the first photo.
- [ ] The frame is reset, and my photos are gone too.
- [ ] The display shows the QR code for the setup again.
- [ ] The power supply I tested with is included, at least 1.2 A.
- [ ] The leaflet is included, with my name and phone number.
- [ ] Only when selling: permission and duties are settled.

<!-- nur-github -->
This guide is also available [for printing](print/building-guide-a4.pdf).
<!-- /nur-github -->
