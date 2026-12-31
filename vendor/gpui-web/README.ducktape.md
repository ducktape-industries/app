# gpui_platform_web, ours

The browser app builds its `Application` on it (`crates/web-shell/src/page.rs`). The crate is outside the
app's workspace, so its own tests do not run in the app's gates.

Published sources and the Apache-2.0 license retained.

## Changes

- **An emoji without colours of its own uses the text colour.** The request for emoji presentation selects
  the browser font, not the atlas. When shaping a glyph for that font, we ask Canvas to draw it in black.
  If all the ink is black, we ask for white too: a font that always supplies black still has its own ink.
  The answer stays with the measurements. A glyph that follows the brush goes to gpui as a mask, not a
  white picture. The atlas requested at paint determines the pixel format, even at a different scale.
  Files: `src/run_replacements.rs`, `src/glyph_cache.rs`, `src/text_system.rs`, `src/canvas_text.rs`.
  Tests: `crates/web-shell/src/page.rs`: `only_emoji_with_their_own_ink_go_to_the_color_atlas`.
- **Files dropped on the page reach gpui.** A browser gives a dropped file as a `File` object and never as a
  path, so the published crate drops the event. Here a drop holds each `File` under a path of its own,
  delivers those paths as gpui's `ExternalPaths`, and gives a file up to the first `take_dropped_file` that
  names its path; the next drop lets go of what the last one still holds. The paths are known only at the
  drop, so a drag that entered without them leaves and enters again with them just before it lands.
  Files: `src/events.rs`, `src/gpui_platform_web.rs`.
  Tests: none, a page's events need a canvas on a graphics device, which the gates' headless Chrome has not.
- **A paste key brings what the clipboard holds, files too.** Only the browser's `paste` event gives the
  page the files. The published crate asks the person for a clipboard read instead. Here the window
  starts the read at key down and `src/paste.rs` answers it with that event, keeping files under paths
  as for a drop. Releasing the key, another press or leaving the window cancels an unanswered read;
  it cannot take the next paste. A menu paste with an image goes only to the field that had focus
  when the paste began. Windows line endings become single line breaks.
  Files: `src/paste.rs`, `src/events.rs`, `src/a11y.rs`, `src/platform.rs`, `src/window.rs`,
  `src/gpui_platform_web.rs`.
  Tests: `crates/web-shell/src/page.rs`: `a_read_a_paste_key_caused_waits_for_what_the_key_brings`.
- **The page draws on after its graphics are lost.** A browser takes them from every page when its graphics process
  ends, as a driver's update or a sleep makes it. The published crate stops drawing then, for good. Here the window
  opens a device anew on the same canvas, as a native one does, and draws all of itself: a WebGPU device as soon as the
  lost one says so, a WebGL context once the browser gives it back, which it does by itself and only to a page that
  prevented the loss's default. Chrome refuses either after several losses in a short time. WebGPU's refusal is told as
  no graphics at the start is; of WebGL's Chrome tells the person itself, above the page.
  Files: `src/events.rs`, `src/platform.rs`, `src/window.rs`.
  Tests: none, a gate's Chrome has no graphics to lose. By hand: `Browser.crashGpuProcess` of the DevTools protocol.
- **The page says itself why it cannot draw.** `WebPlatform::on_graphics_unavailable`, given before the app
  runs, is told the error when no graphics device opens, at the start or after a loss, in place of the published note
  over the page: the app shows its own, in the person's language.
  Files: `src/platform.rs`.
  Tests: none, a page of the gates has no run of the platform.
- **One press of a key is one key to the app.** A browser may tell of a press twice, and the published crate hands
  both on. A one-line field tells of Enter and lets it by, so the browser went on to write a line break in the hidden
  field, which `beforeinput` brings as the Enter of a soft keyboard: Enter on a row of a list chose it and pressed
  what came next too. The line break is now kept from the browser for each Enter the app was told of
  (`is_written_as_a_line`). And a Mac's Chrome tells of a key that ends a composition, an arrow or Enter after a
  Korean syllable, once as the input method's and once more as its own. The first is now the input method's alone
  (`InputMethodKeys`), as it was wherever the browser names it `Process`. A letter that starts a composition was
  written by the app too where it is a Latin one, as Japanese is typed. A key held with ⌘ comes there as the input
  method's and mostly no second time, and while the composition is open, when a view's field leaves keys alone: ⌘⌫ or
  ⌘← right after a syllable did nothing. The app is now told of such a key once, as the composition ends. A paste's is
  told of as it comes, since the paste follows it at once. A soft keyboard's Enter comes by `beforeinput` alone, as
  before.
  Files: `src/events.rs`, `src/input_method.rs`, `src/window.rs`, `src/gpui_platform_web.rs`.
  Tests: `crates/web-shell/src/page.rs`: `one_press_of_enter_is_one_enter_to_the_app` and
  `a_press_in_a_composition_is_told_to_the_app_once`, of what each event is. That the page's listeners go by it is
  seen by hand, as for the drop above.
- **On a Mac the page's shortcut key is Command.** gpui-base and gpui-component choose most of their keys as
  they are built, and a page's build chooses Control's, so ⌘C, ⌘A or ⌘Z in a field of the published crate
  does nothing. Here the page of a Mac or an iPad hands Command over as Control and Control as Command, in
  keys and in presses, and a Mac's page answers `platform_info` as Linux, so that the few keys chosen as the
  page runs are Control's too. It goes once both crates choose every key from `platform_info`.
  Files: `src/events.rs`, `src/platform.rs`.
  Tests: `a_macs_page_takes_command_for_control_and_binds_as_linux`.
- **A touch says how long it waited.** A page that was busy is handed late what a finger did meanwhile, and
  gpui took the time of handing it on for the time of the touch. Each touch now says how long ago the browser
  took it (`TouchEvent::waited`, from the event's `timeStamp`), so a finger that was held is told from one that
  tapped. What gpui makes of it is in `vendor/gpui/README.ducktape.md`.
  Files: `src/events.rs`.
  Tests: none, it reads a browser's clock.
- **Shift turns a mouse's wheel sideways.** A browser turns it only for content the browser scrolls. The page
  hears a wheel that goes up and down with Shift held, and the published crate scrolls up and down by it, so a
  mouse with one wheel moves nothing sideways. `wheel_delta` turns it, as gpui does on Linux and Windows, and
  leaves a Mac's as it came: its system has turned a mouse's by then and not a trackpad's. It reads the wheel's
  unit before its amount, since Firefox answers in pixels once an amount was read.
  Files: `src/events.rs`, `src/gpui_platform_web.rs`.
  Tests: `crates/web-shell/src/page.rs`:
  `shift_turns_a_mouses_wheel_sideways_and_a_mac_has_turned_it_already`.
- **A key that waits is kept from the browser, but not what it writes.** While `Window::hold_keyboard`
  (gpui's README) keeps what is typed, the page prevents each key's own effect as for one the app took, so a
  browser shortcut pressed in the wait does nothing. A key whose text the browser itself writes afterwards, a
  paste's, a dead key's or a character that is no ASCII, is left to it, and that text waits behind the key.
  An input method's key is none of the app's, and its text waits by itself. Any other key writes at its turn by the
  rule a key pressed now does (`keystroke_inserts_text`, asked by `keep_key`).
  Files: `src/events.rs`, `src/window.rs`.
  Tests: none, as for the drop above.
- **A frame of a part shows that part.** `PlatformWindow::draw_changed` goes to `WgpuRenderer::draw_changed`
  (`vendor/gpui-wgpu` README, Only what changed of a window is rendered).
  A canvas that is about to take another size is drawn whole.
  Files: `src/window.rs`.
  Tests: none, it needs a screen.
- **The browser's wish for less motion or more contrast is heard.** Both are media queries,
  `prefers-reduced-motion: reduce` and `prefers-contrast: more`, read when they are asked for and listened to.
  Files: `src/platform.rs`.
  Tests: none, it needs a browser.
- **The browser's own text size is heard.** A browser says it in no query, so a hidden element one `em` wide
  is measured, and watched for the person setting another. The page's zoom is apart from it, in the pixel ratio.
  Files: `src/text_scale.rs`, `src/gpui_platform_web.rs`, `src/platform.rs`.
  Tests: none, it needs a browser.
- **No keyboard comes up for a text that is only read.** The published crate opens a phone's keyboard for whatever
  field has the focus. For one that says it is only read (`TextInputConfiguration::read_only`) it stays down, and
  goes down where the focus comes straight from a field that is written in, which no focus gained or lost tells.
  Files: `src/window.rs`, `src/events.rs`.
  Tests: none, it needs a browser's keyboard.
- **The window is on the page for a screen reader.** A browser's reader reads the page and nothing a canvas shows, and
  the published crate leaves out the accessibility tree gpui builds for the systems' readers. Here `a11y_init` and
  `a11y_tree_update` hand it to `ducktape-a11y-web` (`crates/a11y-web/README.md`), which keeps it as elements over the
  canvas. The canvas's listeners hear those elements as well, since a pointer that comes down on one is the canvas's,
  and a `touchend` on either is prevented, since a reader's press on an iPhone sends a click after it.
  `WebPlatform::screen_reader` turns it on, for a browser never says that a reader is there, and names the hidden
  field while it is off. That field gets its words again whenever the adapter says that others are typed in, and not
  after a key or a pointer alone. It is one of two elements that take turns, since a browser tells its reader only of a
  focus that goes to another element. The adapter is handed the way to open a keyboard only where the screen is touched,
  and there a reader's press on a field opens it at once. Elsewhere the press waits for gpui's focus. The crate is no
  longer one to publish, since it names one of ours by its path. The wiring here has no test, as the drop above has
  none.
  Files: `Cargo.toml`, `src/a11y.rs`, `src/events.rs`, `src/gpui_platform_web.rs`, `src/ime_mirror.rs`,
  `src/platform.rs`, `src/window.rs`.
  Tests: `crates/a11y-web/src/dom/tests.rs`, `a_press_is_the_readers_or_the_canvass_and_never_both`,
  `the_focus_of_the_page_is_gpuis`, `the_focus_goes_to_another_element_for_each_field_typed_in`,
  `a_field_come_to_never_holds_the_words_of_the_one_before`.
- **What the browser leaves in sight draws the views that go by it.** The published crate says of each sample
  whether anything changed, and gpui then draws the whole window, as each time a phone's keyboard comes up. Here
  `prepare_frame` samples and says nothing: gpui compares what each view was answered (`vendor/gpui` README, What a view
  asks the window as it draws).
  Files: `src/viewport.rs`, `src/window.rs`.
  Tests: `crates/host/src/render/tests/gpui_reuse.rs`:
  `what_covers_the_window_draws_the_views_that_go_by_it_and_told_again_none`.
- **A phone's keyboard is an inset of the window.** A browser lays the keyboard over the page and tells of it by the
  visual viewport alone, which the published crate hands on without saying what covers the rest. gpui names the
  keyboard's part of a window apart (`WindowInsets::ime`), and an app that lays itself out by the insets, as ours does
  on an iPhone, drew its message box behind the keyboard in a browser. Here `ime` is what of the canvas lies below the
  part in sight (`keyboard_over`), and nothing while the page is zoomed, when the visual viewport says nothing of a
  keyboard.
  Files: `src/viewport.rs`, `src/gpui_platform_web.rs`.
  Tests: `crates/web-shell/src/page.rs`:
  `a_keyboard_over_the_page_takes_its_height_from_it_and_a_zoom_takes_none`.
- **Backspace at the start of a line reaches the app on a phone.** Where a keyboard is drawn on the screen, the
  published crate leaves Backspace and Delete to the browser, which edits the hidden field and brings what it erased
  by `beforeinput`. With nothing before the caret it erases nothing and brings nothing, so the app never heard of the
  key: on a page an empty line could not be taken away, nor two paragraphs made one, nor a bullet dropped. Such a key
  (`has_nothing_to_erase`) is now told to the app, as a real keyboard's is.
  Files: `src/events.rs`, `src/ime_mirror.rs`, `src/gpui_platform_web.rs`.
  Tests: `crates/web-shell/src/page.rs`: `a_key_that_erases_nothing_of_the_field_is_the_apps`, of which keys those
  are. That the page's listeners go by it is seen by hand, as for the drop above.
- **The browser's answer to a copy is heard, and a picture is copied.** The published crate drops what
  `clipboard.writeText` answers and writes nothing for an item without text. `write_to_clipboard_async` waits for the
  answer, and `write_to_clipboard` goes through it and logs a refusal. A PNG is the one picture every browser takes,
  so an SVG is handed over as the PNG `vendor/gpui` puts beside it, and any other is drawn into one by the browser
  itself, handed over as one still to come: the browser has to be asked while the press that copies is still under way.
  Files: `Cargo.toml`, `Cargo.toml.orig`, `src/platform.rs`.
  Tests: `crates/web-shell/src/page.rs`: `a_copy_is_answered_as_the_browser_answered_it`.
- **A timer never fires early.** A browser counts a timeout in whole milliseconds, and the published crate cuts
  what is left of one, so a wait of 999.9 ms could be over after 999: whoever looked then whether its moment had
  come found that it had not. `timeout_millis` rounds up.
  Files: `src/dispatcher.rs`, `src/gpui_platform_web.rs`.
  Tests: `crates/web-shell/src/page.rs`: `a_wait_is_asked_of_the_browser_in_whole_milliseconds_and_never_cut`.
