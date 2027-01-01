# gpui_platform_macos, ours

The app builds its macOS `Application` on it (`src/shell/launch.rs`). It must be the only copy in the
graph: the crate registers its Objective-C classes (`GPUIApplication`, `GPUIApplicationDelegate`, ...) as
the binary loads, and a second copy would register each name twice, which panics before `main`.

The crate is a member of the app's workspace, but its code builds only for macOS, so the Linux gates
compile it empty and none of its tests is a gate.

Published sources and the Apache-2.0 license retained.

## Changes

- **Korean input's first key.** On the first key after the input source changes, Apple's Korean input
  method commits the key's bare jamo (`insertText:`) and composes the next keys into it by reading it back.
  A field that reports no selection (the web view's page) cannot give it back, so 한글 typed as ㅎㅏㄴ글.
  `interpret_key` replaces the key handler's two `handleEvent:` calls: for a key whose character is one
  compatibility jamo, not a repeat, with no Control, Option, Command or Function, an Apple Korean input
  source (`com.apple.inputmethod.Korean.*`) and a field with nothing marked and no selection, `insertText:`
  holds that jamo back while the event is read; if it was the reading's only answer, the event is read again
  and the input method starts the syllable as marked text (the held jamo is put down only if the second
  reading answers nothing). Any other answer to the first reading puts the held jamo down first. Traced on
  macOS 27 with Apple Korean 2-Set; winit#4744 reads the key again for the same report (Apple FB17460926).
  Files: `src/window.rs`.
  Tests: none, it needs a logged-in Mac with Apple's Korean input method.
- **A key held with ⌘ is the window's while text is composed.** The published crate gives every key to the
  input method first while the field has marked text. One that answers that it took the key ends its
  composition and the command is lost, so the first ⌘W after a Korean word did nothing and the second closed
  the tab (winit#4906 reports it of macOS 27.2 with 2-Set Korean). `handle_key_event` ends the composition as
  it stands before such a key is read (`end_composition`, which a press of the mouse did already), so the text
  stays and the key goes to the window's bindings, and to the input method only once nothing took it. An input
  method that moves about its own candidates by ⌘ and an arrow no longer does.
  Files: `src/window.rs`.
  Tests: none, it needs a logged-in Mac with an input method.
- **An idle display link pauses on macOS 13 and older.** The published crate pauses the `CADisplayLink` it
  uses from macOS 14 on, and leaves the `CVDisplayLink` of an older one ticking for as long as the window is
  shown, which wakes the main thread at the display's refresh rate for a still screen. The app runs from
  macOS 11, so `WindowFrameSource` keeps what GPUI asked of it (`Demand`), the window pauses it after a frame
  nothing asked to follow (`settle_display_link`), and `frame_waker` starts it again.
  Files: `src/display_link.rs`, `src/window.rs`.
  Tests: none, it needs a window on a Mac older than macOS 14.
- **Bounds observers hear the end of full screen.** `window_did_exit_full_screen` calls the window's
  `moved` callback once the animation has ended and the frame is final, so the app keeps the frame the
  window came back to and not one it passed through.
  Files: `src/window.rs`.
  Tests: none, it needs a window on a Mac's screen.
- **A cancelled scroll says so.** AppKit ends a gesture the system takes over with
  `NSEventPhaseCancelled`, which the published crate reports as one more move, so the window's scroll
  gesture (`vendor/gpui` README, The window owns each scroll gesture) would never end.
  Files: `src/events.rs`.
  Tests: none, only AppKit makes the event.
- **The menu the OS lists windows in is marked, not named.** The window list goes to the menu whose
  `windows` is set (`vendor/gpui` README, the entry of the same name), where the published crate looks for
  one called "Window".
  Files: `src/platform.rs`.
  Tests: `src/shell/keys.rs`: `the_window_menu_lists_the_windows_in_every_language`.
- **It builds with the app's Rust.** Three reads of a screen's or a view's frame say
  `map_or_else(Default::default, ..)` where the published crate calls `Option::map_or_default`, which the Rust
  that `rust-toolchain.toml` names does not have (`vendor/gpui-macros` is kept for the same reason and says
  when it goes).
  Files: `src/window.rs`.
  Tests: none, nothing of the app builds on a Mac without it.
- **A key that waited is pressed again.** While `Window::hold_keyboard` (gpui's README) keeps what is typed,
  the crate answers AppKit that the window took each key, or the menus would act on it at once, and
  `keep_key` keeps the `NSEvent` itself. At the key's turn `press_kept_key` handles that event from its start:
  whether the input method reads a key first turns on the field that has the focus, which is known only then,
  and so a dead key, a Korean syllable and a key equivalent do what they would have done had they been pressed
  at that moment. A key equivalent nothing took goes on to `NSApplication sendEvent:`, whose question to the
  window's own views is answered no (`passes_key_equivalent_on`), so the menus and the system get it. An input
  method serves only the key window: where the window went to the back meanwhile a key writes its character.
  A key an embedded view had first is dispatched at once.
  Files: `src/window.rs`.
  Tests: `crates/host/src/runtime/seat/entity_tests/keyboard.rs`:
  `a_key_pressed_again_by_its_platform_is_read_where_the_answer_puts_the_focus`, for what the window does; what
  AppKit does needs a logged-in Mac.
- **A frame takes its turn on the main queue.** From macOS 14 on the published crate draws inside the callback of
  the view's `CADisplayLink`. AppKit goes from one tick to the next with no turn of the main queue between them, and
  that queue runs every task of the app: on macOS 26, while a film played, the screens answered no press and took
  nothing in for up to 40 seconds. `display_link_ticked` asks for a frame and `display_link_frame` draws it as the
  queue comes to it, which is how a `CVDisplayLink` of an older system has it drawn.
  Files: `src/window.rs`.
  Tests: none, the order AppKit calls in needs a window on a Mac's screen.
- **A frame of a part shows that part.** `PlatformWindow::draw_changed` goes to `MetalRenderer::draw_changed`
  (`vendor/gpui-apple` README, Only what changed of a window is rendered) in the frame the view link gave, as
  `draw` does, and a window that comes to be hidden or seen again has the renderer forget what it showed.
  Files: `src/window.rs`.
  Tests: none, it needs a logged-in Mac.
- **Reduce motion and Increase contrast are heard.** Both are read from `NSWorkspace` when they are asked for,
  and its notice that a display option under Accessibility changed is handed on.
  Files: `src/platform.rs`, `Cargo.toml`.
  Tests: none, it needs a person's Mac settings.
- **A copied picture no view draws is handed on as a PNG.** An image AppKit puts on the pasteboard is there as a
  TIFF alone (`NSImage`'s `writeObjects:`, and so Safari's Copy Image), and the published crate hands the TIFF on,
  which rooms, pages, letters and canvases can't show. A PNG, JPEG, GIF, WebP or SVG goes on in the bytes it was
  copied as; of a picture in any other format AppKit reads, `as_png` makes a PNG, off the main thread for the paste,
  since one of 36 megapixels takes two seconds. The iPhone has the same rule (`vendor/gpui-ios`, `copied_picture`).
  Files: `src/pasteboard.rs`, `src/platform.rs`, `Cargo.toml`.
  Tests: `vendor/gpui-macos/src/pasteboard.rs`: `a_picture_offered_as_a_tiff_alone_is_handed_on_as_a_png`, on a Mac.
