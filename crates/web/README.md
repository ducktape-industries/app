# ducktape-web

Web pages in a gpui window through CEF off-screen rendering: a `Page` is one browser, drawn as a
gpui view, that shows an address, tells its owner where it is (`PageState`, as a gpui event) and
takes back, forward, reload, stop, find, zoom and print. Nothing here knows of views or the wire.

## Shape

- Subprocesses are the app's own binary: `child` is the first thing in `main`, before anything of
  the app starts.
- CEF starts on the first page, not at app start. On Linux it runs in its setuid sandbox when
  `chrome-sandbox` beside the binary is root's and setuid, and without one otherwise: releases
  ship no helper. Where an X display exists (`DISPLAY`, XWayland on a Wayland desktop) Chromium
  runs on X11 Ozone, whose clipboard is the desktop's: a windowless browser on Wayland Ozone
  never gets the input serial a Wayland selection needs. macOS: CEF's framework sits beside the binary (`build.rs` links it there) or in
  the bundle's `Frameworks/` beside its helper apps, the app loads it before any CEF call
  (`mac.rs`), and each child enters its seatbelt sandbox first. CEF's signal handlers are off: a
  SIGTERM is the app's to handle.
- The message loop is CEF's external pump: `on_schedule_message_pump_work` (any CEF thread) sends
  its delay down a channel; one gpui foreground task runs `do_message_loop_work` on the main
  thread once that delay falls due and sleeps otherwise, so every CEF callback runs on gpui's
  thread. Callbacks only write into a page's `page::Shared`; the pump hands the page its frame,
  its state and its browser after the work returns.
- GPUI gives a page keyboard focus on a press or keyboard traversal. CEF can focus its widget
  only while the page holds the keys. Loading a page does not give it the keys, and a Tab
  leaving the page moves focus only if the person has not moved it elsewhere.
- Every page loads only what `loadable` allows, its own navigations included. A web page's popup
  (`window.open` with window features, on a press or key) is a browser of its own in a pane over
  the page, in its profile, its `window.opener` kept, until it closes itself or Close is
  pressed: a site's sign-in popup hands its answer back to the page. What the popup leaves for
  and the new windows pressed in it are the page's: told to the owner as the page's own, or a
  new window opened in the popup when the owner takes none. Any other new window
  opens in its page, or goes to the owner as a `NewWindow` when the owner takes them and a
  press or key asked for it.
- What a page asks permission for (camera, microphone, screen, location, notifications and the
  rest) is asked of the person in a bar over the page, and their answer is kept for the site in
  the profile's `site-permissions.json` (`asks.rs`), one set for every page of the profile: a
  site asking again for what was answered hears the same answer, in any of its tabs. A screen
  share is never kept: it is asked each time.
- A web page's download (never an artifact's) saves to `~/Downloads` (`downloads.rs`), its
  progress drawn over the page's foot, and the file is shown in the file manager (Finder) once
  saved.
- Files dragged in from the system go to the page as CEF's drag target (a site's upload by
  drop); the page's icon is downloaded through CEF and handed on as PNG in `PageState`; a page
  asking for fullscreen (a video's) fills only the area it is drawn in, never the app window, until
  the page leaves it or Escape is pressed: window fullscreen is the app's alone.
- A `duck://` address is answered by what the app hands `serve` (`scheme.rs`), never by the web.
- `shutdown` after gpui returns: browsers closed, pumped until each has, then CEF.

Feature `native` (a phone, which has no CEF) draws the same `Page` with the phone's own web view
instead (`native.rs`); the phone's views do not find, zoom or print yet. Without either feature
the crate is empty (`Cargo.toml` says why).
