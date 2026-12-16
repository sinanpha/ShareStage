# One window: the floating bar expands into the settings

**Status:** approved by the user ("Duyệt, làm đi"), 2026-12-16.

## Intent

The floating bar and the Control Center were two windows. The user wants them
to behave like one app window: the bar is the window's compact form, the gear
expands it into the full settings view, and closing or hiding it sends it to
the tray while the app keeps running.

## Behavior

- **Compact form:** the floating bar, unchanged except for the app logo at its
  start (the logo used to sit in the Control Center title bar).
- **Expanded form:** the Control Center, whose header is now the bar's own
  control row (same buttons, same order) followed by a **✕** button. The old
  title bar (logo, title, minimize, maximize, close) is gone.
- **⚙** switches between the forms. Expanding opens the window where the bar
  was, pushed back inside the work area if it would spill over. Collapsing
  puts the bar where the window's header was.
- **—** and **✕** hide the window to the tray. The tray icon (left click, or
  the menu's show/hide item) brings back the form that was last shown.
- The expanded window has no taskbar button (tray only), cannot be maximized,
  and can be resized (size is kept by the window). Empty header space and the
  logo drag it.
- **📌** keeps whichever form is shown on top of other windows.
- While a setting is being applied (busy), **—** still works.

## Approaches

1. **Swap two windows (chosen).** The bar and the Control Center stay
   separate HWNDs, but only one is ever shown; expanding and collapsing move
   one to where the other was. The bar keeps its no-focus behavior (clicking
   Freeze does not take focus from the presented app); the expanded window
   keeps keyboard input for text fields and shortcut recording.
2. One HWND that changes style between forms: toggling no-activate, topmost
   and frame styles at run time is fragile and loses the bar's no-focus
   clicks.
3. Two windows docked together on screen: visible seam and double shadows.

## Also fixed

The curtain message box kept the English default after switching the UI to
Vietnamese, and saving it stored the English text. The default in either
language is now stored as the default, and the box follows the language.
