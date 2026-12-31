# gpui-base, ours

gpui-kit's unstyled pieces: the text input the app's fields are built on, its scroll areas, its popups. The
root `Cargo.toml` puts it in place of the published crate, which gpui-component builds on too. The crate is
a member of the app's workspace, so the app's gates lint it and run its tests.

Its manifest keeps the optional dependency on `gpui-fast` (another renderer of the same author, which
nothing here turns on), since gpui-component names it either way.

Published sources and the Apache-2.0 license retained.

## Changes

- **iOS's keyboard reads the field and writes its selection.** That keyboard is a `UITextInput` client: it
  composes a Korean syllable by inserting a jamo, reading the field back, selecting the syllable, deleting it
  and inserting the composed one. The published field answers it a length and takes no selection, which
  doubled every syllable (안안안녕), and raises a keyboard for a field that takes no typing. Here
  `text_input_editable_range` is the whole document while the field is editable and nothing otherwise. A field that
  is only read still answers its length, with `TextInputConfiguration::read_only` set, so it is selected in as any
  other; a disabled one answers none.
  A native handle moves the head of the selection, which the field scrolls into view. The host asks
  the field itself for the selection and its geometry. `selection_bounds_for_range` gives the same
  shaped rows as the field's own highlight, through the last selected character, not the caret just
  after it (which can start a new row). An empty range gives just that caret.
  What the field changed is told the platform from inside the handler that changed it (`tell_platform`), where the platform knows its
  own edits and does not echo them back; an echo resets the Korean keyboard. The app's own edits, even one
  made inside such a handler (a send that clears the field), are told once a frame outside any native call
  (`platform_sync`). The software Return key arrives as an inserted line break and never as a key, so on a
  one-line field text that is only line breaks is the Enter action, once: the line break the platform offers
  after a hardware Return is that key's (`return_text_taken`). `text_input` and `set_text_input` take the
  field's whole `TextInputConfiguration` at once, as the host has it.
  Files: `src/input/base/state.rs`, `src/input/base/element.rs`.
  Tests: `uikit_text_contract_on_a_single_line_field`, `platform_handlers_leave_nothing_for_the_frame_hook`,
  `an_app_edit_inside_a_platform_call_reaches_the_frame_hook`, `return_mid_composition_closes_its_undo_step`,
  `crates/host/src/render/tests/inputs.rs`: `return_from_a_software_keyboard_submits_a_one_line_field_once`.
- **A field takes text while the window types in it.** The published field answers `accepts_text_input` by its
  own focus. A finger's press on a Send or a Bold takes that focus until the press is answered, and iOS asks the
  field after every frame, so its keyboard went down at each such press and came up again with the answer. It asks
  before each letter too, and one typed after a Return, as its answer had moved the focus to the new line, was thrown
  away. The field asks the window (`Window::types_in`, `vendor/gpui` README, A finger's press or a key leaves the
  keyboard on the screen up until it is answered).
  Files: `src/input/base/state.rs`.
  Tests: `crates/host/src/runtime/seat/entity_tests/keyboard.rs`:
  `a_fingers_press_that_gives_the_line_its_keys_back_leaves_the_keyboard_up`,
  `the_line_enter_was_pressed_in_takes_letters_until_its_answer_is_drawn`.
- **Touch editing is left to the OS that has its own.** Under `leave_touch_editing_to_os` a long press only
  focuses the field and places the caret, and no selection or handle is drawn here: they are UIKit's
  (`vendor/gpui-ios` README, UIKit owns touch editing in the focused field). The caret is still the field's
  while nothing is selected, laid out with the text in the same frame, so it never trails it. Where the
  field owns touch editing, the host calls `show_touch_handles` on a read-only field as it gains focus with
  words already selected or the view selects them while it has focus. No second press or edit menu is needed.
  Files: `src/input/base/touch.rs`, `src/input/base/state.rs`.
  Tests: `a_long_press_left_to_the_os_only_focuses_and_places_the_caret`,
  `crates/host/src/render/tests/touch_editing.rs`: `a_selection_a_view_opens_on_gets_handles_only_where_the_engine_owns_touch`,
  `crates/host/src/render/tests/inputs.rs`: `under_ios_the_field_draws_its_caret_where_it_lays_out_the_text`.
- **A masked field answers where it draws.** A masked field draws one mark per character, so an offset in its
  text and that offset's place in what is drawn differ. The platform's geometry answers go through
  `drawn_offset` as the paint does; the published ones place a text offset in the drawn marks, which put a
  secret field's caret on iOS a third of the way along.
  Files: `src/input/base/state.rs`, `src/input/base/element.rs`.
  Tests: `crates/host/src/render/tests/inputs.rs`: `a_secret_field_answers_each_caret_after_its_own_mask`.
- **A point means the offset the pointer resolves it to.** The platform's `character_index_for_point` answers
  through `index_for_mouse_position`, the walk the pointer uses: the nearest caret, so the one after a letter
  on that letter's right half. A row's last letter is its end on either half, as gpui's `closest_index_for_x`
  has it for the pointer too. The published one walks the rows on its own, answers the letter under the point,
  and nothing past a row's last glyph or outside the field, so the space bar held as a trackpad and a hardware
  keyboard's up and down arrows left the caret where it was on iOS. That walk had no other caller and is gone.
  Files: `src/input/base/state.rs`, `src/input/editor/display_map/text_wrapper.rs`,
  `src/input/editor/display_map/inline_line.rs`, `src/input/editor/display_map/bidi_caret.rs`.
  Tests: `a_point_on_any_row_of_a_textarea_answers_the_caret_drawn_there`,
  `a_point_on_a_one_line_field_answers_the_caret_drawn_there`,
  `character_index_for_point_finds_each_letter_where_it_is_drawn`.
- **A placeholder's colour outlives the editor style.** gpui-component's `Input` sets the state's editor
  style from its theme on every render, so a colour its owner put in `muted_foreground` did not last a frame.
  `set_placeholder_color` keeps one apart from the style; `None` paints as published. The host sets it on a
  touch device, where a placeholder is the design's faint text.
  Files: `src/input/base/state.rs`, `src/input/base/element.rs`.
  Tests: `a_placeholder_color_outlives_the_editor_style`.
- **A field is painted with the style it was rendered with.** The published `set_editor_style` also puts the
  style, with its unset colours unset, where the paint reads the resolved one, and counts on the field to
  render after it. A view around a field that takes it as it was laid out says the style after the field
  rendered, and the caret was painted in no colour. Now it only says what the next render resolves.
  Files: `src/input/base/state.rs`.
  Tests: `a_style_said_again_leaves_a_rendered_field_its_colours`, and in
  `crates/host/src/render/tests/alone.rs`:
  `a_field_that_has_the_keys_grows_and_is_moved_with_no_drawing_of_the_window`.
- **A decorated range has a fill and a face.** `TextDecoration::with_fill` lays a rounded fill under a range,
  row by row, and `with_font_family` draws it in a family of its own, where the published decoration changes a
  range's colour, weight and style. A `FontSpan` carries the family, so a row is wrapped at the width the
  faces give it, and a mixed run is split where its family changes (`split_run_by_family`).
  Files: `src/input/editor/decorations.rs`, `src/input/mod.rs`, `src/input/base/element.rs`,
  `src/input/base/state.rs`, `src/input/editor/display_map/text_wrapper.rs`,
  `src/input/editor/display_map/display_map.rs`, `src/input/editor/display_map/wrap_map.rs`.
  Tests: `crates/host/src/render/tests/faces.rs`: `a_field_wraps_a_row_at_the_width_its_marks_draw_it_at`.
- **A padded fill has room of its own.** `TextFill::pad` is room laid out before and after the filled range,
  so the glyphs beside it move over instead of the fill covering them; the host pads inline code with it, and
  a range holding a line break (a block's body) gets none. Each end of the range is an empty piece `pad`
  wide, laid out as the published crate lays out an inline token (`InlineMetric`; `closes` says the room
  belongs to what it follows). Wrapping measures a room together with what it borders, so no row boundary
  falls between them, and the row a room is drawn on is the row it was measured on (`InlineMetric::in_row`,
  the one rule for both). A caret before the range sits outside the fill and one after it as well.
  Files: `src/input/base/conceal.rs`, `src/input/base/element.rs`, `src/input/editor/decorations.rs`,
  `src/input/editor/display_map/mod.rs`, `src/input/editor/display_map/inline_line.rs`,
  `src/input/editor/display_map/display_map.rs`, `src/input/editor/display_map/wrap_map.rs`,
  `src/input/editor/display_map/text_wrapper.rs`,
  `src/input/editor/display_map/text_wrapper/wrap_width.rs`,
  `src/input/editor/display_map/text_wrapper/wrap_width/tests.rs`, `src/input/editor/lsp/inlay_hints.rs`.
  Tests: `a_row_holds_its_pieces_within_its_width`, `crates/host/src/render/tests/inputs.rs`:
  `inline_code_in_a_field_has_room_laid_out_at_its_sides`, `a_code_block_body_in_a_field_lays_out_no_room`.
- **Markup is hidden outside the selection.** A `Concealed` is a span of the text and the ranges in it that
  are laid out as a replacement (often nothing) while no end of the selection lies in the span, its ends
  included, so `**` shows only while the caret is at the words it marks. The hidden ranges are pieces like
  the rooms above; the text itself, and every offset in it, stays as written. An edit moves the spans with the
  text and drops one whose hidden range it touches.
  Files: `src/input/base/conceal.rs`, `src/input/mod.rs`, `src/input/base/state.rs`,
  `src/input/base/element.rs`, `src/input/base/token_presentation.rs`.
  Tests: `crates/host/src/render/tests/inputs.rs`:
  `hidden_markup_takes_no_room_until_the_caret_is_at_its_words`.
- **A field that grows is never narrower than its widest unbreakable run.** The published field that grows
  with its text has no least width, so a table's column could squeeze it until a word broke in the middle.
  Its content width is now the widest run no row may break (`widest_unbreakable`).
  Files: `src/input/base/element.rs`, `src/input/editor/display_map/mod.rs`,
  `src/input/editor/display_map/text_wrapper.rs`.
  Tests: `crates/host/src/render/tests/inputs.rs`:
  `a_wrapping_field_is_never_narrower_than_its_widest_unbreakable_run`.
- **A field that grows is as tall as the rows it draws, in the frame it draws them.** The published field
  takes part of what decides its rows only while it is painted (a token's width, a tab's, the indent of a
  wrapped row) and corrects its height in the next frame, which a notify raised while painting never asks
  for; until something else redraws it, its last row is cut off behind a scroll bar. It also never gives back
  a row before the frame after, since the rows of the last layout are its least height. Here
  `request_layout` takes all of it in first, tokens included, and the height is the measured rows and the
  parent's height, whichever is more. Layout wraps at exactly the width it is offered; the box it leaves is
  then snapped to device pixels, a part of a pixel wider or narrower, and painting it keeps the rows it was
  laid out for (`laid_wrap_width`).
  Asked how wide it has to be, where it is offered no width, it is as tall as its lines when none of them
  wraps, whatever width it wrapped them at before: a measure answers the same whenever it is asked the same,
  or a view that is drawn again no longer fits the layout its answers made, and the frame is drawn twice.
  Rows that do not wrap stand above the bar a line past the edge brings, which takes its height under them
  (`bar_height`), from the rows shown where the field is capped; the published field draws that bar over its
  last row, which can then be neither read nor pressed. What is left above the bar is the field's own height
  to all that scrolls it, so an end or a caret scrolled to stands clear of the bar. The width that brings the
  bar is the longest line's as measured (`longest_line_width`); where drawing finds a wider one, the next
  frame lays the field out for it.
  Files: `src/input/base/element.rs`, `src/input/base/mode.rs`, `src/input/base/state.rs`.
  Tests: `crates/host/src/render/tests/field_height.rs`:
  `a_wrapped_paragraph_fits_its_box_at_any_scale_and_text_size`,
  `a_paragraph_in_a_list_fits_its_box_in_every_frame`,
  `a_paragraph_fits_its_box_as_its_width_grows_and_shrinks`,
  `a_paragraph_with_a_drawn_mention_fits_its_box_in_its_first_frame`,
  `a_focused_paragraph_is_as_tall_as_its_place`,
  `a_line_past_the_edge_brings_a_bar_that_lies_under_the_last_row`,
  `a_line_wider_than_the_longest_by_bytes_makes_room_for_its_bar`,
  `a_capped_field_scrolled_to_its_end_or_to_its_caret_shows_its_last_row_above_its_bar`.
  `crates/host/src/render/tests/gpui_reuse.rs`:
  `a_field_that_wraps_into_other_rows_at_each_width_is_drawn_once`.
- **A field that grows keeps its drawing while its rows break where they did.** The published field is drawn
  again at each width, though its rows go from where it begins and are the same at most of them. Asked how
  tall it is at a width, it now says whether that leaves the rows it is drawn with as they are
  (`InputBaseState::drawn_rows`), so gpui takes its drawing along as it does a text's. What of a field does
  go by where it ends says so (`Shows::Box`): a hint, which is cut there, a line that begins there, a
  ground as wide as the field, the box round a block of code, a token, a frame round a range. One that wraps and has no most rows holds all its
  rows at any width (`holds_all_its_rows`): it has no scroll bar and cuts nothing off, so the fill under
  code in its first row or its last is as high there as in any other. Whoever lays one out in less height
  than its rows come to cuts it, as the host does (`crates/host/src/render/inputs.rs`).
  Files: `src/input/base/element.rs`, `src/input/base/state.rs`.
  Tests: `crates/host/src/render/tests/gpui_reuse/fit.rs`:
  `a_field_is_drawn_at_the_widths_that_break_its_rows_otherwise`,
  `a_field_is_drawn_at_each_width_that_something_in_it_goes_by`,
  `a_field_kept_at_another_width_takes_a_press_as_far_as_it_reaches`.
- **A field follows its caret while it holds the keyboard.** The published field brings a caret it has not
  drawn before into view whether or not anyone writes there. The app's fields are handed their text with the
  caret at its end, so a code block one only reads opened scrolled to the end of its last line, with the
  start of every line out of sight. Here a field shows the start of the text it is handed
  (`set_value_and_selection`), stays where it is read, and brings its caret into view once it takes the
  keyboard; what asks for a place by name (`set_selected_range`, a search) is scrolled to as before. So
  two published tests, which type and paste into a field no one focused, focus it first.
  Files: `src/input/base/element.rs`, `src/input/base/state.rs`.
  Tests: `crates/host/src/render/tests/field_height.rs`:
  `a_field_shows_the_start_of_its_text_until_it_holds_the_keyboard`.
- **The window picks the scroller.** The published field takes every scroll over it, so a page and a field in
  it each took their own share of one gesture. The field offers itself to the window (`scroll_offer`,
  `vendor/gpui` README, The window owns each scroll gesture), over its padding as over its text, and moves
  only by the part it is given, a part of one event at times, which it is told in pixels by the window's
  line height. It says where its box begins in the window now (`ScrollOffer::top`), which a box that leads
  the field asks. It may rest wherever it is left (`ScrollOffer::first_rest` is zero). Text
  that bounces is stretched by the movement that runs into its end. Where something around it has room,
  the rest of the gesture moves that and the text lets go of its end, which springs back under the
  fingers; where nothing has, the end stays stretched until they lift. The published test had the text
  keep such a gesture. A gesture has one axis there, so two more published tests expect less: sideways
  drift in a gesture that is scrolling a field up or down moves nothing, and a swipe mostly along a table
  that fits is not the list's around it.
  Files: `src/input/base/state.rs`, `src/input/base/element.rs`, `src/scrollable_mask.rs`.
  Tests: `the_input_frame_scrolls_outside_the_text_hitbox`,
  `a_horizontal_delta_moves_nothing_during_an_acquired_vertical_gesture`,
  `horizontal_scroll_area_that_fits_leaves_the_list_its_own_axis`,
  `a_bouncing_textarea_springs_back_as_its_gesture_goes_on_around_it`,
  `crates/host/src/render/tests/nested_scroll.rs`:
  `a_wheel_over_a_full_field_leaves_the_list_around_it_still`,
  `a_swipe_over_a_field_at_its_end_goes_on_in_the_list_around_it`.
- **A placeholder wider than its field ends in an ellipsis.** The published field draws it as far as the edge
  and cuts the letter that stands there, and nothing scrolls the rest into view. Each line of it is cut to the
  width the text has (`placeholder_within`); assistive technology still hears the whole.
  Files: `src/input/base/element.rs`.
  Tests: `a_placeholder_line_wider_than_its_field_ends_in_an_ellipsis_inside_it`.
- **A field pastes what the key brought.** The published field reads the clipboard when the action runs.
  That can be well after the key went down. The field now asks the window for the read the key started.
  A menu action without a key still starts its own read.
  Files: `src/input/base/state.rs`.
  Tests: `crates/host/src/render/tests/inputs.rs`:
  `only_enter_and_a_press_give_the_fields_and_an_ordinary_paste_stays_in_the_field`.
- **A paste into one line loses the breaks that end it.** The published one-line field turns each line break
  of a paste into a space, so a key or a token copied with the end of its line went in with a space after
  it. Breaks between words are still spaces.
  Files: `src/input/base/state.rs`.
  Tests: `crates/host/src/text_input/tests.rs`:
  `the_oss_edit_menu_lands_in_the_focused_field_with_no_view_around_it`.
- **Undo takes back only what the writer wrote.** The published field keeps every edit of its text in the
  writer's undo history, so in a text that others write in too, undo took their words out as if he had
  written them. `InputBaseState::take_in` puts in what somebody else wrote as no step of his: each step of
  the history, to undo and to redo, is carried over it. What he wrote comes apart where others wrote inside
  it, what he took out comes back whole ahead of what others wrote there, a step with nothing left goes, and
  his typing goes on as one step through it. His cursors keep their places in his words, a caret ahead of what
  others wrote exactly there. A token that what comes in cuts into becomes plain text, where the writer's own
  edit takes the token whole.
  Files: `src/input/mod.rs`, `src/input/base/taken_in.rs`, `src/input/base/state.rs`,
  `src/input/base/undo_manager.rs`, `src/input/base/change.rs`, `src/input/base/inline_tokens.rs`.
  Tests: `undo_takes_out_what_was_typed_and_leaves_what_was_taken_in`,
  `every_cursors_words_are_taken_out_where_they_stand`,
  `whatever_others_write_undo_takes_out_the_writers_letters_and_no_other`,
  `an_open_bracket_is_closed_before_others_words_come_in`,
  `pairs_closed_for_the_writer_come_back_where_they_stand`,
  `crates/host/src/render/tests/inputs.rs`: `undo_takes_back_what_the_writer_wrote_and_leaves_what_others_did`,
  `a_selection_keeps_its_words_as_others_write_around_and_inside_it`,
  `a_mention_others_wrote_is_one_span_and_no_step_of_the_writers`.
- **An undo tells itself from typing.** The published field says that its text changed and not why, and an
  undone deletion reads as typing does. `InputBaseState::history_replays` counts the undos and redos, so its
  owner tells one from what was typed.
  Files: `src/input/base/state.rs`.
  Tests: `crates/host/src/render/tests/inputs.rs`: `a_field_says_who_made_each_change`.
- **A decoration may box whole lines.** The published `TextDecoration` colours a range and fills the rows it
  covers. `with_line_box` lays one box round every line the range touches, its ends included, as wide as the
  text's column: the lines are laid out in from its edges and break inside it (`LineInset`), and it is drawn
  under everything else of theirs. Of two boxes that share a line the first stands.
  Files: `src/input/mod.rs`, `src/input/editor/decorations.rs`, `src/input/base/line_box.rs`,
  `src/input/base/element.rs`, `src/input/editor/display_map/text_wrapper.rs`,
  `src/input/editor/display_map/text_wrapper/wrap_width.rs`, `src/input/editor/display_map/wrap_map.rs`,
  `src/input/editor/display_map/display_map.rs`.
  Tests: `lines_laid_out_in_from_the_edges_break_as_in_a_narrower_field`,
  `crates/host/src/render/tests/inputs.rs`: `a_block_of_code_in_a_field_is_laid_out_in_from_its_box`,
  `each_block_of_code_in_a_field_has_one_box_and_an_empty_one_too`.
- **A caret blinks as a part of the window.** The published `CursorBlink::blinking` tells its input twice a
  second from a timer, so a window with a caret in it re-rendered and laid out the view around the field for as
  long as it stood there. With `played_by_window` each caret is a `part` (`vendor/gpui` README, A part of the
  window is drawn and shown with nothing around it) that says when it shows and hides next by the same times,
  and no view is told. The host's theme asks for it.
  Files: `src/input/base/blink_cursor.rs`, `src/input/base/element.rs`.
  Tests: `a_blink_the_window_plays_tells_nobody_and_shows_after_a_key`,
  `crates/host/src/render/tests/inputs.rs`: `a_caret_blinks_and_its_view_renders_nothing`.
- **A field's keys and its pixels may stand apart.** `InputBaseState::keys` puts the field's key handlers,
  focus and accessibility on an element its owner chooses, and the field draws only its text while they are
  held there (`hold_keys`). That element is the field's one accessibility node, since gpui tells who has the
  keys by the element that tracks their handle. The host puts a field's keys on the element its view made for
  it and draws its pixels in there as a `part` (`crates/host/src/render/typed.rs`), so a key draws the field
  and leaves the view around it.
  Files: `src/input/base/state.rs`.
  Tests: `crates/host/src/render/tests/typed.rs`:
  `typing_redraws_the_field_and_not_its_tree`,
  `a_press_on_a_field_leaves_it_the_keys`.
- **A tap goes to what lies under a scroll bar.** The published press on a shown bar moves the list there and
  goes no further, which is right for a pointer. Under a finger the bar lies over the rows and shows for a
  moment after each scroll, so a tap near the edge jumped the list in place of pressing the row. A press that
  came from a touch (`Window::last_input_was_touch`) is left to the row; a finger still takes the thumb by
  dragging it (`TouchDragEvent`).
  Files: `src/scrollbar.rs`.
  Tests: `crates/host/src/render/tests/variable_list.rs`:
  `where_a_finger_scrolls_the_rows_take_the_lists_whole_width_and_a_tap_under_the_bar`.
- **Scroll areas keep the executor's time.** A gesture ends when 28 ms pass between two events, and a
  stretched edge returns by the time that passes. The published crate reads the machine's clock for both, so a
  test on a busy machine saw one swipe as two. `lock_axis_in` and the edge's return read the executor's, the
  real one in an app and the test's in a test. `lock_axis` keeps its published shape, since the published
  gpui-component calls it.
  Files: `src/event.rs`, `src/scroll_bounce.rs`, `src/scrollable_mask.rs`.
  Tests: `horizontal_mask_ends_a_gesture_after_a_pause`, `a_released_edge_returns_by_the_executors_clock`.
- **Wrapping keeps the executor's time.** After a width change a frame wraps the lines on screen, then the
  others for as long as its 4 ms last. The published crate counts them on the machine's clock, so on a busy
  machine a test drew a frame whose lower lines still had the rows of no width, and found other rows than it
  had set up. They are counted on the executor's clock, the real one in an app and the test's in a test, where
  a frame wraps every line unless the test leaves it no time (`TEST_WRAP_BUDGET`).
  Files: `src/input/base/element.rs`, `src/input/editor/display_map/display_map.rs`,
  `src/input/editor/display_map/wrap_map.rs`, `src/input/editor/display_map/text_wrapper.rs`,
  `src/input/editor/display_map/text_wrapper/wrap_width/tests.rs`.
  Tests: `a_frame_on_a_clock_that_stands_still_wraps_every_line`.
- **A popup stays in its room.** A `Positioner` that names no boundary keeps a popup inside the window; one
  whose trigger lies in a `PopupRoom` keeps it inside that element, the innermost if several, both for
  choosing the side and for clamping. A screen wraps the scrolling body between its fixed bars in one, so a
  popup opened there flips upward when the body has no space below, and never covers the bar.
  Files: `src/positioner.rs`, `src/lib.rs`.
  Tests: `a_room_keeps_a_side_popup_inside_it_and_flips_where_only_the_window_has_space`.
- **A text says where a range of it is drawn.** `TextRangeGeometry` gives the boxes of a range row by row from
  a `TextLayout`, as the published selectable text works out its own selection; the host paints a picked
  range with it, and the ground under inline code with the boxes of its words, which leave out the spaces a
  row ends with.
  Files: `src/text/inline.rs`, `src/text/mod.rs`.
  Tests: `crates/host/src/render/tests/primitives.rs`:
  `the_ground_under_code_covers_each_row_it_is_drawn_on`.
- **A selection goes by where a scroll has the text.** gpui takes a view that a scroll only moved from the
  last frame without drawing it (`vendor/gpui`, "A view that draws again keeps the cached views in it that did
  not change"), so the place a text registered as it was drawn is no longer the one it has. A registration keeps
  how far it was taken since (`gpui::DrawnBounds`), and a press on no text finds the nearest one by that. While
  a selection stands, or is being made, its ends, its handles and what it scrolls all go by the texts' places,
  so for that long the window is asked to draw each view where it stands (`Window::draw_in_place_while`).
  What a test observes (`.test_support()`) goes along as the element it wraps does, and tells where that
  element stands now and whether any of it is in sight there: a wrapper that stayed, or that asked as it was
  drawn how much of it is in sight, would have rows of a test drawn on a scroll that no row of the product is.
  A hitbox holds the clip it has in its view beside all that clips it, so the tests make theirs with
  `Hitbox::placeholder`. How much of its box each of these shows is what the element it wraps answers
  (`Element::shows`), so a row that holds one keeps its drawing at another width as it would without.
  Where it lies is told as the ids of all around it (`GlobalElementId::ids`): gpui keeps those as a chain that
  is shared, not as a list.
  Files: `src/text_selection.rs`, `src/a11y_disabled.rs`, `src/test_support.rs`.
  Tests: `crates/host/src/render/tests/out_of_sight.rs`:
  `a_held_finger_selects_the_word_a_scroll_has_there_and_the_rows_draw_while_it_is_selected`.
- **A field goes along with a scroll.** Every block of a page is a field, so one that stayed had every row in
  sight drawn on each notch of a wheel. `TextElement` answers `moves_along`: gpui draws a row
  where it stands before a pointer event reaches it, so a press goes by the bounds the field was drawn at.
  What reads those at any other time adds how far a scroll has taken it since (`InputBaseState::drawn`), as a
  one-line field's runs for a reader do. The field that has the keys is drawn
  wherever it goes, since its input handler tells the platform its place, and one that frames some of its
  words as an edge cuts it, since the frame stays inside what shows. A field of several lines holds a
  `Scrollbar`, also while there is nothing to scroll, and that goes along too, but for one whose thumb is
  held, which goes by its track wherever the pointer is, and one that tells its track (`on_track`). Its box
  is the field's. A one-line field stands in a control, and what a Tab goes by to show a control
  (`reveal_tab_focus.rs`) is asked where that stands and what clips it as the Tab comes: a control that kept
  either as it was drawn had its view drawn wherever an edge around it moved.
  Files: `src/input/base/element.rs`, `src/input/base/state.rs`, `src/input/base/a11y_text.rs`,
  `src/scrollbar.rs`, `src/reveal_tab_focus.rs`.
  Tests: `a_bar_is_not_drawn_for_the_layout_taking_it_elsewhere`, `tab_goes_by_where_a_scroll_took_the_target`,
  `a_held_thumb_keeps_to_the_pointer_as_the_layout_takes_its_bar_elsewhere`;
  `crates/host/src/render/tests/out_of_sight.rs`: `whatever_a_row_holds_goes_with_a_scroll`,
  `a_press_in_a_field_a_scroll_took_along_lands_on_the_letter_that_shows_there`,
  `the_row_that_is_typed_into_goes_with_each_scroll`.
- **A letter being composed is a change.** The published field tells of no `InputEvent::Change` while an input
  method composes, only once the composition ends, so whoever goes by it stood a syllable behind what the field
  shows: in ⌘K Enter chose an agent off a list that was to go with the first letter typed, and a search looked for
  a Korean word without its last syllable. Each edit of the composition is now told as any other is, its
  `InputEditsEvent` with it, and one that marks words as they stand is none. The end of a composition that made any
  is a change as well, with no edit in it where the words stay as they stand (`unmark_text`, a blur, a software
  keyboard's Return), so whoever needs them finished passes over what comes while `is_composing()` and hears the
  end. The text from before a composition, kept to tell of it at its end, is gone.
  Files: `src/input/base/state.rs`.
  Tests: `a_letter_being_composed_is_told_as_it_shows`, `test_unmark_text_notifies_when_clearing_marked_range`,
  `input_edits_event_replays_ime_commit`, and in the app's `src/shell/screens_tests/overlays.rs`:
  `a_syllable_being_composed_is_typed_in_spotlight`.
- **A field tells nobody that it was laid out.** The published field notifies itself from its own prepaint each
  time its box, the size of its text or its caret came out otherwise, for a view that reads the caret as it
  renders. A notify raised in a draw asks for no frame, so such a view read it a frame late; and it marks the
  field and every view around it, so each move of a pane's edge drew every view the composer is in. No view of
  the app reads a field's caret, one that stands by it finds it in its own prepaint
  (`prepaint_caret_geometry`), and a field that grows takes its rows in as it is laid out. So the notify is
  gone, and with it `cursor_layout`, which such a view read.
  Files: `src/input/base/element.rs`, `src/input/base/state.rs`.
  Tests: `crates/host/src/render/tests/gpui_reuse/around.rs`: `a_view_is_kept_around_a_field_given_another_width`.
- **Its tests build without a second gpui or an AV1 encoder.** The published dev-dependencies name `gpui-fast`
  and its platform, and every format of `image`, which the tests only fill with a colour. Every lint and test
  of the workspace would compile them, and the encoder's fuzzing crate has a license `deny.toml` does not
  take. The crate's own test support is behind a feature that `cargo test` does not turn on.
  Files: `Cargo.toml`, `src/lib.rs`.
  Tests: none, the app's test job builds them or does not.
- **Its own lines pass the app's lint.** The app's clippy refuses three things the published source does: a
  condition it would write shorter (`nonminimal_bool`), the `drop` that ends a closure's borrow
  (`drop_non_drop`), and a clone its tests never use again (`redundant_clone`, which the published lint table
  itself denies while three of its own tests do it). The table allows all three, so the source stays upstream's.
  Files: `Cargo.toml`.
  Tests: none, the app's lint reads them or refuses them.
- **Reduced motion is what GPUI's platform says, and is followed.** The published module asks each OS for
  itself: macOS and Windows once, as the app starts, Linux as it changes, and iOS, Android and a browser
  never. It now writes `App::accessibility_preferences` into the flag, and again each time that changes, so
  every platform is heard one way (`vendor/gpui`, "What the person asks of every app reaches the app"). Its own
  readings are gone, and the crates only they used. Windows' is gone with them: the app has no Windows build, and
  one would answer in its platform like the others. The test platform answers for itself, so the rule that a test
  never asks is gone too.
  Files: `src/reduce_motion.rs`, `Cargo.toml`.
  Tests: `the_system_drives_the_flag_until_the_application_sets_it`,
  `a_change_is_followed_once_however_often_the_preference_is_applied`.
- **A text's place in the document has levels.** `TextSelectionRegistration::with_document_order` took one number,
  so whoever numbers the texts of a page numbered every text after a row that grew, and drew them again for it. It
  takes a `DocumentOrder`, numbers compared one level after the other: a part of the page counts its own texts from
  one, under its own place among its neighbours, and a row that grows moves no number outside it. A single number
  still does, for a page of one level.
  Files: `src/text_selection.rs`, `src/lib.rs`.
  Tests: `copied_text_follows_the_levels_of_the_document`.
- **A scroll bar that never hides asks for no draw once its list rests.** The published bar sets the clock it
  fades by whatever its mode, so a bar shown always drew its window again two seconds after each scroll, for
  nothing. The clock is set only for a bar that hides.
  Files: `src/scrollbar.rs`.
  Tests: `a_bar_that_never_hides_asks_for_no_draw_as_the_list_comes_to_rest`.
- **A scroll bar says where its track is.** `Scrollbar::on_track` tells its owner each track that shows as it is
  laid out, with the hitbox a press on it goes by. A bar lies over the end of what it scrolls, so an app whose rows
  a person can drag away needs to know that a drag which begins there is the bar's; the published bar stops the
  press where only its own ancestors hear of it.
  Files: `src/scrollbar.rs`.
  Tests: `crates/host/src/render/tests/carried.rs`: `a_drag_of_the_bar_over_rows_scrolls_them_and_carries_none`.
