# One window with tabs (approach A)

Replaces the "bar unfolds in place" version of the same day.

## Why

The app showed the same things in three places: the bar, the window list and the Control
Center, each with its own header. The user asked for the row with the window name to go, with
tabs in its place ("Cửa sổ" beside "Cài đặt"), for the bar's pin to go, and for the window to
open in the middle of the screen and fold away on a click outside, as the old switcher did.

## Approaches

- **A. One window, tabs in its title row (picked).** One header, nothing twice.
- B. Two windows whose title rows link to each other. Smaller change, still two windows.

## The window

- Title row: grip, tabs **Cửa sổ · Quay video · Cài đặt**, then Freeze, Cover, –, ✕.
  While recording, the Record tab shows the time.
- One size for every tab, so changing tabs never moves or resizes the window.
- Opens centred, on the pointer's screen; on the primary screen while HDMI is on, so viewers
  do not see window names.
- A click outside, Esc or – folds it into the bar, on every tab. The app's own menus and
  folder picker are not "outside". ✕ hides the app to the tray.
- Cửa sổ: search box with "Chiếu ra: HDMI Meet" beside it, hint line, scrolling list, footer.
  With two windows on stage, the hint line ends with the split choices; while Meet is on, it
  has the button that sends the Meet window to the back.
- Quay video: the same, with Mic and Chain beside the search box; Pause and Stop on the
  status line while recording.
- Cài đặt: side list Chung, Riêng tư, Phím tắt, Hiển thị; language and Exit at the bottom.
  The old "Trình chiếu" page is gone: everything on it is on the Cửa sổ tab.

## The bar

- The small form of the app: shows what is on stage; its name opens the window, the gear
  opens it on Cài đặt.
- Always on top; the pin and its tray menu item are gone. `pill_pinned` in an old config is
  still read and ignored.
- Out of sight while the window is open, except while its opacity slider is dragged: then it
  shows the value at its own place.

## Opening and closing the app

- Starting it, starting it again, or its tray icon opens the window on Cửa sổ. Started with
  Windows, it shows only the bar.
- Folding always ends in the bar, also when the window was opened from the tray.

## Dialogs

The Meet-close question still appears alone over the Meet window. Other questions show in the
window itself; it does not fold while one is open.
