# E-Ink Display: writing the card and setting up the frame

English · [Deutsch](guide.de.md)

Forgot the password? See "Forgot the password" further down; all you need is the power plug.

The interface of the frame is in German. German names are quoted here as you will see them.

You need a card with 4 GB or more (16 or 32 GB is better), a card reader and the free program Raspberry Pi Imager from raspberrypi.com/software. Leave the file `bilderrahmen-….img.xz` as it is. Do not unpack it. Everything already on the card will be erased.

## On the computer

1. Insert the card and open the Imager.
2. As the model, choose the Raspberry Pi that is in your frame, for example "Raspberry Pi Zero" for the Zero W.
3. When choosing the operating system, scroll to the very bottom, click "Use custom" and select the file.
4. Choose the SD card as the target. Check name and size: an external hard disk in this list would be erased just the same.
5. If the Imager asks about customisation such as Wi-Fi or user name, decline. The frame ignores it.
6. Start writing and wait until the verification has finished too. If Windows then wants to "format" the drive, always cancel.

## On the frame

7. Unplug the frame, insert the card, connect the power supply. The first time it takes a few minutes until something appears on the display. If it is still blank after 15 minutes, see the last section.
8. The display shows two QR codes. Scan the left one with the phone camera and join the frame's Wi-Fi. If the phone says "no internet", stay connected.
9. Usually the setup opens by itself. If not, scan the right code or type `http://10.42.0.1`.
10. Set a password for the frame, then choose your own Wi-Fi. The phone loses the connection at this point, which is expected.
11. The display now shows the address of the frame. Switch the phone back to your Wi-Fi, open the address and upload photos.

## Running without internet

This mode has not been tested on a real frame yet. Expect that something may not work.

If you put the frame in a garden shed or give it to someone without internet, you need no Wi-Fi: the frame then permanently runs its own hotspot, a small Wi-Fi just for itself. Photos, pages and the weekly plan work as usual. Weather, online calendars, news, Home Assistant, syncing with a second frame, remote access and updates are not available this way. Security updates also stop until the frame is back on a Wi-Fi.

To switch over: open the frame's page on your phone, open **Gerät** and then "Ohne Internet nutzen" (use without internet), and set a name and password. The display then shows a new QR code. Connect with it and sign in with the frame's password; only then does the change take effect. If nobody signs in within ten minutes, the frame reverts everything.

Back to Wi-Fi: choose "Zurück ins WLAN" (back to Wi-Fi) in the same place. The frame still knows the old Wi-Fi, or you pick a new one from the list. If the connection fails, the hotspot comes back.

The hotspot does not have to transmit all the time. You can set a daily time window, for example 5 pm to 9 pm, or let it transmit only after being plugged in. After every plug-in it is on for 30 minutes in any case. If you cannot reach the frame outside the window, unplug it once and plug it back in.

The clock is lost after every power cut, because the frame has no battery for it. Until the next sign-in it shows neither time nor date; photos keep changing, entries in the weekly plan with a day or time wait, and quiet hours do not apply. As soon as you sign in with your phone, it takes over the phone's time. Without internet the clock drifts a little over the weeks. Every sign-in corrects it.

Some phones say "no internet" and want to switch Wi-Fi: stay connected. Whether mobile data keeps working meanwhile depends on the phone. The range also differs from home to home: expect the same room and perhaps the next one.

## Forgot the password

The frame has up to two passwords: one for the Wi-Fi it transmits itself and one for signing in on its page. The same procedure covers both, and you need neither a computer nor Wi-Fi for it.

1. Unplug, plug back in, wait 2 minutes.
2. Do exactly the same once more. If the frame runs without internet, the display now asks "Passwort vergessen?" (forgot password?).
3. Plug it in a third time and leave it in. After about 2 minutes the display shows the Wi-Fi name, the Wi-Fi password and a six-digit code.

The timing does not have to be exact; anything between one and a half and four minutes counts. Photos, pages and settings stay as they are.

If you only needed the Wi-Fi password, you are done: read it and connect. If you also no longer know the sign-in password, tap "Passwort vergessen?" on the sign-in page, enter the code and set a new one. All other phones have to sign in again afterwards. The code is valid for 15 minutes and at most five attempts. Too late? Then start over.

If the frame runs without internet, you can print an access card with all of this under **Gerät**, "WLAN und Hotspot". Keep it behind the frame.

### The display is broken

Then use the memory card. Unplug the frame, put the card into a computer and create an empty file named `zuruecksetzen.txt` on the drive "bootfs". Put the card back into the frame and power it for 5 minutes. It forgets only the sign-in password.

If it was running without internet, put the card into the computer once more: the file `zugang.txt` contains the name and password of its Wi-Fi. Connect to it, open `http://10.42.0.1` and set a new password.

## If something else does not work

- Power lost during the first start: just plug it in again, the frame carries on.
- The display is still blank after 15 minutes: check the power supply (at least 1.2 A, printed on the supply) and write the card again, preferably a different one.
- Wrong Wi-Fi password entered: after a short while the frame transmits its own Wi-Fi again, and the display names the reason.
- New router or forgotten address: plug in three times as under "Forgot the password". The frame then transmits its own Wi-Fi for 15 minutes, and you choose the new one through it.
- Your Wi-Fi is missing from the list: older frames such as the one with the Zero W only know 2.4 GHz Wi-Fi. Turn it on in your router's settings, usually found under "Wireless".
