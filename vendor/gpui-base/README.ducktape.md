# gpui-base: the UIKit text contract

The app's `[patch.crates-io]` supplies gpui-kit's input implementation by path.
Published sources and the Apache-2.0 license retained.

One change, "input: the UIKit text contract" and its review fixes (`src/input/base/state.rs`,
`src/input/base/element.rs`):

iOS's keyboard is a `UITextInput` client that reads the document back and writes the
selection on every keystroke (the Korean keyboard composes a syllable by inserting the jamo,
reading the field, selecting the syllable, deleting it and re-inserting the composed one;
S0-ios §3.2). `gpui_ios` lets a field take the keyboard only when the handler reports a
length or an editable range; with the length alone and selection writes ignored, Korean
doubled every syllable ("안안안녕"). 0.7.3's `EntityInputHandler for InputBaseState`
implemented none of the four methods the contract names and never notified the platform of
its own edits. Now:

1. `text_length_utf16` is the document's UTF-16 length; `text_input_editable_range` is the
   whole document while the field is editable and `None` when disabled or read-only (so a
   read-only field raises no keyboard).
2. `set_selected_text_range` writes the selection through `set_selected_range`.
3. `selection_bounds_for_range` returns one rectangle per visible line the range crosses,
   from the last layout, so iOS can draw its selection handles and place the candidate bar.
4. `text_input_configuration` returns the `TextInputConfiguration` the host set with
   `InputState::text_input(cfg)` / `set_text_input(cfg, cx)` (gpui's shape: autocorrect,
   autocapitalize, suggestions and the Return key's action). Default: gpui's default, as
   before. The keyboard's keys and secure entry are not here: the host owns them
   (ducktape-host's `Keyboard`) and tells the shell, which tells iOS (`set_keyboard`).
5. The platform-entry handlers (`replace_text_in_range`, on the single- and the multi-line
   path, `replace_and_mark_text_in_range`, `unmark_text`, `set_selected_text_range`) tell the
   platform what they changed before they return (`tell_platform`: a text generation counter
   and the selection against what was last told), so the backend's own filter for edits the
   keyboard made (gpui_ios `native_edit`, set only for the duration of the native call)
   applies and the keyboard's edits are not echoed back to it. The app's own edits (`insert`,
   `replace`, `set_value`, `clean()`: silent replaces) are not told from there, because one
   made inside a native call (a `PressEnter` or `Change` subscriber clearing the field after
   a send) would be dropped as the keyboard's. The element repeats the comparison once per
   frame, outside any native call, and tells the platform about those and every other change
   made outside the handlers (undo, key actions, a programmatic selection move).
6. The software Return key arrives as inserted text `"\n"`, never as an Enter key event
   (S0-ios §3.3). A single-line field treats an inserted text that is only newlines as the
   Enter action (`InputEvent::PressEnter`, gated by `emit_events` like `Change`; a composition
   in flight ends as `unmark_text` ends it, its undo step closed), and strips newlines from
   mixed text as before; the app's own silent replaces (`insert`, `set_value`) are untouched,
   so `set_value("\n")` still clears the field; a multi-line field keeps the newline. A
   hardware Return is the Enter action already: the newline the platform offers after it, in
   the same event, is that key's and not a second `PressEnter` (`return_text_taken`, cleared
   each frame). No
   single-line field ever holds a newline.

A second change, "input: a placeholder colour that outlives the editor style" (the same two
files): `InputBaseState::set_placeholder_color(Option<Hsla>, cx)`, read through
`placeholder_color()` where the element paints the placeholder. gpui-component's `Input` sets
the state's editor style from its theme on every render, so a colour its owner put in the
editor style's `muted_foreground` did not last a frame; this one is kept apart from the
editor style. `None` paints the placeholder in `muted_foreground` as before. ducktape's host
sets it on a touch device, where a placeholder is the design's faint text and not the kit
theme's muted text every desktop field shares. Test:
`a_placeholder_color_outlives_the_editor_style` (`state.rs`). Offered upstream beside the first.

A third change, "input: a padded fill lays out room at its range's ends"
(`src/input/editor/decorations.rs`, `src/input/base/conceal.rs`, `src/input/base/element.rs`,
`src/input/editor/display_map/inline_line.rs`, `src/input/editor/display_map/text_wrapper.rs`):
`TextFill::pad` is room laid out before and after a filled range, so the glyphs beside it
move over instead of the fill covering them; ducktape's host pads inline code with it (a code
range holding a newline, a block's body, gets none). A field holding a padded fill lays its rows
out from pieces, as it does for inline tokens and concealed runs: each end of the range is an
empty piece `pad` wide. `fill_gaps` alone says where each room lies: it travels with what it
borders, the glyph beside it inside the range or the token or concealed piece that end lies on,
and a room inside a piece is none. Wrapping measures that glyph or piece with its room as one
unit, so no row boundary falls between them and the row the layout draws a room on is the row
the wrapper measured it on. The range's start lies before its room (a caret there sits outside
the fill) and its end after it, so the fill, the selection and the caret read one geometry.
`outset` reaches only above and below the glyphs; the fill spans the room sideways. Tests: ducktape's host
`inline_code_in_a_field_has_room_laid_out_at_its_sides` and
`a_code_block_body_in_a_field_lays_out_no_room` (`crates/host/src/render/tests/inputs.rs`),
since this crate's own tests do not build in the app's workspace.

A fourth change, "input: an auto-grow field grows with its wrap" (`src/input/base/element.rs`):
when layout rewraps a field because its wrap width or wrapping indent changed, an auto-growing
field takes its rows again from the rewrapped lines, as `set_input_bounds` already does for a
resize. Before, a field switched from no wrap to wrap in place (`set_soft_wrap(true)`) rewrapped
its lines but kept the height of its unwrapped rows. ducktape's host switches a field's wrap
from the view's `white-space`. Test: ducktape's host
`a_nowrap_field_keeps_each_line_whole_inside_its_box` (`crates/host/src/render/tests/inputs.rs`).

A fifth change, "input: geometry in the drawn string's offsets" (`src/input/base/state.rs`,
`src/input/base/element.rs`): a masked field draws one `MASK_CHAR` per character, so a text
offset and its place in the drawn string differ. `InputBaseState::drawn_offset` and
`offset_from_drawn` are the one mapping between them: the paint (carets, selections, the IME
underline, each visible line's start) and the platform's geometry answers (`bounds_for_range`,
`selection_bounds_for_range`, `character_index_for_point`) all go through it. Before, the geometry
answers placed a text offset in the bullet string, so iOS drew a secret field's caret a third of
the way along. Test: ducktape's host `a_secret_field_answers_each_caret_after_its_own_mask`
(`crates/host/src/render/tests/inputs.rs`).

A sixth change, "input: the window picks the scroller" (`src/input/base/state.rs`,
`src/input/base/element.rs`): a field no longer stops a scroll from reaching the areas around it.
It offers itself to the window from its capture-phase listener (`InputBaseState::scroll_offer`,
gpui's `Window::offer_scroll` in ducktape's `vendor/gpui-pre`) and scrolls only by the part of a
gesture the window gives it (`Window::scroll_take`), so a page and a field in it never split one
gesture. gpui-base's own bounce areas (`ScrollBounce` with `scroll_wheel`) scroll in the capture
phase, before the window picks, and stand aside for an area inside them that claims the scroll
(`scroll_bounce::claim_scroll`); the field still claims there when it scrolls along the event's
main axis, as it did.
Not offered upstream: it needs the window's gesture, which only ducktape's gpui-pre has.

A seventh change, "input: a point means the offset the pointer resolves it to"
(`src/input/base/state.rs`, `src/input/editor/display_map/text_wrapper.rs`,
`src/input/editor/display_map/inline_line.rs`): the platform's
`character_index_for_point` answers through `InputBaseState::index_for_mouse_position`, the one
walk from a point to a text offset, which the pointer already uses. Before, it walked the rows on
its own: it tested every row at the first row's height and answered nothing past a row's last
glyph or outside the field, so iOS's `closestPositionToPoint:` (the keyboard's space-bar trackpad,
a hardware keyboard's up and down arrows) left the caret where it was or put it on another row.
That walk's `LineLayout::index_for_position` and `InputLine::index_for_x` are gone with it. Tests:
`a_point_on_any_row_of_a_textarea_answers_the_caret_drawn_there` and
`a_point_on_a_one_line_field_answers_the_caret_drawn_there` (`src/input/base/state.rs`).

An eighth change, "input: the caret is drawn here under the OS's touch editing"
(`src/input/base/state.rs`): `leave_touch_editing_to_os` no longer turns the caret off. Under it
the field draws its caret while nothing is selected, as it does on the desktop, and still draws no
selection or handle. UIKit kept its caret at the place it last asked for, and nothing tells it when
the text moves later: the keyboard's own edits are not told to the input delegate, because the
Korean keyboard restarts composing on those notices. So the caret UIKit drew stayed behind whenever
the text moved after it asked (the field growing a row, moving with the keyboard, redrawing). A
caret laid out in the frame that lays out the text cannot trail it; ducktape's gpui_ios makes
UIKit's own caret clear (`insertionPointColor`). Test: ducktape's host
`under_ios_the_field_draws_its_caret_where_it_lays_out_the_text`
(`crates/host/src/render/tests/inputs.rs`).

A ninth change, "input: the window plays the caret's blink" (`src/input/base/blink_cursor.rs`,
`src/input/base/element.rs`, `src/input/base/state.rs`): the published `BlinkCursor` told its
input twice a second from a timer, so a window with a caret in it re-rendered and laid out the
view around the field for as long as it stood there. Now it holds the moment the carets last came
to rest, and each caret is painted under a stepped `Window::with_motion`: 500ms shown, 500ms
hidden, 300ms more after a key, as before, and no view is told as it blinks. Reduce Motion does
not hold it, as before. Test: ducktape's host `a_caret_blinks_and_its_view_renders_nothing`
(`crates/host/src/render/tests/inputs.rs`). `OtpState::cursor_visible` answers while the field has
the keys, with no blink: its caret is the caller's own box, and ducktape draws none. Not offered
upstream: it needs the scene's motions, which only ducktape's
gpui-pre has.

A tenth change, "scroll areas keep the executor's time" (`src/event.rs`, `src/scroll_bounce.rs`,
`src/scrollable_mask.rs`): the axis lock (`OngoingScrollExt::lock_axis`) and a stretched edge's
return read the machine's clock, while the rest of `ScrollBounce` read `BackgroundExecutor::now`. A
gesture ends when 28 ms pass between two events, so a test on a busy machine saw one swipe as two.
Now both read the executor's clock, the real one in an app and the test scheduler's in a test
(`lock_axis_in`). `lock_axis` keeps its published shape because the published gpui-component's
carousel is built against this copy and calls it; it is deprecated, so a use in our own code is a
warning. Tests: `horizontal_mask_ends_a_gesture_after_a_pause` and
`a_released_edge_returns_by_the_executors_clock`.

An eleventh change, "scrollbar: a tap goes to what lies under the bar" (`src/scrollbar.rs`): a press
on a shown bar moves the list there and goes no further, which is right for a pointer. Under a
finger the bar lies over the rows and shows for a moment after each scroll, so a tap near the edge
jumped the list in place of pressing the row. Now a press that came from a touch
(`Window::last_input_was_touch`) is left to the row; a finger still takes the thumb by dragging it
(`TouchDragEvent`). Test: ducktape's host
`where_a_finger_scrolls_the_rows_take_the_lists_whole_width_and_a_tap_under_the_bar`
(`crates/host/src/render/tests/variable_list.rs`).

Besides the source files these changes name and this README, `diff -rq` against the archive lists
`examples/ios-input/` (four files): the on-target probe, gpui-base's `Input` (or, with
`PROBE_TEXTAREA` set, its multi-line `Textarea`) under gpui_ios on the simulator, which the
wasm-mobile Korean and Japanese flows (`lanes/P/maestro`) type into; not part of the upstream
patch.

Drop this vendored copy when the published crate carries the same.

## Popup rooms

`Positioner` places and clamps a popup inside the window's viewport, unless its
trigger lies inside a `PopupRoom`. Then the innermost room's bounds take the
viewport's place, both for choosing the side and for clamping. A screen wraps the
scrolling body that sits between fixed bars (the launcher's body, above its footer)
in a room. A popup opened from that body then flips upward when the body has no
space below the trigger, and never covers the bar. A room is read only while the
frame prepaints its deferred popups: it registers in prepaint and leaves in paint.
