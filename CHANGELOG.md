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
- Connecting two frames: tap the other one, type the number from its display. After that each frame shows its own pictures
- See the photos of a connected frame and copy them over, at home directly, from elsewhere through the server. Hidden photos stay private, and you can switch this off
- The project is now called Paper Pictures, with a new logo
- Draw in the browser and watch it appear: on the black and white display a line shows up after about 0.6 seconds (measured on a Pi Zero W). The color display takes the drawing when you tap "Show on the display". On the color display the new picture takes about 22 seconds
- Copy pages, your own templates, whole albums and single schedule entries from a connected frame. Your own schedule is never replaced, and calendar addresses or Wi-Fi details stay with their owner
- Large photos reach the frame faster at home: 6 instead of 10 seconds for 2.3 MB on a Pi Zero W. Through the server it takes about 5, so that stays the way for large ones
- The cloud page loads pictures through the server right away and switches to the direct connection once it stands. Before, some pictures stayed empty
- After a power cut the frame could fail to open its setup Wi-Fi, or find the display busy and stay blank for an hour. Both fixed
- The clock with seconds changes faster on displays that take their grays from the program
- Updates come from an update service with its own signature chain instead of GitHub. Without a configured address the frame never asks
- Once a day the frame reports its version, display type and Pi model, whether updates worked and where the program crashed. Never photos, texts, names, place or Wi-Fi. This is on by default; setup and the start page say so, and you can switch it off there or later under Settings, Updates. The first report leaves a day after the notice at the earliest
- Sign-in pages show the name and logo
- What you type no longer gets lost: not when you keep typing while a page is being saved, not when the browser reloads the page, and not when the sign-in runs out
- If two phones change the same page at once, both changes are kept. The frame only asks when they contradict each other
- After a lost answer, trying again no longer creates a second page, copy or entry
- The list of an earlier upload no longer shows up in other windows. Check boxes on photos stay below the button bar and are easy to see in the dark
- On a phone the text field in the page editor stays visible above the keyboard
- The page for use away from home has a new address, paperpictures.app. Frames move there by themselves, without connecting again
- A tap on the start page no longer goes astray when the page finishes loading at that moment
- The page for use away from home finds every frame on your Wi-Fi, also slow ones
- A new frame joins the family you already belong to by itself
- Connected frames stay in step over the internet too. Login details such as Wi-Fi or calendar addresses only travel on the shared Wi-Fi
- A change made while two frames were just talking to each other now arrives right away, before it could take hours
- The setup Wi-Fi is called `Paper-Pictures-…`. Frames that are already set up keep their name and address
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
- With several frames at home, `http://eink.local` first asks which one you want, and every page has a switch to the other frames at the top
- Put the frame or paperpictures.app on the home screen of your phone, with its own icon
- Your browser keeps the small previews of your photos and loads them ahead at home
- "One photo" in the page builder stays one photo when you change another spot, the layout or the style
- The schedule suggests what is coming up, with a finished page: New Year's Eve, Easter, Halloween, Advent, Christmas and the birthdays on your list. One tap adds it
- Anniversaries from your list and days of your own are easy to add to the schedule
