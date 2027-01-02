# ducktape-web

Web pages in a gpui window through CEF off-screen rendering: a `Page` is one browser, drawn as a
gpui view, that shows an address, tells its owner where it is (`PageState`, as a gpui event) and
takes back, forward, reload, stop, find and zoom. Nothing here knows of views or the wire.

## Shape

- Subprocesses are the app's own binary: `child` is the first thing in `main`, before anything of
  the app starts.
- CEF starts on the first page, not at app start: the page asks for it, and `engine/` brings it up
  on the loop that turns it. A page opened before then is blank until its browser is made, and one
  CEF refuses to start for is told as a load that failed. On Linux it runs in Chromium's sandbox
  where this system lets a process make namespaces of its own, which needs no root, or where a
  root-owned setuid `chrome-sandbox` sits beside the binary (releases ship none); `src/confined.rs`
  asks before CEF starts, since Chromium ends the app when told to confine and it cannot, or when
  told to as root. Where neither works, and for root, a page runs with the person's own rights, and its owner says so beside it until
  they have read it (`owes_unconfined`, `read_unconfined`). Where an X display exists (`DISPLAY`, XWayland on a Wayland desktop) Chromium
  runs on X11 Ozone, whose clipboard is the desktop's: a windowless browser on Wayland Ozone
  never gets the input serial a Wayland selection needs. macOS: CEF's framework sits beside the binary (`build.rs` links it there) or in
  the bundle's `Frameworks/` beside its helper apps, the app loads it before any CEF call
  (`mac.rs`), and each child enters its seatbelt sandbox first. CEF's signal handlers are off: a
  SIGTERM is the app's to handle.
- The message loop is Chromium's own, never CEF's external pump: `on_schedule_message_pump_work`
  is not told of a delayed task found while CEF works, nor of work left when its 10 ms slice ends,
  so a host of that pump must turn it on a clock or a page stalls (CEF's own client turns it 30
  times a second). `engine/` turns it on what Chromium waits for, so a page at rest
  turns it only when a timer of Chromium's own is due.
  - Linux (`engine/linux.rs`): Chromium's pump is a source on glib's default context. One gpui
    foreground task runs `do_message_loop_work`, which turns that context until it is idle; a
    thread then waits on the context's descriptors, until the time its next source is due, and
    wakes the task. Every ask made from another thread shows on one of those descriptors.
  - macOS (`engine/macos.rs`): Chromium's pump is sources, a timer and observers on the main run
    loop. The first two work while CEF's loop is on the stack. The observers count that loop's
    passes from the moment CEF starts, and the end of a pass they did not see begin ends the
    process, the app with it. A view opens its page inside a pass that is over right after, so CEF
    never starts in the page's own call: a source of the run loop's own starts it and calls
    `run_message_loop`, and that pass lasts to the end of the process, serving the app's own events
    and gpui's queue too. The source is of the default mode alone: a held menu or a dragged window
    runs the loop in a mode of its own, which a loop entered inside it would never let end. Nor is
    it a block of the main queue, which serves gpui nothing from inside one of its own blocks.
    `tests/live.rs` runs its pages there: the first is opened from a block of the main queue, where
    gpui draws, and every case runs inside AppKit's loop, woken through gpui's queue and ended as
    gpui's quit ends the app.
- A page's callbacks run on gpui's thread, CEF's UI thread, in that work: they leave what they
  heard in its `page::Shared` and `tell`, and one gpui task then hands each page its frame, its
  state and its browser, outside CEF. Callbacks that belong to no page come on other threads of
  CEF's: an artifact's requests at its fence (`Gate`, `Fence`), the answers to `duck://`
  addresses (`scheme.rs`) and the launch of the GPU helper. Those hold no page, and the launch
  posts a task to CEF's UI thread, which is where the pages are reached.
- CEF settles how a page hands over its frames as the page is shown: as shared textures (an
  IOSurface, a dmabuf) where gpui's renderer takes them and Chromium has a GPU, as pixels
  otherwise. Chromium draws in a GPU helper process and starts another when one ends, after three
  deaths close together with less of the GPU and at last with none. A page shown before that goes on
  asking the last helper for textures, each ask ends it, and three such deaths end the process
  Chromium runs in, the app (`GPU process isn't usable`). So as a helper starts, each page on
  screen is hidden and shown again (`gpu_helper_started`) and CEF settles it anew.
- A page's accessibility tree is Chromium's (`a11y.rs`): its browser is asked for it from the first
  frame of a read window that holds the page to the last (`InFrame`), whatever the reason a later one
  holds it no more: nothing reads the window, the page's row is scrolled out, its owner shows its own
  words for a 404. What was asked and what came of it end with the browser asked, so a new browser is
  asked for its own. Chromium forgets that CEF asked each time a page comes in sight, a start of the
  GPU helper included, so the page then asks anew (`asks_again`). While the newest frame of a window
  holds the page and none of the tree asked for, the page owes it (`tree_owed`), and who reads that
  window waits for it.
- GPUI gives a page keyboard focus on a press or keyboard traversal. CEF can focus its widget
  only while the page holds the keys. Loading a page does not give it the keys, and a Tab
  leaving the page moves focus only if the person has not moved it elsewhere.
- Which window a page is in is its owner's to say, as its pane is popped out and back
  (`Page::set_window`): the keys, whether the window shows, the menu and a popup go by it, and wait
  while the pane is between two (`settled_in`). What the page tells its owner goes by no window
  (`settled`).
- Every page loads only what `loadable` allows, its own navigations included. A web page's popup
  (`window.open` with window features, on a press or key) is a browser of its own in a pane over
  the page, in its profile, its `window.opener` kept, until it closes itself or Close is
  pressed: a site's sign-in popup hands its answer back to the page. What the popup leaves for
  is told to the owner as the page's own. Any other new window opens in the page that asked for
  it, the popup's own in the popup.
- What a page wishes to use (camera, microphone, screen, notifications and the rest)
  its owner puts to the person (`AsksThePerson`), one at a time: the page draws no question
  itself, since whoever placed the page can draw over it. The ask is withdrawn as the page takes
  it back, goes to another document or closes. Whom a yes is for depends on what the page shows
  (`Yeses` in `asks.rs`). A site's is kept in the profile's `site-permissions.json`, one set for
  every page of the profile. A network's document has it for itself alone, from its load until the
  next one, and it is written nowhere: Chromium takes all documents of a network for one site,
  whoever put each there, so a yes kept for that site would be every file's. The document is known
  and named to the person by the address it was loaded from, since a page can give itself another
  (`history.pushState`). For the same reason a document that another one frames is served with a
  sandbox (`framed_policy` in `crates/artifact-fence`): it has an origin of its own, reads and scripts
  nothing of the page around it, and gets nothing that page was allowed unless that page hands it on
  (`allow` on the frame). A screen share is asked each
  time, whatever was said to the last one, and so is what CEF has no name for. Any other no holds
  in that page until it is closed, so it can't go on asking. Chromium remembers none. It
  hears a no as a dismissal, since it would keep a denial for good. It also counts how often a
  site's prompts end without a yes, and past a few refuses that site for a week and tells nobody:
  that count is taken back as a prompt ends and as a page loads, in a task of its own, since
  Chromium counts only after it told of the end (`takes_back_what_chromium_counted`).
- Where this computer is, is put to nobody: a page that asks hears a no at once, since a yes
  would give it nothing (`LOCATION_THE_APP_CANNOT_GIVE` in `asks.rs`). macOS gives an app its
  place only where the bundle says why it wants it and is signed to ask, and ours does neither; on
  Linux Chromium asks Google's location service, which wants a key we have none of.
- A web page's download (never an artifact's) saves to `~/Downloads` (`downloads.rs`), its
  progress drawn over the page's foot, and the file is shown in the file manager (Finder) once
  saved.
- Files dragged in from the system go to the page as CEF's drag target (a site's upload by
  drop); the page's icon is downloaded through CEF and handed on as PNG in `PageState`; a page
  asking for fullscreen (a video's) fills only the area it is drawn in, never the app window, until
  the page leaves it or Escape is pressed: window fullscreen is the app's alone.
- What it draws itself (the download line, a popup's frame, a refusal) is said in
  the app's language (`ducktape-locale`) and drawn in the kit theme's colours.
- A `duck://` address is answered by what the app hands `serve` (`scheme.rs`), never by the web.
- `shutdown` after gpui returns: browsers closed, CEF turned until each has, then CEF. On macOS
  AppKit ends the process inside gpui's run, so nothing is left to shut down.

Feature `native` (a phone, which has no CEF) draws the same `Page` with the phone's own web view
instead (`native.rs`); the phone's views do not find or zoom yet. Without either feature
the crate is empty (`Cargo.toml` says why).
