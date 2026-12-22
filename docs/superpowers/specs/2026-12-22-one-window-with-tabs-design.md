# One window with tabs (approach A)

Replaces the "bar unfolds in place" version of the same day. Later that day the user also asked
for the small floating bar to go: this note describes the app without it.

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
  Freeze and Cover are icons; hovering names them. "Tiếp tục" (after an automatic cover) and
  "Mở lại" (the shown window was minimized) keep their words and appear only when needed.
  While recording, the Record tab shows the time.
- One size for every tab, so changing tabs never moves or resizes the window.
- Opens centred, on the pointer's screen; on the primary screen while HDMI is on, so viewers
  do not see window names.
- A click outside, Esc or – puts it away on every tab: nothing stays on screen, only the
  taskbar button. The app's own menus and folder picker are not "outside". ✕ hides the app to
  the tray, taskbar button included.
- Picking a window to present leaves it open, so HDMI, Meet or another pick is one click away.
  The picked window comes to the front of the other apps, under this one, without the keyboard.
- Cửa sổ: search box with "Chiếu ra: HDMI Meet" beside it, hint line, scrolling list, footer.
  The icons of a row (hide, pin, split) always show, brighter on the row under the pointer.
  With two windows on stage, the hint line ends with the split choices; while Meet is on, it
  has the button that sends the Meet window to the back.
- Quay video: the same, with Mic and Chain beside the search box; Pause and Stop on the
  status line while recording.
- Cài đặt: side list Chung, Riêng tư, Phím tắt, Hiển thị; language and Exit at the bottom.
  The old "Trình chiếu" page is gone: everything on it is on the Cửa sổ tab.

## Opening and closing the app

- Starting it, starting it again, its taskbar button, its tray icon or the shortcut opens the
  window on Cửa sổ, centred. Started with Windows, only the tray icon shows.
- The taskbar button or tray icon of the open window puts it away. Windows first reports that
  click as one outside the window, so the click that arrives within half a second of it does
  not open the window again.

## Without the bar

- Nothing on screen says that a recording runs or that the picture was covered
  automatically; the tray icon's tooltip and the window do.
- The bar's live picture, opacity and saved place are gone. `pill_position`, `pill_pinned` and
  `pill_opacity` in an old config are ignored.

## Dialogs

The Meet-close question still appears alone over the Meet window. Other questions show in the
window itself; it does not fold while one is open.
