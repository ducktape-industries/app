# accesskit_ios, ours

What stands between the accessibility tree gpui makes and UIKit, so that VoiceOver, Switch Control, Voice
Control and Speak Screen meet what the app draws. `vendor/gpui-ios` holds an `Adapter` for its Metal view and
hands it each tree (`src/ios/accessibility.rs`). gpui itself knows nothing of this crate.

The crate is a member of the app's workspace. Its code builds only for iOS, but for `src/elements.rs`, which
knows nothing of UIKit and whose tests the Linux gates run. The tests in `tests/integration` ask real UIKit
objects what VoiceOver asks them, and run on a Mac with a simulator booted:

```sh
CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn booted" \
  cargo test -p accesskit_ios --target aarch64-apple-ios-sim
```

Without a simulator they run under Mac Catalyst, on `aarch64-apple-ios-macabi` (its standard library is
rustup's), one test to a process, since an Objective-C exception ends the whole binary. The six that put the
view in a window then need someone logged in at the Mac.

Published sources retained. The published crate carries no license text, so AccessKit's own
(`LICENSE-APACHE`, `LICENSE-MIT`, and `LICENSE.chromium` for what it took from Flutter) are added.

## What VoiceOver meets

`src/elements.rs` works this out once for each tree, and only when UIKit asks or a tree changed while a reader
listens. In the order the tree draws them:

- **A place** (a window, dialog, list, table, menu, toolbar, landmark, scroller) is never an element. Its name is
  said on the way into it, unless what is in it says the same.
- **A control, a picture or a run of text** is one element, and the plain words drawn in it are its own. What can
  be pressed inside it is an element of its own beside it.
- **Anything else** is an element when it can be pressed, when it is a heading or an item with words, or when its
  words are a text that something in it is a piece of, as a message is around its links.
- A node that is both an element and a place for others is a container whose first element carries its words and
  its press.
- A node that says nothing of where it is takes the place of what it is in, and a finger there finds what it is
  in. A message's links say where they are, so a finger on one finds the link.
- When a modal node shows, only what is in the last one is met.
- A native view over the Metal view, as a web page is, stands at its place among ours and answers for itself.
- A new screen is announced when a modal opens or closes, or when the first heading gives way to one that was not
  there before. So a screen without a heading comes up in silence. While the field that has the keyboard stands, the
  screen is the same, whatever heads the results of what is typed.

## Changes

- **Built on gpui's AccessKit.** gpui is on `accesskit` 0.24 and `accesskit_consumer` 0.38, which 0.3.0 of this
  crate is one step ahead of. The older 0.1 fits them and has no text input, and makes whatever takes the keyboard
  focus an element that hides what is in it. The one dependency only this crate had, `hashbrown`, gave way to the
  standard library's map, and `libtest-mimic` to a loop in `tests/integration/harness.rs`.
  Files: `Cargo.toml`, `src/`, `tests/integration/`.
  Tests: `lines_follow_the_text_runs`, `elements_report_their_parent_as_container`.
- **What is an element is worked out for the whole tree.** The published crate judges each node alone: whatever can
  be pressed is an element, and what is in it is not met. A sheet hears a press only so that the shade behind it does
  not, and the sheet would have been one element with nothing in it to reach. `src/elements.rs` takes the place of
  `src/filters.rs` by the rules above.
  Files: `src/elements.rs`, `src/elements/tests.rs`, `src/filters.rs`, `src/context.rs`, `src/node.rs`,
  `src/adapter.rs`, `src/event.rs`, `src/lib.rs`, `tests/integration/`.
  Tests: `what_is_in_a_sheet_is_met_though_its_panel_hears_a_press`,
  `a_press_inside_a_pressed_row_is_an_element_of_its_own`, `a_message_says_its_text_then_its_links`,
  `only_the_modal_in_front_is_met`.
- **Native views have a place in the order.** UIKit looks for a view only among the elements of the view it is in,
  so the published crate leaves out every view added over the adapter's. `Context::look_for_native_views` reads them
  each time UIKit asks, and `Elements::new` places them.
  Files: `src/context.rs`, `src/elements.rs`, `src/adapter.rs`, `src/util.rs`, `Cargo.toml`.
  Tests: `a_native_view_stands_at_its_place_and_answers_for_itself`,
  `a_native_view_stands_in_reading_order_among_elements_of_the_view`.
- **A finger meets what is in front of it.** The published crate asks the tree which node lies at a point, and finds
  a row scrolled under a header. Here it is the last element drawn whose visible part holds the point.
  Files: `src/elements.rs`, `src/adapter.rs`.
  Tests: `a_finger_finds_what_is_in_front_and_never_a_row_under_the_header`.
- **Screens, focus and scrolling are told.** The published crate posts one notice for whatever changed. Here a new
  screen, a moved keyboard focus and a turned page are each their own, VoiceOver goes back to where it was once a
  dialog closes, and nothing is posted when nothing moved. The words of a live node are said once, not again for each
  live node around it.
  Files: `src/event.rs`, `src/context.rs`, `src/adapter.rs`, `src/elements.rs`.
  Tests: `another_title_is_another_screen`, `a_search_is_one_screen_whatever_its_results_are_headed`, `a_title_that_counts_and_a_list_that_scrolls_are_the_same_screen`,
  `a_modal_that_opens_is_another_screen_and_opens_at_its_title`, `live_words_are_announced_once`,
  `the_keys_in_a_plain_box_move_the_reader_nowhere`.
- **Pages turn, and rows come into view.** An element in a scroller hands `accessibilityScroll:` on, by gpui's
  reading of the directions (`ScrollDown` shows what is below), which is that of AccessKit's other adapters; the
  published crate reads them as the finger's, the other way round. An element the reader reaches asks to be brought
  into view.
  Files: `src/node.rs`, `tests/integration/actions.rs`.
  Tests: `a_page_turns_the_way_the_reader_asks`, `what_the_reader_reaches_is_brought_into_view`.
- **What each element does.** A field asks for the keyboard on the first double tap and leaves the next to move the
  caret; what opens and closes does so on a double tap; named actions stand in VoiceOver's Actions; the two-finger
  scrub is asked of the view, which knows what is behind; a description is said right after the name, as
  the value, and stays the hint only beside a state, a number or typed words, since a hint comes after a pause and can
  be turned off; an empty field says its placeholder; a value that only repeats the name is not said; one of
  several is selected, where the published crate switches it on; a table is a group, since a data table must answer
  for its rows and columns; a password is masked, which `accesskit_consumer` 0.38 does not do by itself.
  Files: `src/node.rs`, `src/text_input.rs`, `src/adapter.rs`, `Cargo.toml`, `tests/integration/`.
  Tests: `activating_an_input_asks_for_the_keyboard_once`, `named_actions_are_performed`,
  `going_back_is_asked_of_the_view`, `an_empty_input_says_its_placeholder`, `a_password_is_never_said`,
  `what_the_name_says_is_not_said_again`,
  `one_of_several_is_selected_and_not_switched_on`, `a_table_promises_no_rows_and_columns_to_ask_for`,
  `a_description_is_said_beside_the_name`, `a_description_stays_a_hint_beside_a_state_and_what_is_typed`.
- **The edited field is the one with the keyboard focus.** `Adapter::set_text_input_view` takes only the view: gpui
  keeps one native text view for the field that has the focus, so the adapter follows the focus itself.
  Files: `src/adapter.rs`, `src/context.rs`, `tests/integration/text_input.rs`.
  Tests: `focus_is_redirected_to_the_edited_input`, `the_edited_input_can_be_set_before_activation`.
- **Only the adapter for a view of ours.** The published crate also subclasses a view it does not own; gpui's Metal
  view is ours and forwards what UIKit asks.
  Files: `src/subclass.rs`, `tests/integration/subclassing_adapter.rs`, `src/lib.rs`, `src/adapter.rs`, `Cargo.toml`.
  Tests: none, there is nothing left to test.
- **AccessKit's license texts.**
  Files: `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE.chromium`.
  Tests: none, `tools/check-licenses.py` refuses a copy without them.
