# Help for the picture frame

English · [Deutsch](help.de.md)

- [Plug in and set up](#plug-in-and-set-up)
- [Forgot the password](#forgot-the-password)
- [Moved, new router, different Wi-Fi](#moved-new-router-different-wi-fi)
- [Start from scratch](#start-from-scratch)
- [Blank or old picture](#blank-or-old-picture)
- [Plug, flickering, care](#plug-flickering-care)

The frame speaks German. German words are quoted here as you will see them.

## Plug in and set up

**1. Plug it in.** The first time takes a few minutes. Then the display shows two QR codes, which are two squares with a dot pattern.

<img src="images/help/einstecken.svg" width="320" alt="Frame with two QR codes, the plug is in the socket">

**2. Scan the left code.** Open the camera on your phone, point it at the left code and tap the message that appears. Your phone is now connected to the frame instead of your Wi-Fi. If it warns about "no internet", stay connected anyway.

<img src="images/help/scannen.svg" width="320" alt="A phone scans the left one of the two QR codes">

**3. Answer the questions.** Usually a page opens by itself. If not, scan the right code. You will be asked for two passwords:

- The **Wi-Fi password** ("WLAN-Passwort") belongs to your internet. It is often on the back of the router.
- The **password for the frame** ("Neues Passwort für den Rahmen") is one you make up, at least 8 characters. Write it down.

<img src="images/help/eingeben.svg" width="320" alt="Choose the Wi-Fi on the phone, type the password and write it on a note">

When you tap "Jetzt verbinden" (connect now) at the end, your phone loses the connection to the frame. That is how it should be.

**4. Upload photos.** After one or two minutes the display says "Verbunden" (connected) and shows a new QR code. Put your phone back on your Wi-Fi, scan the code and sign in with the frame's password.

<img src="images/help/verbunden.svg" width="320" alt="The frame shows a check mark and a QR code, next to it a phone with photos">

If two codes appear again instead, the Wi-Fi password was usually wrong. The reason is at the top of the display. Start again at step 2.

Your Wi-Fi is not in the list? Older frames only know 2.4 GHz Wi-Fi. You turn that on in the router.

## Forgot the password

All you need is the plug and a clock. Photos and pages stay.

<img src="images/help/dreimal.svg" width="640" alt="Three times: unplug, plug in, wait 2 minutes. Then the display shows a six-digit number">

1. Unplug, plug back in, wait 2 minutes. Do this three times in a row. The third time, leave it plugged in. The timing does not have to be exact; anything between one and a half and four minutes counts.
2. The display shows a number with six digits and two QR codes. Scan the left one.
3. If a page opens by itself, close it. If an iPhone asks, choose "Use Without Internet".
4. Open the browser, for example Safari or Chrome, and type into the address bar at the top: `http://10.42.0.1/login`
5. Tap "Passwort vergessen?" (forgot password), enter the number and set a new password.

The number is valid for 15 minutes, and you have five attempts. If no number appears or the time is up, start over. Afterwards the frame goes back to your Wi-Fi by itself, after about half an hour at most. All other phones have to sign in again.

Is the display broken? Then use the memory card: [guide](guide.md#the-display-is-broken).

## Moved, new router, different Wi-Fi

<img src="images/help/neueswlan.svg" width="320" alt="From one house with Wi-Fi to the next">

**The old Wi-Fi is gone:** Plug the frame in and wait about 10 minutes. It first looks for its old Wi-Fi, then it shows two QR codes again. Continue with [step 2](#plug-in-and-set-up). The frame's password stays the same.

**The old Wi-Fi is still running:** Open the frame's page, tap "Gerät" (device), "WLAN" (Wi-Fi) and "WLAN wechseln" (change Wi-Fi). The display then shows the two codes.

**You cannot open the page, or you lost the address:** Unplug and plug in three times as under [Forgot the password](#forgot-the-password). Once the two QR codes are there, continue with [step 2](#plug-in-and-set-up) and choose your Wi-Fi. At the end the display shows the address.

## Start from scratch

For example when you give the frame away. Pages, schedule, Wi-Fi access and password are erased. None of it can be brought back.

1. Open the frame's page and tap "Gerät" (device) at the bottom.
2. Tap "Zurücksetzen" (reset) and then "Rahmen zurücksetzen" (reset frame).
3. If the photos should go too, clear the box "Meine Fotos behalten" (keep my photos).
4. Tick the box below it and tap "Jetzt zurücksetzen" (reset now).

After a few minutes the display shows two QR codes again, as on the first day. If you forgot the password, [set a new one](#forgot-the-password) first.

## Blank or old picture

<img src="images/help/ohnestrom.svg" width="320" alt="The plug is out, the picture is still on the frame">

The picture stays even without power. A picture on the display does not mean the frame is running.

1. Is the plug in, and does the socket have power?
2. Unplug, wait 10 seconds, plug back in, wait 5 minutes.
3. If the display is still blank 15 minutes after the first start, try another power supply. It must be marked 1.2 A or more.
4. Still blank? Then the memory card has to be written again: [guide](guide.md#on-the-computer). It is easiest to ask the person who built the frame.

If the top of the display says "WLAN nicht erreichbar" (Wi-Fi not reachable), check the router. As soon as it is back, the frame reconnects by itself. At night the picture does not change if a quiet time ("Ruhezeit") is set under "Gerät".

## Plug, flickering, care

<img src="images/help/pflege.svg" width="440" alt="No sun, no moisture, do not press on the display">

**May I unplug it?** Yes. After making changes, wait 5 minutes so that everything is saved. Do not unplug it during an update; those mostly run at night.

**The picture flickers.** That is normal when it changes. Black and white displays take a few seconds, color ones about 20.

**Care.** Keep it away from direct sun and moisture, and do not press on the display. It is made for 0 to 50 °C, so not for outdoors in winter.

---

The leaflet can be printed again [in English](print/leaflet-a4.pdf) and [in German](print/beipackzettel-a4.pdf): print on both sides, flip on the long edge, at 100 % size, then cut along the marks. One sheet makes four leaflets.

The frame is a private hobby project. Setup, reset and the steps with the plug have so far only been tried on a computer, not on a finished frame. If yours behaves differently, [please tell us](https://github.com/Kilian-Schwarz/eink-display/issues).

More detail is in the [full guide](guide.md).
