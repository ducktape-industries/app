# ducktape-gpui-ios

The phone builds its `Application` on it
(`crates/phone/src/os/ios/ffi.rs`: `Application::with_platform(Rc::new(IosPlatform::new()))`).

## How it differs from zed's crate

- `Cargo.toml`: a standalone manifest. Package `ducktape-gpui-ios`, library `ducktape_gpui_ios`.
  `gpui` and `gpui_apple` use the app's gpui-pre releases. Other workspace dependencies
  and lints are inlined.
  `crate-type = ["staticlib", "rlib"]`, every dependency under `cfg(target_os = "ios")`, as upstream.
  zed's `examples/ios` is left out (a package of its own that patched the fork by path).
- `src/ios/display.rs`: zed's `unsafe impl Send for IosDisplay {}` / `unsafe impl Sync for IosDisplay {}`
  are deleted. `IosDisplay` wraps a `Retained<UIScreen>`, a `MainThreadOnly` class, and nothing needs
  the bounds (every use is `Rc<dyn PlatformDisplay>` on the main thread).
- `src/gpui_ios.rs`, `src/ios.rs`, `src/ios/window.rs`, `src/ios/text_input.rs`: `keyboardType` and
  `isSecureTextEntry` answer the keyboard the phone last told the crate with
  `ios::set_keyboard(Keyboard { kind, secure })` (`KeyboardKind` -> `UIKeyboardType`; zed answers
  `Default` and not secure always), and a change while the keyboard is up reloads it. The core's
  `TextInputConfiguration` is read only for the fields published gpui has (autocorrect, autocapitalize,
  suggestions, input action). `inlinePredictionType` is `No` for every field: the keyboard's predictions
  stay in its suggestion bar and land only when tapped, never typed ahead into the field. The harness
  test asserts the default, the told keyboard, and that telling the same one again reloads nothing.
- `tests/text_input.rs`: it includes `src/ios/text_input.rs` by path, so it imports the crate's `Keyboard`
  and `KeyboardKind` at its root, where that file's `use crate::{Keyboard, KeyboardKind}` finds them.
- `src/ios/window.rs`, `src/ios/application.rs`: the display link is demand-driven. `IosWindow`
  implements `frame_waker` and `schedule_frame` (zed's has neither), `renderFrame:` pauses the link
  after a tick in which no window asked for another frame, and a window's next demand resumes it
  while the scene is in front. Zed's link ticks every window on every vsync while the app is in front:
  ~120 main-thread wakeups a second on a still screen in the simulator, 2 a second with this.
- `src/ios/application.rs`: the app delegate hands Rust the remote-notification device token and a
  background push's payload (`IosPlatform`'s hooks; the phone's push), which zed's has neither of.
- `src/gpui_ios.rs`, `src/ios.rs`, `src/ios/window.rs`, `src/ios/text_input.rs`, `Cargo.toml`:
  UIKit owns touch editing in the focused text field, as in its own text views; zed's text input view
  is a hidden 1x1 view that only takes keys. The view spans the Metal view, clear, and takes a touch
  only inside the focused field (`pointInside:withEvent:` against the field's box the app tells
  with `ios::set_text_frame`; gpui's `element_bounds` is the host's zero-size contract canvas); every other touch, and every touch UIKit does not recognise, goes on to the Metal
  view. It carries an editable `UITextInteraction`, so the selection, handles, loupe, edit menu and
  the keyboard's floating cursor are UIKit's. The caret is the field's own: gpui-base draws it in the
  frame that lays out the text, and `insertionPointColor` answers clear (iOS 17 and later) so UIKit's
  is not drawn over it. UIKit held its caret at the place it last asked for, and nothing tells it
  when the text moves later (the input delegate's notices restart the Korean keyboard), so its caret
  trailed the text whenever the field grew, moved or redrew after it asked. `canPerformAction:withSender:` answers
  `cut:`, `copy:`, `paste:`, `select:` and `selectAll:` as a native field does (no cut or copy of a
  secret, paste while the pasteboard holds text); `select:` and `selectAll:` set the selection here,
  and `cut:`, `copy:` and `paste:` reach the app through `ios::on_edit` as an `EditItem`, applied as
  the field's own action. The view may become first responder whenever the focused field takes
  text, and UIKit making it so (a tap in the field after the keyboard was put away) asks for the
  keyboard again. UIKit's text geometry is answered in a plain subview that `textInputView` returns,
  whose frame is the box the focused field's text is drawn in, scroll included, as the app tells it
  with `ios::set_text_frame` on every frame the field is focused, so the handles and loupe
  ride along when the field moves or its text scrolls. Every geometry answer (caret, first rect,
  selection rects, closest position) first has GPUI draw what changed, if anything did
  (`IosWindowState::draw_pending_frame`, `on_geometry_read`), so UIKit reads the text
  as the next frame shows it and never the layout from before a keyboard edit (an empty field's
  placeholder, the jamo a syllable replaced). The read shows no frame: UIKit may ask any number
  of times for one letter, a frame is always pending while anything on screen moves, and presenting
  takes one of the layer's three drawables and waits for the display once they are out. The demand
  stays for the display link's next tick, which presents what the read drew. `request_frame`
  clears the demand only when GPUI's callback runs, so a demand raised while a frame draws still
  comes. A move is never told to the input delegate:
  its selection and text notices reset the Korean keyboard, which composes in plain text with no
  marked range. The manifest adds objc2-ui-kit's `UITextInteraction` and `UIInteraction` features. The
  harness test asserts that no action is offered, no touch taken and no keyboard asked with no
  field, which actions a caret, a secret and an empty field offer, that a paste reaches
  `on_edit` once, and that each geometry read has GPUI draw before it reads the field.

- `src/ios/application.rs`: scene connection user activities and subsequent browsing-web
  activities deliver their webpage URL through the same `on_open_urls` callback as custom
  URL contexts. The phone shell owns validation and navigation. `Cargo.toml` enables
  Foundation's `NSUserActivity` bindings.

- `src/ios/platform.rs`: `write_to_clipboard` writes a lone image entry as the picture itself
  (`UIPasteboard setData:forPasteboardType:` with the format's type, the ones gpui's macOS
  pasteboard names), so a picture a view copies pastes in another app; zed's writes text only.

- `src/ios/text_input.rs`, `src/ios/window.rs`, `tests/text_input.rs`: the software keyboard's Return
  (`insertText:` of `"\n"`) and delete (`deleteBackward`) reach GPUI first as `enter` and
  `backspace` key presses (`IosWindowState::press`, a `KeyDown` and then its `KeyUp` through the
  window's input callback), as a hardware key does on the desktop platforms and as `Window::dispatch_keystroke`
  does: only when nothing handles the press is the text inserted or deleted as before. While a
  composition is marked, or no field takes text, they stay text edits. zed's crate sends no key
  events at all, so a field's key bindings and an app's interceptors (a claimed Enter, Backspace at
  a field's start) never saw them. A press runs in the same native-edit scope as a text edit, so
  what the field does with it in place is not echoed to the input delegate: the echo reset the
  Korean keyboard, which composes a syllable by `deleteBackward` and a fuller `insertText`. The
  test fixture's window answers no press.

The rest of `src/` and `tests/` is verbatim.

## `unsafe` in this crate

The crate has 30 `unsafe {}` blocks and no `unsafe impl`, none with a `// SAFETY:` comment, and zed's
`[lints]` neither deny `unsafe_code` nor ask for `clippy::undocumented_unsafe_blocks`. They are not
annotated here on purpose: the code is verbatim zed and is refreshed from zed on every bump. The
blocks were reviewed one by one on 2026-10-15 and found sound as used; a refresh that changes any
`unsafe` site re-does that review.

**The phone profile builds with `panic = "abort"`** (the app's `[profile.phone]`). objc2 0.6's
`define_class!` methods are `extern "C-unwind"`, and no ObjC entry point here has an unwind guard, so
a Rust panic reached from one would otherwise unwind into UIKit frames.

## What it needs from gpui core

The platform needs these core APIs: `App::{on_app_lifecycle, on_memory_warning}`,
`AppLifecyclePhase::Disconnected`, `Window::insets()`, `Window::{notify_text_input_changed,
notify_text_selection_changed}`, `PlatformInputHandler::{focus_id, query_accepts_focused_text_input,
selection_bounds_for_range}`, `PlatformWindow::on_geometry_read` (ours, `vendor/gpui-pre`), a public
`Window::last_input_was_touch`, and `focused_text_input: Option<FocusId>`.

## Build (Mac only)

The crate is a member of the app's workspace, but its code builds only for iOS, so the Linux gates
compile it empty. From the app's root on a Mac: `IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo build -p ducktape-gpui-ios
--target aarch64-apple-ios-sim`, or the phone itself (`phone/Makefile`). The harness test
(`tests/text_input.rs`) runs on a Mac: `cargo test -p
ducktape-gpui-ios --target aarch64-apple-ios-sim` with a simulator booted and
`CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn booted"`, since cargo would otherwise
run the simulator binary on macOS, where dyld refuses it ("DYLD_ROOT_PATH not set for simulator
program").

## On a bump

Refresh from zed's `crates/gpui_ios` at the new snapshot's zed rev (or a published crate, if one
appears), re-apply the changes above, and build the phone.
