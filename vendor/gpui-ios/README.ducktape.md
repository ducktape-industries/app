# gpui_platform_ios, ours

The phone builds its iOS `Application` on it (`crates/phone/src/os/ios/ffi.rs`). The crate is a member of
the app's workspace, but its code builds only for iOS, so the Linux gates compile it empty.

Published sources and the Apache-2.0 license retained.

`tests/text_input.rs` draws UIKit's text view in a simulator, with a stand-in for the window. It runs on a
Mac with a simulator booted, since cargo would otherwise run the simulator's binary on macOS, where dyld
refuses it:

```sh
CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn booted" \
  cargo test -p gpui_platform_ios --target aarch64-apple-ios-sim
```

It includes `src/ios/text_input.rs` by path, so it imports the crate's `Keyboard`, `KeyboardKind`,
`TextFrame` and `EditItem` at its own root, where that file's `use crate::` finds them.

The phone profile builds with `panic = "abort"`. objc2's `define_class!` methods are `extern "C-unwind"`
and no Objective-C entry point here has an unwind guard, so a panic reached from one would otherwise unwind
into UIKit's frames.

## Changes

- **The keyboard a field asks for.** `keyboardType` and `isSecureTextEntry` answer the keyboard the phone
  last told the crate with `ios::set_keyboard(Keyboard { kind, secure, .. })`; the published crate always answers
  the default keyboard, not secure. A change while the keyboard is up reloads it, and telling the same one
  again reloads nothing. What gpui's own `TextInputConfiguration` says (autocorrect, autocapitalize,
  suggestions, the Return key) stays read from there. The keyboard curls quotes and joins dashes except in a
  secret and in a field that takes no correction, such as one written code in, which take what was typed, and
  its predictions wait in the suggestion bar until tapped, never typed ahead into a field.
  A field for a web address answers that as its `textContentType`, a secret nothing, and any other an empty
  one: UIKit takes a field that says nothing for one to sign in at, and puts Passwords over the keyboard.
  It also takes the one view that serves every field for such a place once it held a secret, so the view
  leaves its window and comes back before the next ordinary field is typed in, and a stand-in keeps the
  keyboard up meanwhile.
  Files: `src/gpui_platform_ios.rs`, `src/ios.rs`, `src/ios/window.rs`, `src/ios/text_input.rs`,
  `tests/text_input.rs`.
  Tests: `native_protocol_smoke_test`.
- **A touch says how long it waited.** A main thread that was busy is handed late what a finger did
  meanwhile, so each touch says how long ago UIKit took it (`TouchEvent::waited`, from
  `UITouch.timestamp`). What gpui makes of it is in `vendor/gpui/README.ducktape.md`.
  Files: `src/ios/events.rs`, `src/ios/window.rs`.
  Tests: none, the code builds only for iOS.
- **No view answers whether a gesture begins.** The Metal view was the back gesture's delegate and said no
  whenever no element claimed one. But UIKit also asks the view under the finger, by the same
  `gestureRecognizerShouldBegin:` it asks a delegate, about every recognizer that would take the finger from
  it (`cancelsTouchesInView`), so that no stopped each one the app put on the window. `BackGestureDelegate` is
  an object of its own, and a recognizer added here takes such an object too, never a view.
  Files: `src/ios/window.rs`, `tests/gesture_delegates.rs`, `Cargo.toml`.
  Tests: `no_view_answers_whether_a_recognizer_begins`.
- **The keyboard covers only what it overlaps.** The published crate takes the keyboard's whole height off
  the window; here only the part that lies over the window counts, so a window beside or above it (an
  iPad's split or floating keyboard) keeps its room.
  Files: `src/ios/window.rs`.
  Tests: none, it needs a keyboard on a device's screen.
- **A page opens over the app's own window.** The published crate presents a web page over the key window.
  A window the app lays over its own, such as the phone's lock, takes the keys, and a page presented there
  would stand on top of it. So it is presented over the key window among those at the normal level, or over
  the first of them.
  Files: `src/ios/platform.rs`.
  Tests: none, it needs a scene on a device's screen.
- **An idle display link pauses.** The published crate ticks every window on every refresh while the app is
  in front, about 120 main-thread wakeups a second on a still screen. `IosWindow` implements `frame_waker`
  and `schedule_frame`, `renderFrame:` pauses the link after a tick in which no window asked for another
  frame, and a window's next demand resumes it while the scene is in front.
  Files: `src/ios/window.rs`, `src/ios/application.rs`.
  Tests: none, it needs a scene on a device's screen.
- **Remote notifications.** The app delegate hands Rust the device token, or why there is none, and a
  push's payload as JSON (`IosPlatform::on_remote_notification_token`, `on_remote_notification`), which the
  published crate has neither of. A push with no handler answers UIKit that nothing was fetched.
  Files: `src/ios/application.rs`, `src/ios/platform.rs`, `Cargo.toml`.
  Tests: `remote_notification_reaches_its_handler_and_is_unhandled_without_one`.
- **UIKit owns touch editing in the focused field, as in its own text views.** The published text input view is
  a hidden 1x1 view that only takes keys. Here it spans the Metal view, clear, and carries an editable
  `UITextInteraction`, so the selection, handles, loupe, edit menu and the keyboard's floating cursor are
  UIKit's. It takes a touch only inside the focused field (`pointInside:withEvent:` against the box the app
  tells with `ios::set_text_frame`) and on a shown selection's knobs, which UIKit draws past that box, above the
  first row and below the last: 44 points around each end, Apple's least touch target. Every other touch, and
  every one UIKit does not recognise, goes on to the Metal view. The caret stays the field's own: gpui-base
  draws it in the frame that lays out the text, and `insertionPointColor` answers clear, since UIKit holds its
  caret where it last asked for and nothing tells it when the text moves later. `canPerformAction:withSender:`
  offers what a native field does (no cut or copy of a secret, paste while the pasteboard holds text); `select:`
  and `selectAll:` set the selection here, and `cut:`, `copy:` and `paste:` reach the app through `ios::on_edit`
  as an `EditItem`, applied as the field's own action. UIKit making the view first responder again (a tap in the
  field after the keyboard was put away) asks for the keyboard again.
  A field that is only read (`TextInputConfiguration::read_only`) carries a `UITextInteraction` that is not
  editable in that one's place, as UIKit's own read-only text view does: the same handles and loupe, and a menu
  that copies, looks up and translates. No keyboard comes up for it, since its `inputView` is an empty view, and
  nothing is cut, pasted or typed in it. UIKit draws over the window, not inside the field, so each selected
  row is clipped to the field. UIKit draws a handle on the first and on the last row it is given, whatever
  their flags say, so those two say they hold the ends, and a handle where a selection runs past the field is
  touched like any other. UIKit reads the handle it is not dragging as the letter where that one is drawn,
  which for such a selection is short of its end. It keeps a handle's touch to itself, so the view hears of it
  only by being asked whether the point is inside, and notes then the field's other end. Where that end is out
  of sight and UIKit's answer on its side stands on the outermost row shown, the field's end stays. UIKit
  shows a selection only after a touch in the view: its `UITextSelectionDisplayInteraction` is there and off
  for one the program made, as a sheet does that opens with its words selected. So the view turns it on for a
  read-only field that has a selection and is the first responder (iOS 17 and later, where the class is). It
  never turns it off.
  Files: `src/gpui_platform_ios.rs`, `src/ios.rs`, `src/ios/window.rs`, `src/ios/text_input.rs`,
  `tests/text_input.rs`, `Cargo.toml`.
  Tests: `edit_actions_follow_the_field_test`, `text_only_read_is_selected_without_a_keyboard_test`,
  `a_selection_is_cut_to_its_field_and_held_at_its_edges_test`, `a_selection_made_by_code_is_shown`,
  `a_knob_drawn_past_its_field_is_touched_test`,
  `a_dragged_handle_leaves_the_far_end_where_the_field_has_it_test`.
- **UIKit reads the text as the next frame shows it.** `textInputView` is the text view itself, which fills the
  window, so every point and box is counted from one origin. A subview in the text's box cannot stand there: UIKit
  holds a dragged handle's point between zero and that view's size and asks about it in the text view's coordinates,
  so the handle lands a field's offset from the finger or never leaves the first line. UIKit keeps a shown
  selection's highlight and handles where it last asked for them and asks again only when told of a selection, so
  the view tells it one as the box moves, as a sheet slides up or the text scrolls. A move tells nothing of a caret,
  which the field draws, nor of text being composed. Every geometry answer first has GPUI draw what changed
  (`IosWindowState::draw_pending_frame`, `on_geometry_read`: `vendor/gpui` README, Where text sits is read without
  showing a frame), so UIKit never reads the layout from before a keyboard edit. It may ask any number of times for
  one letter, and presenting takes one of the layer's three drawables, so the read shows nothing; the demand stays
  for the display link's next tick.
  Files: `src/ios/window.rs`, `src/ios/text_input.rs`, `tests/text_input.rs`.
  Tests: `geometry_reads_draw_first`, `a_shown_selection_is_told_again_where_its_text_moves`,
  `a_dragged_handle_keeps_its_point_test`.
- **UIKit is told of the text only where it has another.** At the input delegate's selection and text notices
  the keyboard starts anew where the caret is. The Korean one composes in plain text with no marked range, by
  `deleteBackward` and a fuller `insertText`, so its syllable came apart, and the correction iOS had for the
  first letters of a word was laid over every word typed after it. So the view keeps the text as UIKit has
  it, which is what it was told of last or what its own edit left, and once something changed the field it
  compares the two. The keyboard never hears of what it typed itself, also not from the field that takes that
  over once a key is answered (`vendor/gpui` README, What is typed can wait for the answer to a key), nor of a
  field that only moved, but for a selection it shows. The positions UIKit holds stay good in a field that
  reads as the one before did, text and caret, and in no other; what waits is judged once it is in its field,
  which may hold more. A letter taken back while the answer is awaited comes out of what waits and is no key
  press, or a syllable there would be read without the ones before it.
  Files: `src/ios/text_input.rs`, `src/ios/window.rs`, `tests/text_input.rs`.
  Tests: `only_a_text_the_keyboard_has_not_is_told`, `field_move_is_not_echoed_test`;
  `crates/host/src/runtime/seat/entity_tests/keyboard.rs`:
  `a_word_begun_in_the_wait_reads_the_same_in_the_line_enter_opens`.
- **Return and delete on the software keyboard are key presses.** `insertText:` of a line break and
  `deleteBackward` reach GPUI first as `enter` and `backspace` (`IosWindowState::press`), as a hardware key
  does, and only when nothing handles the press is the text inserted or deleted as before. The published
  crate sends no key events for them, so a field's key bindings and an app's own Enter never see them. While
  a composition is marked, or no field takes text, they stay text edits. A Return that waited
  (`vendor/gpui` README, What is typed can wait for the answer to a key) is the same line break
  (`IosWindow::keep_key`).
  Files: `src/ios/text_input.rs`, `src/ios/window.rs`, `tests/text_input.rs`.
  Tests: `crates/host/src/render/tests/inputs.rs`:
  `return_from_a_software_keyboard_submits_a_one_line_field_once`.
- **VoiceOver meets what the window draws.** The published crate leaves gpui's `a11y_init` and
  `a11y_tree_update` undone, so an assistive technology finds one blank view. The Metal view now hands UIKit
  the elements of gpui's accessibility tree through `accesskit_ios` (`vendor/accesskit-ios`): it is no
  element itself, and answers `accessibilityElements` and the hit test from the tree. gpui draws no tree
  until UIKit first asks for one, and what it answers then is a root alone, so the adapter keeps waiting and
  tells the screen as the first drawn tree comes. The focused field is the text view's element once it is
  edited, whose value is the field's own text, masked for a secret. The two-finger scrub is the Escape key,
  and where nothing in the window takes it, what the app told `ios::on_escape`.
  Files: `src/ios/accessibility.rs`, `src/ios.rs`, `src/ios/window.rs`, `src/ios/text_input.rs`,
  `tests/text_input.rs`, `Cargo.toml`.
  Tests: `vendor/accesskit-ios/README.ducktape.md` names those of the elements; the view's own part needs a
  window on a device's screen.
- **A hardware keyboard's keys reach the window.** The published crate hears no key outside a text field, so
  nobody moves through the app with Tab, presses with Space or leaves with Escape. The Metal view is the
  first responder while no field is, and hands gpui each key as it goes down and up, by the names the Mac
  gives them; UIKit does nothing more with one the window took. A field that has the keyboard keeps every
  key but Tab and Escape, which the window hears first unless letters are being composed. A web page or
  another view of the app's own over the window keeps its keys, and gives them back as it goes.
  Files: `src/ios/keys.rs`, `src/ios.rs`, `src/ios/events.rs`, `src/ios/window.rs`, `src/ios/text_input.rs`,
  `tests/keys.rs`, `Cargo.toml`.
  Tests: `a_key_is_called_as_on_a_mac`, `a_letter_keeps_its_shift_and_a_sign_is_what_shift_makes_of_it`,
  `a_field_keeps_every_key_but_the_two_that_lead_out`; the rest needs a keyboard on a device.
- **A copied picture pastes in another app.** `write_to_clipboard` writes the pictures of an item without words
  as one pasteboard item, each under the type its format has on Apple's pasteboards, so an SVG and the PNG
  `vendor/gpui` hands over beside it are one picture; the published crate writes text only.
  Files: `src/ios/platform.rs`.
  Tests: none, it needs a device's pasteboard.
- **A copied picture pastes in a field whose app takes one.** The published crate reads text alone from the
  pasteboard and offers Paste for text alone. `read_from_clipboard` answers the picture where no text was
  copied, as the Mac platform does: its own bytes where they are a PNG, a JPEG, a GIF or a WebP, else the JPEG
  UIKit makes of it, as of a camera's HEIC. `Keyboard::takes_pictures` says whether the field's app takes one,
  and only then does the edit menu offer Paste for it: in any other field that Paste would do nothing.
  Files: `src/gpui_platform_ios.rs`, `src/ios/platform.rs`, `src/ios/text_input.rs`, `Cargo.toml`.
  Tests: `crates/host/src/render/tests/touch_editing.rs`: `a_paste_the_view_claims_is_its_key_and_offers_a_picture`
  holds the app's half; the pasteboard's needs a device.
- **A copied text keeps its metadata.** `write_to_clipboard` puts a text entry's metadata beside the text, as
  the Mac platform does, and `read_from_clipboard` answers it, so what the app wrote is known from what
  another app did after a restart too; the published crate drops it.
  Files: `src/ios/platform.rs`.
  Tests: none, it needs a device's pasteboard.
- **A display is not shared between threads.** The published crate declares `IosDisplay` `Send` and `Sync`,
  though it wraps a `UIScreen`, which only the main thread may touch. Nothing needs the declarations, so they
  are gone.
  Files: `src/ios/display.rs`.
  Tests: none, the compiler refuses a use from another thread.
- **A frame of a part shows that part.** `PlatformWindow::draw_changed` goes to `MetalRenderer::draw_changed`
  (`vendor/gpui-apple` README, Only what changed of a window is rendered), and the renderer forgets what it
  showed as the window is hidden or seen again.
  Files: `src/ios/window.rs`.
  Tests: none, it needs a screen.
- **Reduce Motion and Increase Contrast are heard.** Both are read from UIKit when they are asked for, and its
  notices that either changed are handed on, by the same observers as a display's.
  Files: `src/ios/platform.rs`, `Cargo.toml`.
  Tests: none, it needs a device's settings.
- **Dynamic Type is heard.** `text_scale_factor` is the size iOS gives body text now, over the 17 points it
  ships with, and its notice that the person chose another is handed on.
  Files: `src/ios/platform.rs`, `Cargo.toml`.
  Tests: none, it needs a device's settings.
