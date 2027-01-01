# gpui, ours

The GPUI core is outside the app's workspace: as a member, every optional feature it has would
resolve, and its hot reload's and stacker's crates would enter `Cargo.lock`. It is a workspace of its
own, with a lock of its own, and `.forge/workflows/lint.toml` runs its own tests on each head of a
change that touches it. The tests named below are the host's and the shell's, but where a line says
otherwise.

Published sources and the Apache-2.0 license retained.

## Changes

- **A part can repaint text where it stands now.** `TextLayout::paint_foreground_shifted` moves the
  glyphs and decorations by the same distance as the part since prepaint, leaving the shared layout
  where it was measured. The host uses it for the light passing over words.
  Files: `src/elements/text.rs`.
  Tests: `crates/host/src/render/text/light/tests.rs`:
  `a_light_keeps_its_words_when_the_answer_above_grows_a_line`.
- **Its own tests build and hold here.** The published archive leaves out the workspace its tests are
  built in and two fonts they read: IBM Plex Sans is the app's own, Lilex stands in `test_fonts/` with
  its license. Three of them held what ours does otherwise: `test_cached_reuse_keeps_entity_subscriptions`
  waited for the window to be drawn as a leaf changes that only a kept view read, which draws nothing
  here, `test_fully_visible_bounds_preserve_layout_viewport` for one as the insets change, which here
  draws only a view that asked for them, and the randomized tree's model kept state for what a hidden box
  holds, which is not built here.
  Files: `Cargo.toml`, `src/app/test_context.rs`, `src/elements/deferred.rs`, `src/elements/div.rs`,
  `src/randomized_element_tree.rs`, `src/svg_renderer.rs`, `src/window.rs`, `test_fonts/`.
  Tests: `test_cached_reuse_keeps_entity_subscriptions`, `fix_generic_font_families_monospace_resolves_to_lilex`.
- **Assistive technology scrolls, and presses what is out of sight.** The published crate answers a
  `Click` it has no listener for with a press at the middle of the node, wherever that is, so one on a
  row scrolled away lands on what stands there, or nowhere; it answers no scroll at all, and its lists
  tell of the rows in sight and no others, so a reader stops at the last of them. Here:
  - A scroller is a node of the accessibility tree, `Role::GenericContainer` with `clips_children` and
    the box it shows its content in, around what stands in it (`Window::with_scroller`, so each kind of
    scroller has one, whatever role its element has or lacks). AccessKit's own filter leaves that role
    out of what a platform tells, so a list's rows are still its own there. Every other node keeps its
    whole box, clipped or not.
  - Each node is held with the innermost scroller around it (`Placed`), and
    `src/window/a11y_scroll.rs` answers for any of them: `ScrollIntoView` moves every scroller around it
    the least that shows it, and nothing when it is in sight; `ScrollToPoint` puts it at a point;
    `ScrollUp` and its three siblings turn a page of the innermost scroller with room that way.
  - A `Click` with no listener is a press on that node and on nothing else. Each node is held with the
    hitbox that takes its presses, and the press goes to the middle of what shows of it, or of the
    largest part of that which nothing in front keeps presses from (`Frame::pressed_at`). A node of
    which nothing shows is brought into sight first; one that is covered whole gets no press, nor does
    what covers it. Words in a button are pressed where they are, and the button hears it.
  - Several of these can come between two frames. A window that waits to be drawn is drawn before each,
    so all of them start from where things are.
  - Each of these is a `ScrollEvent` as a wheel over that scroller sends one, meant for it alone
    (`ScrollGesture::meant_for`): whatever lies over the scroller does not stop it, the scrollers inside
    it do not take it, and the gesture a finger has under way goes on.
  - While assistive technology listens, `list` and `uniform_list` lay out one row more on either side of
    those in sight, for it to ask into view.
  - The browser has all of it: the tree and its actions were compiled out for wasm.

  A new kind of scroller prepaints what it scrolls in `Window::with_scroller` and offers itself for
  each scroll; both are all this needs of it.
  Files: `src/window.rs`, `src/window/a11y.rs`, `src/window/a11y_scroll.rs`, `src/scroll_gesture.rs`,
  `src/element.rs`, `src/elements/div.rs`, `src/elements/list.rs`, `src/elements/uniform_list.rs`.
  Tests: `crates/host/src/render/tests/reader_scroll.rs`:
  `a_reader_goes_from_row_to_row_past_the_edge_of_every_scroller`,
  `a_reader_is_told_of_every_scroller_and_of_the_box_it_shows_its_rows_in`,
  `a_press_on_a_row_out_of_sight_is_that_rows`, `a_press_on_a_row_in_sight_moves_nothing`,
  `what_a_reader_asks_goes_on_from_what_it_asked_just_before`,
  `a_press_lands_on_the_part_of_a_button_that_shows`,
  `a_press_never_lands_on_what_lies_over_the_button_it_is_for`,
  `a_row_in_a_scroller_out_of_sight_brings_both`,
  `a_row_goes_to_the_edge_or_the_point_a_reader_names`,
  `a_page_moves_the_innermost_scroller_with_room_that_way`,
  `a_reader_scrolls_what_something_lies_over`.
- **The window owns each scroll gesture.** The published scrollers (`div`'s `overflow_scroll`,
  `list`) each take their own share of every `ScrollEvent` under the pointer, so one wheel turn or
  trackpad swipe moves a page and the table inside it at once. Here each scroller offers itself from
  its capture-phase listener (`Window::offer_scroll`, a `ScrollOffer`: its `ScrollTargetId`, top, axes,
  offset, reach), the window picks one scroller and one axis when the gesture's first movement
  arrives (`scroll_gesture.rs`), and only that scroller moves, by `Window::scroll_take` in its
  bubble-phase listener. A gesture runs from `TouchPhase::Started` to
  `Ended` or `Cancelled`, through a touch fling's momentum; an event with no phase (a wheel notch,
  a Mac fling, X11, the web) is a gesture of its own. The pick: along the gesture's main axis,
  the innermost scroller with room that way, else the innermost along that axis; with none, the
  innermost one-axis scroller across it with room that does not `restrict_scroll_to_axis` takes it
  across.
  A trackpad's gesture that runs its scroller to its end goes on, from the next movement, in the next
  one around it that has room along the same axis, so nobody lifts a finger or moves the pointer to
  scroll past a box. It goes outward alone: what a moving page brings under the pointer never takes the
  gesture. A finger's gesture stays with the one scroller it took, as the phones' own do, since where its
  glide comes to rest is settled for that one, and the next drag there moves the one around it. A pan is
  no scroller to go on in, nor one to leave.
  Room of half a pixel or less is none: a scroller adds its offset and its reach up apart, so at a scale
  such as 1.5 one that stands at its end can say it has a thousandth of a pixel left, and it kept every
  turn of the wheel for that.
  The published per-element axis lock (`OngoingScroll` in `div`) is gone from `div`; `OngoingScroll`
  itself stays for gpui-base's own areas, which give it the executor's time (`filter_at`, public
  here). A region beside a scroller that scrolls it (a scroll bar's gutter) offers the scroller's own
  `ScrollTargetId` (`ScrollHandle::scroll_target`, `UniformListScrollHandle::scroll_target`,
  `ListState::scroll_target`), so the scroller itself moves and nothing else does.
  A box can lead a scroller that stands in it, as a post leads the thread open under it
  (`Window::lead_scroll`, from the box's own capture-phase listener). A wheel or a trackpad that goes up
  over that scroller moves what is around it first, until the start of the box is in sight, and then the
  scroller. The way there ends where the scroller would go from under the pointer, so of a box too tall to
  stand over the pointer the part next to the scroller is brought, and the scroller can always be reached.
  An event that goes past the way is parted between the two (`ScrollTake::UpTo`, `ScrollTake::Past`), so a
  swipe and its fading momentum cross over with nothing lost and nothing taken twice. Nothing is ever set
  to a place: the scrollers move by what the event gives and no more. Several events can come between two
  frames, and where the box is is known of the frame on screen, so the gesture counts what it has brought
  since that one, whether the window was drawn whole for it or in parts. A scroller with no room up leaves
  the gesture to what is around it as any does, going down is as it was, and a finger's gesture stays with
  the one scroller it took.
  An element that a sideways drag moves though it scrolls nothing (a row pulled aside) contends the
  same way with `on_pan` and its `PanWay`, so a pull is never split with the list around it or a
  block that scrolls inside it, and it hears only its own, `Started` first: the window's gesture can
  have started before without moving, when a finger catches a glide. A finger that lands while a
  pan's own glide goes on catches nothing (`ScrollOffer::pans`), so it can tap, and so does one that
  lands after a flick its scroller had no room for, or has none left for: what lies under it is at rest
  (`ScrollGesture::can_be_caught`).
  A sheet contends so too, by `PanWay::Down` and, while it can still grow, `PanWay::UpOrDown`: a finger
  alone pulls it (a wheel or a trackpad scrolls what is in it), and what scrolls inside it hands a pull
  down over once it stands at its start. One that can grow takes a pull up before a scroller inside that
  stands at its start (`ScrollOffer::grows`), as UIKit's sheet grows to its next detent before its list
  scrolls. A page of a view pulled down from its start (`Pans::Down`) contends by the same `PanWay::Down`.
  `Window::is_scrolled_by_a_gesture`, asked while an element is prepainted, says whether a gesture
  or its glide is moving a scroller around that element up or down, and so tells what a finger moved
  from what the program did; `div`, `list` and `uniform_list` say what stands in them
  (`Window::with_scroller`).
  Files: `src/scroll_gesture.rs`, `src/gpui.rs`, `src/window.rs`, `src/elements/div.rs`,
  `src/elements/list.rs`, `src/elements/uniform_list.rs`, `src/gestures.rs`.
  Tests: `crates/host/src/render/tests/axis_lock.rs`:
  `a_wheel_notch_over_a_wide_block_moves_the_list_and_not_the_block`,
  `an_upright_trackpad_gesture_keeps_the_list_when_it_drifts_sideways`,
  `a_wheel_notch_over_a_lone_wide_block_moves_it_sideways`,
  `a_sideways_swipe_past_the_end_of_a_block_leaves_the_list_still`,
  `crates/host/src/render/tests/nested_scroll.rs`:
  `one_swipe_goes_on_from_each_scroller_into_the_one_around_it`,
  `a_swipe_the_room_took_leaves_the_thread_that_comes_under_it_still`,
  `a_turn_of_the_wheel_over_a_list_at_its_end_moves_the_one_around_it`,
  `a_finger_keeps_the_scroller_it_took_and_the_next_one_moves_the_one_around_it`,
  `a_wheel_that_turns_a_strip_sideways_goes_on_in_the_strip_around_it`,
  `a_swipe_that_turns_a_strip_goes_on_only_in_one_that_lets_itself_be_turned`,
  `a_canvas_at_its_end_hands_what_is_around_it_one_axis`,
  `a_wheel_over_a_full_field_leaves_the_list_around_it_still`,
  `a_swipe_over_a_field_at_its_end_goes_on_in_the_list_around_it`,
  `a_swipe_up_over_a_thread_brings_its_post_into_sight_and_goes_on_in_the_thread`,
  `a_swipe_down_over_a_thread_moves_the_thread_wherever_its_post_is`,
  `a_swipe_that_turns_back_before_the_post_is_in_sight_stays_with_the_room`,
  `steps_that_come_between_two_frames_bring_the_post_no_further_than_into_sight`,
  `a_swipe_shown_by_the_room_drawn_alone_brings_the_post_all_the_way`,
  `a_turn_of_the_wheel_over_a_thread_brings_its_post_into_sight_first`,
  `of_a_post_too_tall_to_stand_over_the_pointer_its_end_is_brought`,
  `a_thread_that_shows_all_its_replies_leaves_every_swipe_to_the_room`,
  `a_swipe_the_room_took_brings_no_post_and_goes_on_in_no_thread`,
  `a_finger_over_a_thread_moves_the_thread_wherever_its_post_is`,
  `crates/host/src/render/tests/named_scroller.rs`:
  `a_wheel_up_over_rows_brings_the_start_of_the_box_that_leads_them_first`,
  `crates/host/src/render/tests/embedded.rs`:
  `one_swipe_over_a_framed_list_goes_on_in_the_page_around_it`,
  `crates/host/src/render/tests/uniform_list.rs`: `the_wheel_over_the_bars_gutter_scrolls_the_list`,
  `crates/host/src/render/tests/pans.rs`:
  `a_pull_its_way_is_the_rows_and_comes_with_no_part_up_or_down`,
  `a_scroll_down_the_list_over_the_row_never_reaches_the_view`,
  `a_drag_the_block_inside_scrolls_by_moves_the_block_and_not_the_row`,
  `a_swipe_past_the_end_of_the_block_inside_pulls_no_row`,
  `a_pull_by_the_finger_that_caught_a_glide_starts_as_any_other`,
  `a_finger_that_lands_while_a_pulls_glide_goes_on_can_tap`,
  `a_finger_that_lands_after_a_swipe_a_list_had_no_room_for_can_tap`,
  `a_finger_pulls_a_page_down_from_the_start_of_its_list_and_back_up`,
  `a_scroll_that_comes_to_the_start_of_the_list_pulls_no_page`, `a_wheel_pulls_no_page_down`,
  `a_node_that_names_no_way_hears_every_scroll_over_it`, `crates/host/src/render/tests/detents.rs`:
  `each_row_that_passes_the_top_edge_under_a_finger_clicks_once_either_way`,
  `a_list_the_program_scrolls_clicks_nothing`,
  `a_list_the_program_scrolls_under_a_finger_that_pulls_a_row_aside_clicks_nothing`,
  `a_list_at_its_end_clicks_nothing_for_the_finger_that_moves_it_no_further`,
  `a_row_no_view_marked_and_a_pointers_scroll_click_nothing`,
  `crates/host/src/render/tests/sheet/touch.rs`: `a_list_at_its_top_hands_its_pull_to_the_sheet`,
  `the_title_row_moves_the_sheet_and_a_button_in_it_still_presses`.
- **What a finger threw is told as it lets go.** The published recognizer keeps a finger's speed to
  itself, for the glide it plays after a scroll, and leaves a `TouchDragEvent` with none; so each element
  that is let go of in motion measured a speed of its own from the moves it heard, and a flick shorter
  than its sample read as standing still. `Window::touch_throw`, read at the `Ended` of a finger's
  `ScrollEvent` or `TouchDragEvent`, says the speed the recognizer took for it and how much further a
  scroller thrown so fast would go (`TouchThrow`), by the same tracker and the same `ScrollPhysics` for
  both; it is `None` for a finger that had stopped first. The recognizer tells time by
  `BackgroundExecutor::now`, as the animations do, so a test throws at the speed it means with
  `advance_clock`.
  Files: `src/gestures.rs`, `src/window.rs`.
  Tests: `crates/host/src/render/tests/sheet/touch.rs`:
  `a_short_flick_goes_the_way_it_was_thrown`,
  `a_finger_that_stops_before_it_lets_go_throws_nothing`.
- **A finger's scroll comes to rest where its scroller rests.** `ScrollHandle::set_first_rest` names
  how far from its start a scroller first rests: at its start or that far, never between (the host's
  title row, which is under the shell's bar or in it). When a finger leaves it between the two, or what
  it flung would end there, the window hands the recognizer the way that is left
  (`ScrollGesture::settles_by`) and the same momentum brings it, over at least `SETTLE_DURATION`: one
  motion, not a glide and then a second one. A scroller that scrolls at all can go that far, so a page a
  little longer than its box, or one that shrinks, still rests at one of the two. A wheel or a trackpad,
  whose system glides for it, settles nothing.
  Files: `src/scroll_gesture.rs`, `src/gestures.rs`, `src/window.rs`, `src/elements/div.rs`,
  `src/elements/list.rs`.
  Tests: `crates/host/src/render/tests/stays.rs`:
  `a_finger_never_leaves_the_title_between_its_two_places`,
  `a_page_a_little_longer_than_the_screen_takes_its_title_all_the_way`.
- **A list builds the items in sight and no others.** The published list measures those within its
  overdraw on both sides at each layout: it builds each for its height alone, drops it, and builds it
  again once it is in sight. It scrolls no further than the items it has measured, so what a turn of the
  wheel had over was lost, and with no overdraw one whose items end on its edge stopped there. Here a
  scroll that comes to items nobody measured leaves the rest of its way to the next layout (`Left`),
  which builds them as it goes over them (`settle_scroll`, `walked`) and shows those it built
  (`ItemBuilder`). `scroll_to_reveal_item` waits for the layout in the same way where a height on its
  way is not known. A scroll of a view or more leaves nothing in sight of what was, so it goes by the
  heights the bar takes (`scroll_from`), and no layout has more than a view of items to measure on its
  way. The overdraw is told to the list's owner instead (`List::on_items_near`), who gets the items
  within it ready; none is told while no item has a height, as nothing says how far one is. A list as
  tall as its items (`ListSizingBehavior::Infer`) measures that far still, since its height is theirs.
  One item out of sight is built as well, the one somebody types in, which the list's owner names
  (`ListState::keeps`): a field nothing draws hears no key, and a phone's keyboard, which took the
  room the item stood in, went again as it came. It is laid out where it stands and not after those in
  sight, as the published list has one that says it holds the focus, so a request of its field to be
  shown takes the list the right way. The `uniform_list` has no such item, as no field stands in one.
  Files: `src/elements/list.rs`.
  Tests: `crates/host/src/render/tests/variable_list.rs`:
  `a_row_is_built_once_when_it_comes_in_sight_and_none_past_it`,
  `a_turn_of_the_wheel_goes_its_whole_way_over_rows_nobody_measured`,
  `a_row_asked_for_by_its_place_is_shown_whole_though_nobody_measured_it`,
  `a_list_sized_by_its_rows_asks_for_those_near_and_not_for_all`,
  `a_list_reaches_its_last_row_under_the_wheel`; `crates/host/src/render/tests/field_reveal.rs`:
  `a_keyboard_that_takes_the_place_of_the_line_typed_in_brings_the_line_above_it`,
  `what_is_typed_in_a_line_scrolled_out_of_sight_is_written`.
- **What holds the pointer is alone hovered.** The published `Window::capture_pointer` has one hitbox
  count as hovered beside whatever lies under the pointer, so what a drag passes over lights up and
  hears of it, and a captured element that is drawn again has another hitbox and holds nothing. Here
  the hit test itself knows who holds the pointer (`HitTest::of`): that one alone is hovered, whatever
  covers it and wherever the pointer is, so no view draws and no listener hears for what is passed
  over, a native view under the pointer among them. A scroll still goes to what lies there. The hold
  ends as the button is up, also where that was seen by no listener and only the next move says so, and
  an element that is drawn again while it holds captures again as it is prepainted. The host's divider
  holds the pointer so (`crates/host/src/render/sensors.rs`), as the pointer is always ahead of the
  line that is drawn after it.
  Files: `src/window.rs`, `src/window/alone.rs`, `src/window/reuse.rs`, `src/window/a11y_scroll.rs`,
  `src/window/native_view.rs`.
  Tests: `crates/host/src/render/tests/grip.rs`:
  `what_a_divider_is_dragged_over_neither_lights_up_nor_hears_of_it`.
- **A list measures the items it has not laid out a view ahead per frame, while its owner asks.** The
  published list counts an item it has not measured as no height, unless its owner gave every item one
  uniform hint up front, and its `measure_all` gets the whole reach by laying out every item in one
  frame, again at each new width. `ListState::set_measures_ahead` makes each prepaint, after the items
  it lays out, measure the items not measured yet in order (`ListItemSummary::has_unmeasured` finds
  them, never a walk of every item) until those it measured fill the list's height, and ask for another
  frame while any is left (`StateInner::measure_ahead`), but for the first drawing at a width, as
  somebody waits for that one: the list has just come, or an edge beside it is dragged. While the
  pointer is held none is measured past those in sight, as the edge comes to another width, by which no
  height would last; `Window::is_pointer_held` has the list drawn, and so the rest measured, once it is
  let go. A new width keeps each item's last height as its hint until it is measured again. The host's
  List node asks when the view sent every row.
  Files: `src/elements/list.rs`.
  Tests: `crates/host/src/render/tests/variable_list.rs`:
  `a_list_holding_every_row_measures_a_view_ahead_each_frame_until_it_reaches_its_height`,
  `a_list_first_draws_what_is_in_sight_and_one_holding_every_row_then_measures_the_others`,
  `a_list_at_a_new_width_draws_what_is_in_sight_and_measures_the_others_once_its_edge_is_let_go`.
- **A list's bar counts the items nobody measured, and the list's padding.** The published list counts
  an item it has not measured as no height, so the bar of a long list stands nearly as tall as the
  list, and dragged to its foot it ends at the last item measured; its padding is left out of how far
  the bar goes. Here what the bar and the keys read and set (`max_offset_for_scrollbar`,
  `scroll_px_offset_for_scrollbar`, `set_offset_from_scrollbar`, `KeyScrolled`) counts each such item
  as tall as those with a known height are on average (`ListItemSummary::unknown_heights`,
  `HeightWith`); a drag keeps the average it began with, so the thumb stays under the pointer, and
  the bar at its end takes the list to its last item. The items measured are then no longer one run
  from an end of the list, so what moves a list from where it stands (`walked`, for the wheel and
  `scroll_by`) goes over the items next to it and never by a sum of heights over the whole list; what
  asks whether a list stands at its end asks the items below it (`known_below`). A list sent to its end
  answers that end at once (`scroll_px_offset_for_scrollbar`), where the published one answers the
  height of all its items until the next layout, so who moves a list and reads back where it stands is
  told a place it can stand at.
  Files: `src/elements/list.rs`.
  Tests: `crates/host/src/render/tests/variable_list.rs`:
  `the_bar_of_a_long_list_counts_the_rows_nobody_measured_and_a_drag_to_its_foot_lands_there`,
  `after_the_bar_takes_a_list_over_rows_nobody_measured_the_wheel_moves_it_from_where_it_stands`,
  `crates/host/src/render/tests/shown_through.rs`:
  `what_holds_a_list_that_goes_to_its_end_for_the_reply_goes_along_by_where_that_end_is`.
- **A list paused at its end stays where it is as an item grows.** The published `pause_following_tail`
  leaves the list on the anchor it had, and a list that rests at its end has that end for one, so the
  next layout went to the end again; it also follows again as soon as a layout finds it there, which the
  first frame of an item that opens over time does. Here a pause keeps the item the view begins with
  (`rested_at`), and the list stays on it until it has left the end and is back there
  (`FollowState::HeldAtTheEnd`). A new item after the last is followed as ever once a layout found the
  list still at its end, and so is the end as the view itself gets shorter, a keyboard or a field taking
  room from it: `is_following_tail` answers true meanwhile. A field that opens with the press that paused
  the list takes its room in that first layout, and is what the pause is for. A list shorter than its view
  fills it first.
  Whether a list stands at its end is judged as it is prepainted, in the height it has, never in the
  pass that sizes a list as tall as its items, which still has the height before.
  Files: `src/elements/list.rs`.
  Tests: `crates/host/src/render/tests/moves.rs`:
  `what_opens_in_a_list_paused_at_its_end_stands_still_and_grows_down`,
  `a_short_list_paused_at_its_end_fills_its_view_and_no_more`,
  `a_list_as_tall_as_its_rows_paused_at_its_end_grows_down_past_its_cap`,
  `a_short_list_paused_at_its_end_keeps_it_as_its_view_gets_shorter`,
  `a_list_paused_at_its_end_goes_on_to_a_row_that_comes`,
  `a_list_paused_with_what_makes_its_view_shorter_stays_on_what_was_read`.
- **A list shows what an item opened, from its head.** The published `prepaint_items` answers an
  `request_autoscroll` by the edges of the list and not of its padding, shows the foot of what is taller
  than the view, and leaves a list that follows its last item at its end, where the head of an item that
  grows goes out at the top. Here what is asked for is shown all of it or its start, inside the padding
  (`to_be_shown`), and a list that follows its last item goes there too and follows on where that is its
  end (`FollowState::goes_where_it_is_asked`). `ListState::scroll_to_reveal_items` shows several items so,
  by the least the list can go down, measuring those on the way as `scroll_to_reveal_item` does.
  `ListState::room_for_items` says where items stand inside the padding, which `bounds_for_item` leaves
  out, and `goes_to_its_end` whether the next layout takes the list there.
  Files: `src/elements/list.rs`.
  Tests: `crates/host/src/render/tests/unfolds.rs`:
  `a_list_at_its_end_never_takes_the_head_of_what_opens_out_of_sight`,
  `a_list_at_its_end_keeps_it_as_its_last_entry_opens`,
  `an_entry_low_in_a_list_opens_into_sight`,
  `a_folder_low_in_a_list_opens_its_rows_into_sight`,
  `a_folder_opened_in_a_list_at_its_end_keeps_its_head_in_sight`,
  `a_control_in_a_list_stays_under_the_press_as_what_was_open_above_it_closes`.
- **A wheel moves a list from where the list stands.** The published list goes from the top it drew by all
  the wheel turned since, so items spliced in above between that drawing and a turn made the kept index
  name another item, and a list sent elsewhere came back. A reader who scrolls up to where older items are
  fetched met both: the list jumped to the top of the page that had come. Here each turn goes from the
  list's own anchor, which a splice takes along, with what the turn before it left to go. A list that rests
  at its end has that end for its anchor, so it keeps where its view began at the last layout
  (`rested_at`), which a splice takes along too.
  Files: `src/elements/list.rs`.
  Tests: `crates/host/src/render/tests/variable_list.rs`:
  `the_wheel_goes_on_from_the_row_in_sight_as_older_rows_come`,
  `the_wheel_leaves_the_end_from_what_is_in_sight_as_a_row_comes`.
- **A finger that was held is no tap because the thread was busy.** A long press is offered by a timer, and a
  busy main thread is handed the finger's lift before the timer it was kept from, so a hold clicked what it
  was on. A touch says how long ago the platform took it (`TouchEvent::waited`), the recognizer goes by that
  time, and a finger that had been down for a long press by the time it next moved or lifted is offered one
  first (`offer_long_press_before`). Two events handed on together no longer look like one moment either, so
  the speed of a flick and the pause between two taps are the finger's own. The timer still counts from when
  the press was handed on: a lift that waits behind it is heard first, and a late tap stays a tap.
  Files: `src/interactive.rs`, `src/gestures.rs`, `src/window.rs`.
  Tests: `a_finger_held_while_the_thread_was_busy_is_offered_its_long_press`,
  `a_tap_handed_on_late_is_still_a_tap`; `crates/host/src/render/tests/long_press.rs`:
  `a_hold_is_a_hold_though_the_app_was_busy_as_the_finger_lifted`.
- **A view that draws again keeps the cached views in it that did not change.** The published crate
  reuses a cached view only while nothing around it draws: a view that draws again sets the window
  refreshing for as long as it does, so one changed row lays out and paints its whole pane. Here one
  rule holds for every cached view (`window/reuse.rs`): it draws again when it was marked, or a view in
  it that is not drawn alone (A part of the window is drawn and shown with nothing around it), or when what it took from around it moved (its bounds, a content mask that cut it, text style, rem size,
  opacity, transform, or the hitbox of a group it asked for, also where there was none) otherwise than
  by a move or a size to be shown at that nothing in it has to be drawn for, and is taken from the last frame if not, whatever its
  parent did: whole, or around the views in it where one of those moved so and it did not. Each view
  compares the text style around it in every frame, so the window's stack holds the whole style at each
  place (`Window::shared_text_style`) and not what refines the one before it.
  - Its records are kept as ranges from the start of the cached view around it (`Around::Window`,
    `View`, `Deferred`), so a view replayed whole carries those in it with nothing to move. One found
    under another view than last frame draws. A deferred element has no identity of its own from frame
    to frame, so each drawing of one has a number (`DeferredId`), which it keeps while it is taken
    whole. What lies in it names the drawing it was in, and is found by where the last frame put that
    one.
  - A view that only moved (`LastDrawing::moves_to`), by a scroll or as the layout has it elsewhere, is
    taken whole where it is now, as long as nobody could tell it from one drawn there. So a column of
    one width in the middle of a pane is not drawn as an edge of that pane is dragged. That it only
    moved needs that all it takes from around it stood, its size too unless nothing shows that, and
    that nothing transforms it. Two more things tell where the layout has it
    (`LastDrawing::is_laid_alike`). What asks `Window::laid_at`, as a declared motion does to know a new
    place from a scroll, has the view it is in drawn once the layout moves that. The answer is the place
    in the layout of the window also in a view that no longer fits the layout it kept and is laid out by
    itself: that lies where the layout around it has the view (`Window::lays_apart`), or a row in it would
    slide by the way from the view's corner to the window's. And each edge is snapped
    to a device pixel by where the layout has it, so a view that comes to lie another part of a pixel off
    is gone through box by box, as one of another size is (`Window::fit`), if an edge in it lies at other
    than whole pixels from its own that way (`Window::takes_in_edges`): down for one that moved down,
    across for one that moved across. Then
    there are two cases, and a view that is in neither draws. Both go by the box the view reaches: its
    own bounds and those of every element and hitbox in it, also of one with no area, which may ask as it
    draws whether it is in sight, and all it painted, what was clipped away too, and each letter a line
    did not paint as it stood outside the content mask (`Window::reaches_unpainted`).
    - Nothing of it is in sight (`is_unseen`): not where it was drawn, not where it is now, nor
      between them. Every place its records tell is then one that nobody sees or points at, on the
      side it left by. A group's hitbox may be another, as nobody sees what that changes. A view that
      was not drawn whole holds only what its own clip let through, so it has to be out of that one,
      as it was and as it is, not only out of sight: a scroller in a row that is cut now shows it once
      the row is moved, and nobody asks it again.
    - Its drawing holds all of it (`LastDrawing::holds_all`), so what clips it from outside can clip
      it where it is now as it would one drawn there, wherever an edge cuts it. What it painted, with
      the clips in it, is held as it was painted and shown that far from there (`Placed`), its
      hitboxes are moved by the distance (`Hitbox::moved`), and it is clipped where it is taken by what
      clips the view there. That may be another clip than the one it was drawn in (`DrawnIn::cuts_as`):
      along each axis the old one took nothing from the drawing, or the new one lies as far from it as
      the view does. So the rows of a scroller go along with the pane that both are in, whose width an
      edge changes, and a row stands where the box that clips it grows. Only a view that goes by what is
      in sight, or holds something that stays, needs all that clips it to have stood.
  - A view that is given another size, or comes to lie another part of a device pixel off, keeps its
    drawing if nothing it shows tells that from what it was drawn at (`Window::fit`). Every row of a pane
    is as wide as the pane, so without this each move of the pane's edge draws them all, though a row
    whose words wrap as they did comes out as it was. A table in the middle of the pane goes by half of
    what that grows, so where that is half a device pixel its cells are a pixel wider, a pixel narrower
    or as wide as they were, and none of them shows it. Each element says how much of its box it shows (`Element::shows`, or `Window::shows` for what
    only its drawing tells): nothing of it, where it begins, or all of it. All of it is what an element
    that says nothing is taken to answer, since a wrong yes shows a wrong picture and a wrong no costs a
    drawing. A plain box shows nothing until it paints a shadow or cuts what it holds; words show where
    they begin, and all of their box where they are not aligned to the left. An element tells it as it is
    painted, so one that is laid out and hidden, as what a row shows only under the pointer, shows nothing.
    - The dispatch tree has the box of each element beside its node (`LaidBox`), so it goes along
      wherever a drawing is taken. Each frame takes the node of every element, so what few elements have
      (a view, key listeners, a key context) stands apart in the tree and a node is plain data. The layout says where each of them lies now. Every box that is shown
      has to have gone equally far, in whole device pixels, and one that is shown to its end has to be as
      long as it was. So a column in the middle of a row goes along by half of what the row grows. A
      measured element must also be drawn by the answer it held (`Holds`): a text says so when it wraps
      where it did, and an element of another crate by what it answers `Window::request_measured_layout`
      (`Measured`), as `gpui-base`'s field does.
    - A box that is not shown may lie anywhere and be of any size. What is over all of it is put where it
      is now (`Refitted`): its hitbox, so a row is hovered and pressed as far as it reaches, its node in
      the accessibility tree, and the background and the border of its style. The scene holds each of
      those two as one quad beside the element it is of (`Window::paint_ground`), and cuts it into strips
      as it is shown (`Quad::strips`), so another size changes that quad where it is
      (`Painting::refit`) and nothing is painted again. A hitbox or a ground that is not over all of its
      element counts as all of the box.
    - What an element laid out by itself has its place from that element, so it goes along if that one
      shows where it begins, and has the view drawn if not (`Apart`). A view with something in it that
      stays, or that asked where the layout has it, is drawn at each size.
    - The drawing then stands for one made at the size the view has now, and goes on as any other. Until
      it is drawn it counts as moved: it is drawn where it stands before it hears a pointer, and with a
      view in it that is drawn, as nobody told that one where it is laid now.
  - A view that is shown through another transformation than it was painted through, larger, smaller or
    elsewhere, keeps its drawing (`LastDrawing::is_shown_through`), and the scene holds which way that
    goes from where it was painted (`Way`). What is painted is snapped where it is laid out, before the
    transformation, so the drawing taken that way is the one it would have there. Only a path is binned
    again, as its tiles hold the curves near them at one size. So what fingers zoom, or a card that comes
    in larger and larger, draws no view in it from frame to frame. One that was all out of sight as it was
    painted holds nothing of itself, and stands too while it still is (`Window::sight_here`): the first
    step of a zoom draws nothing that nobody sees. It draws where either transformation turns it; where
    it was cut and is in sight, goes by what is in sight or is hit by the pointer otherwise; where it
    holds a surface or a native view, which no transformation reaches; and where none paints it any more,
    unless it was drawn so: at rest an edge is as sharp as the screen and a letter stands in its own
    pixels. What is laid out where it was is pressed there too, so nothing of its prepaint changes. While
    it is shown so, a view in it that changes is drawn with the window and not alone.
  - A view is taken around the views in it (`window/around.rs`) where all that is its own would do and one of
    those has to be drawn. A list, a field that scrolls and a row that is cut each draw at every size, and without this so
    does each view they lie in, up to the window. What a view reaches, asks and holds is therefore kept
    apart for itself and with the views in it (`own` in `Prepainted` and `Painted`), and whether it would do is
    asked again of its own. It is then taken in runs between the views in it, and each of those is prepainted
    and painted in its turn as if the one around it were drawn: it may be taken whole or around in the same
    way, and in the scene it is held where the last one of it was (`Placed::hold`).
    - Each view it is taken around is told where it is laid now, so one that changes later is drawn alone, as a
      caret that blinks while the edge of its pane is dragged. The layout is asked for that by the root the
      view has. One drawn alone may come to another, as the words of a link's card do when a second line is
      read late. So the node of its element, which the view around it keeps, is told the new one as the part
      is put in (`DispatchTree::graft`), and a view keeps one `KeptLayout` through all that it is laid out
      as, so no layout around it holds a root it has no more. Such a root would still have a place, with
      nothing around it, and the words of the card were drawn there, at the top of their row.
    - A view that was marked is drawn, and so is one whose own measured element was asked for another answer
      (`TaffyLayoutEngine::asked_itself`). One that was only asked again further in is not.
    - What lies between a view and one in it is not walked, so a view is drawn where that clips or turns the
      one in it, or where it defers something, or draws what another view hands it (`Window::drawn_in`). While
      a reader is told of the window it is drawn too, for the node of an element comes after those in it.
  - What clips a view from around it is kept apart from what clips things in it, and the two meet only
    where something is shown or met. A view that keeps its drawing starts a clip of its own: in the
    scene it is held beside what the view painted (`Placed`), on its node in the dispatch tree it is
    a `Clip`, and a `Hitbox` holds its clip in the view and which view that is. A view is drawn whole
    (`Window::draws_whole`), with nothing left out for being out of sight, if it fits in what clips
    it, lies no further from it than that is long, and nothing turns it. Painted through a
    transformation, it is held against what clips it as that lies where the view is laid out, and the
    clip of the transformation is kept apart too while it is drawn (`ClippedView::is_lifted`). One
    drawing then does for wherever a scroll takes it. A larger one is painted as far as it shows, so a page of 5,000
    lines paints those in sight, and it draws again as an edge cuts it; one that was drawn further
    away draws once as it comes in sight.
  - `Window::content_mask` answers all that clips an element, and a view in which something asks for
    it goes by what is in sight: it draws again where an edge cuts it or did. That is the safe
    default, as whoever asks may do anything by it. Two do not ask that. What an element leaves out of
    what it paints goes by `Window::paints_within`, which reaches past the edges that cut a view drawn
    whole, and what keeps a clip past the drawing goes by `Window::clipped_by`. A place kept past it is
    asked for whether it was in sight as it is used (`DrawnBounds::was_in_sight`), and a hitbox for its
    clip (`Window::hitbox_clip`).
  - The listeners of a view that moved hold the places they were drawn at. So before a pointer event is
    told to anyone, each moved view that the pointer comes to, at the place it was drawn or the one it
    has now, is drawn where it stands (`Window::draw_moved_at_pointer`), with those in it, if
    something in it listens for such an event (`Hears`). A scroll and a finger's own events are told
    from the others there, since they come once a frame while a list goes by, and few rows listen for
    them. While a hitbox holds the pointer it alone hears of the others, so none is drawn for them but
    the view with the holder, which does not move: the pointer is ahead of the line it drags, on what
    the line moves. What hears every mouse event (`Window::on_any_mouse_event`) goes by hitboxes, which moved.
  - A view painted by whether the pointer is on a hitbox says which (`Answer::IsOver`, from
    `Hitbox::is_hovered`), its own or that of a group around it, which stays one and the same while a
    group with an id stands (`InteractiveElementState::group_hitbox`). What is painted by where the pointer
    is asks that first, as a text with links does for its cursor. The published `Interactivity` asks it
    of every hitbox for a `hovered` that nobody reads, so it is gone. Where a scroll brings the pointer to
    that one or away, the view is drawn and no other: its row, the listeners in it and what lies beside
    it look the same. In a part drawn alone it goes along with the scroll like the rest and is drawn
    alone once every other part is. Where the window is drawn whole it is drawn as that comes to it
    (`Window::moves_at_pointer`), and one the pointer comes to or leaves for another reason is found by
    the hit test once all is prepainted (`Window::settle_hit_test`). What a view holds (element state,
    focus, tab stops) stays in each case.
  - Each element says whether it may be moved so (`Element::moves_along`). `false` is the default,
    since a wrong `true` shows a thing where it is not and a wrong `false` costs a drawing: an element
    that hands a place it was given to something that uses it after that frame stays, and the view
    around it draws on each scroll that has it in sight. gpui's boxes, words, pictures, drawings,
    animations and parts answer `true`, its lists and what floats do not, and a canvas answers what its
    maker says (`Canvas::moving_along`).
  - What goes by the place of a view from outside it has to follow each scroll, so the view draws on
    each, seen or not: when it deferred an element, which is painted over what clips the view, and when
    it registered an input handler, which the platform asks where the words are. One that asked for a
    tooltip draws while it is in sight.
  - What goes by the places of many views at once has all of them drawn where they stand for as long as
    it lasts: an active drag, which gpui knows of itself, and what
    `Window::draw_in_place_while` was told of, as gpui-base's text selection does. It is asked once a
    draw, before any view is drawn, so no view comes to read what it asks.
  - What keeps where an element was drawn and reads it after that frame asks where it stands now:
    `Window::drawn_bounds` as it draws and `DrawnBounds::now` when it is read. As the next frame draws,
    `DrawnBounds::was` tells where the last one had it and `DrawnBounds::was_laid_at` where the layout
    had it then, so what is kept only for a later drawing to set out from needs no `Window::laid_at`,
    which has the view drawn whenever the layout moves it. `DrawnBounds::was_dropped` tells whether its
    view was drawn again without it by then. What a scroller's handle says of where it is
    (`ScrollHandle::bounds`, `ListState::viewport_bounds`, and where an item is in either) is where it
    stands now too, for whoever measures what is in it against it: the node of its element keeps that
    place (`KeptPlace`), and the tree that takes the node on tells it. Each view's node in the dispatch
    tree says how far scrolls have taken the view since its drawing, and is told on when the view is
    taken with one around it. The accessibility nodes are moved by the same distance. In gpui itself a
    click by a key, and the start of a drag, whose press may have been scrolled away since, ask so. A listener called for a pointer over its element need not, as the pointer meets a view only
    where it was drawn, nor `on_drag_move`, as a drag moves none. gpui-base's reveal on Tab
    (`reveal_tab_focus.rs`) asks so of the control. No list of the host's hears it, and the test of a
    Tab below fails if one comes to and goes to the wrong place.
  - `Entity::retained` and `AnyView::retained` are `cached` for a view whose size is its content's
    own. It keeps its layout nodes too, so the layout around it asks it for a size without a render.
    The published layout keeps a node from one frame to the next only while an element asks for it
    again, so these nodes are the kept layout's own and go when it does (`taffy/kept.rs`). What a view
    that keeps its drawing lays out only as it is prepainted (what it holds in a size it was given, the
    rows of a list, and so what an element it defers holds) stays as long as that drawing does
    (`LaidWithin`), however often the window or another part is drawn meanwhile. A clean view
    that has to draw anyway, as when it moved and holds what stays, renders into the nodes it kept, and a measured leaf
    whose key does not say it measures the same is asked again all that it was asked (`KeptLeaf`), as
    what is around it was made by each of those answers: words that are cut short fit any width they
    are given, and say that they want more only where they are given none. So a measure has to answer by
    what it is asked and never by what it was asked before. A leaf that every new width
    asks more of, as a field in a pane whose edge is dragged, is asked anew before that is more than it
    keeps (`was_asked_much`), while the element that answers is there. A view
    that comes out otherwise than it was kept, as an animation does when it moves between the frames
    it asked for, draws once more, and until then the engine asks each of those leaves again: a size
    it holds is the answer of the element that gave it, never of the one that took its node.
    A view in it that has to draw too, as a part always has when what holds it renders, takes the
    layout it has over in the same way, at its own prepaint (`TaffyLayoutEngine::hands_a_layout_over`).
    Laid out anew it would be another node, which the one around it was not laid out by, and the window
    would be drawn once more for it.
    `ViewElement::holding` lets a cached view's drawing hold a value for just as long as it is kept.
  - What cannot be known until a view is painted (a look its hover changed, an autoscroll that took
    its drawing back) puts it in the window's `again` set, and the window draws once more before it
    presents. That set only grows, so it ends. The view is then drawn alone, with everything in it
    anew. Not so one whose elements came out otherwise than the layout it kept: that layout has come
    apart from what is around it (`KeptLayout::has_come_apart`) and no longer says what the view around
    it was laid out by, so that one is drawn, and the view is laid out anew in it.
  - A mark is never lost. A view that only reads an entity is redrawn by a notify on itself or on
    a view in it, never by that entity's. So a notify of an entity draws the window only when something
    in no view that keeps its drawing read it (`read_unkept`), and one of a view that is drawn no more
    draws nothing. What a view itself read stands with its drawing and nowhere else, for as long as that
    is kept (`Reads`), and the window counts what its drawings hold (`Shown`), so neither a view taken
    from the last frame nor the end of a draw costs anything for what was kept. What is counted as shown
    is told once a frame is whole, so a notify during a draw goes by the frame a person still sees. A
    window doesn't say again what it kept, so an entity that several windows show is in the one that drew
    from it last, and in any other that shows it once that one does so no more (`App::with_window`). The
    published crate draws the window for both. A mark made during a draw counts
    for every view the draw has not reached; one made for a view already drawn, by itself or by one
    it holds, waits for the next frame and asks for none. The focus listeners run once the frame is
    painted, so a mark one of them makes is as any made between frames: it asks for the next, and
    what observes the view is told. The published crate loses it.
  - A replayed view's accessibility nodes, their bounds, listeners and focus come with it, when the
    last frame built its tree whole; the published one drops them. The focus comes only where the node
    that has it stands in that view: one around it is told by its own drawing
    (`crates/host/src/a11y/tests.rs`). A hitbox of it that stood in none of its nodes stands in the node
    now around the view, which may be a new one, and takes a reader's press on it as before. A drawing
    that `Window::transact` takes back takes its nodes with it. `Window::simulate_a11y` turns the tree on
    in a test, `Window::sent_a11y_tree` is the whole tree a reader then holds,
    `Window::simulate_a11y_action` acts as a reader does, `Window::a11y_node_with_keys` is the field a
    row beside it stands for, which the tree does not say, and what `TestAppContext::on_quit` registered
    runs as the test ends with its windows still open, so a test may look at what it leaves there.
    `Window::hitbox_index` is a hitbox's place in the frame shown, by which two listeners over one point
    tell which lies in front whatever frame each was drawn in.
  - What a view asks the window as it draws is an input to its drawing, as its bounds are: who has the
    keys (`FocusHandle::is_focused`, `contains_focused`, `within_focused`, `Window::focused`), whether
    the window is in front or under the pointer, whether it fills the screen, what frame and controls it
    has, what the system and the keyboard cover of it and how much of it is in sight (`Window::insets`,
    `visual_viewport_bounds`, `fully_visible_bounds`), and which kind of input came last. Its drawing
    keeps the answers (`Answer`), and a frame draws again the views that would be answered otherwise. The
    published crate refreshes the window when any of these moves, so a press in another pane drew every
    pane twice, and one in another window three times; and each time the platform tells of the window's
    bounds (`Window::bounds_changed`), where here only another size or scale does. What moves an answer
    asks for a frame (`Window::ask_again`) and never refreshes, and a new thing to ask the window that no
    notify tells of is a new `Answer`. The platform also tells of what is as it was, as iOS does of the
    insets each time it lays the window out, and then no frame is asked for
    (`Window::ask_again_where_otherwise`). Nor are those who observe the window's appearance told of one
    it has already (`Window::appearance_changed`): the app answers by drawing everything in that theme.
    A platform that samples its geometry as a frame begins (`PlatformWindow::prepare_frame`) says no
    longer whether it changed, since each view's answer is compared with it.
    A frame keeps the answers of the views it holds and of no other (`Frame::take_answers`): a list lays
    out its rows out of sight in views made for their size alone, and each draw goes through every
    answer kept.
  - A press, a release and a tooltip mark the view they are in and refresh nothing. So a handler that
    changes what another view shows notifies that view: no redraw hides one that does not. A drag still
    refreshes, since every place it may be dropped on draws by it.
  - A look a hover gives goes by what was painted. The published listener compares the pointer with what
    the last mouse move had said, so an element drawn under a still pointer (a row scrolled there, a
    menu that opened there) kept the look as the pointer left, until something refreshed; and one with
    no id never drew for its hover at all. It hears every mouse event, as a press may be the first to
    find the pointer elsewhere (`Window::on_any_mouse_event`).
  - `Window::refresh` still draws everything.

  Files: `src/view.rs`, `src/window.rs`, `src/window/reuse.rs`, `src/window/fit.rs`, `src/window/around.rs`,
  `src/window/alone.rs`, `src/window/reads.rs`, `src/platform.rs`, `src/geometry.rs`,
  `src/app.rs`, `src/app/entity_map.rs`, `src/app/test_context.rs`, `src/window/a11y.rs`,
  `src/window/a11y/debug.rs`, `src/scene.rs`, `src/element.rs`, `src/taffy.rs`, `src/taffy/kept.rs`,
  `src/elements/div.rs`, `src/elements/text.rs`, `src/elements/canvas.rs`, `src/elements/svg.rs`,
  `src/elements/img.rs`, `src/elements/image_cache.rs`, `src/elements/animation.rs`,
  `src/elements/part.rs`, `src/key_dispatch.rs`, `src/style.rs`, `src/text_system/line.rs`,
  `src/text_system/line_layout.rs`.
  Tests: `what_is_painted_turned_is_turned_the_same_where_a_scroll_takes_it`,
  `what_a_view_laid_out_for_its_size_was_answered_goes_with_it`,
  `a_text_laid_out_as_it_was_is_not_drawn_for_the_room_around_it`;
  `crates/host/src/render/tests/out_of_sight.rs`:
  `a_scroll_draws_the_rows_it_brings_in_sight_once`,
  `a_tab_to_a_row_out_of_sight_moves_the_list_to_it_or_not_at_all`,
  `the_row_that_is_typed_into_goes_with_each_scroll`,
  `a_press_that_no_pointer_made_tells_where_the_button_is_now`;
  `crates/host/src/render/tests/told_by_focus.rs`: `what_a_field_says_as_the_keys_move_is_drawn_and_told`;
  `crates/host/src/render/tests/gpui_reuse/fit.rs`:
  `a_row_is_kept_at_every_width_that_nothing_in_it_shows`,
  `a_row_is_drawn_at_each_width_that_something_in_it_shows`,
  `words_are_drawn_at_the_widths_that_wrap_them_otherwise`,
  `a_field_is_drawn_at_the_widths_that_break_its_rows_otherwise`,
  `a_field_is_drawn_at_each_width_that_something_in_it_goes_by`,
  `a_field_kept_at_another_width_takes_a_press_as_far_as_it_reaches`,
  `a_view_is_kept_in_one_that_is_drawn_and_draws_in_one_that_is_kept`,
  `what_changes_in_a_view_kept_at_another_width_is_drawn_as_wide_as_that_is`,
  `a_ground_with_no_room_shows_once_its_row_has_some`,
  `a_row_kept_at_another_width_goes_where_the_ones_over_it_push_it`,
  `a_row_kept_at_another_width_hears_the_pointer_as_far_as_it_reaches`,
  `a_place_kept_from_a_drawing_tells_how_wide_its_row_is_now`,
  `a_table_in_the_middle_of_its_room_is_kept_at_every_width_of_that`;
  `crates/host/src/render/tests/gpui_reuse/through.rs`:
  `a_view_is_drawn_once_for_whatever_it_is_shown_through`,
  `what_is_cut_as_it_is_painted_is_as_it_is_painted_there`,
  `a_view_that_comes_to_rest_is_as_it_is_drawn_there`,
  `a_view_an_edge_cuts_is_drawn_where_it_does_not_fit_what_shows_it`,
  `a_view_that_is_turned_is_drawn_for_the_turn`,
  `a_view_that_goes_by_what_is_in_sight_is_drawn_for_each`,
  `a_view_that_changes_as_it_is_shown_through_another_is_drawn_for_that`,
  `a_view_out_of_sight_is_drawn_as_it_comes_in_sight`,
  `a_view_that_the_layout_moved_is_shown_where_it_is_now`;
  `crates/host/src/render/tests/gpui_reuse/around.rs`:
  `a_view_is_kept_around_one_that_is_drawn`,
  `a_view_is_kept_around_a_field_given_another_width`,
  `views_are_kept_around_views_that_are_kept_around_one_that_is_drawn`,
  `a_view_is_drawn_with_the_one_it_draws_some_of`,
  `a_view_moves_along_around_one_that_stays`,
  `a_view_that_a_line_came_to_goes_where_the_one_kept_around_it_has_it`,
  `a_scroll_takes_along_a_view_kept_around_one_that_was_drawn`,
  `what_is_drawn_in_a_view_kept_around_it_hears_the_pointer_and_shows_a_change`,
  `what_changes_in_a_view_kept_around_it_is_drawn_alone`;
  `crates/host/src/render/tests/gpui_reuse.rs`:
  `a_cached_view_that_draws_keeps_the_unchanged_ones_in_it`,
  `a_scroll_that_takes_the_pointer_from_row_to_row_draws_those_two`,
  `what_a_scroll_brings_the_pointer_to_is_drawn_alone_where_it_looks_otherwise`,
  `what_changes_in_a_view_that_scrolls_took_along_is_drawn_alone_where_they_have_it`,
  `a_view_taken_with_the_one_around_it_is_found_where_it_went`,
  `a_view_in_a_deferred_element_is_kept_as_the_one_beside_it_draws`,
  `a_change_reaches_a_deferred_element_that_was_taken_whole`,
  `a_retained_view_has_the_size_of_its_contents_and_draws_when_it_changes`,
  `a_retained_view_only_moved_keeps_the_size_the_view_around_gave_it`,
  `a_window_that_changes_scale_lays_out_anew_what_its_views_had_kept`,
  `a_view_retained_at_two_places_draws_at_both`,
  `a_text_style_or_an_opacity_set_around_a_view_reaches_it_in_the_same_frame`,
  `a_change_reaches_the_screen_after_another_view_had_read_it_first`,
  `a_change_draws_the_window_only_for_what_read_it_outside_every_kept_view`,
  `a_view_that_is_drawn_no_more_draws_nothing_as_it_changes`,
  `a_view_at_two_places_changes_at_both_and_at_the_one_that_is_left`,
  `a_view_told_of_a_change_as_the_one_around_it_draws_shows_it_then`,
  `a_view_the_pointer_left_as_something_came_over_it_is_not_shown_hovered`,
  `a_view_in_the_one_something_came_over_is_not_shown_hovered`,
  `a_view_in_a_group_that_was_drawn_again_still_answers_its_hover`,
  `a_view_answers_the_group_that_came_to_be_around_it`,
  `the_state_a_view_made_as_it_was_laid_out_outlives_the_frames_that_reuse_it`,
  `what_a_view_holds_lasts_as_long_as_its_drawing`, `a_view_prepainted_and_taken_back_is_drawn_whole`,
  `a_retained_text_answers_for_its_glyphs_after_the_view_around_it_narrows`,
  `a_line_a_retained_text_shows_is_not_shaped_again`,
  `a_view_that_moves_as_one_of_its_texts_changes_its_size_measures_the_others_too`,
  `a_view_that_moves_as_it_gains_or_loses_a_text_measures_the_ones_it_has`,
  `a_view_that_moves_as_it_grows_moves_what_is_under_it`,
  `a_view_that_moves_as_it_grows_is_laid_out_anew_in_the_one_that_has_room`,
  `a_view_that_moves_as_it_grows_in_the_one_drawn_alone_moves_what_is_under_it`,
  `the_state_a_view_made_as_it_was_laid_out_outlives_its_outgrowing_its_place`,
  `the_accessibility_tree_holds_a_view_that_was_reused`,
  `a_reader_presses_what_was_drawn_alone`,
  `a_view_draws_once_for_wherever_a_scroll_takes_it_and_an_edge_cuts_it`,
  `a_view_that_goes_by_what_is_in_sight_draws_as_an_edge_cuts_it`,
  `a_view_larger_than_what_clips_it_draws_as_an_edge_cuts_it`,
  `what_a_scroller_in_a_view_cuts_stays_cut_where_a_scroll_takes_the_view`,
  `what_a_scroller_does_below_the_edge_that_cuts_it_shows_once_a_scroll_has_it_in_sight`,
  `what_a_scroll_moved_in_sight_is_as_it_is_drawn_there`,
  `what_the_layout_moved_is_as_it_is_drawn_there`,
  `what_the_layout_moved_with_its_clip_is_as_it_is_drawn_there`,
  `a_view_draws_as_what_clips_it_changes_only_where_that_cut_it`,
  `a_part_of_a_view_is_cut_by_what_clips_that_view_now`,
  `a_part_of_a_view_that_moved_is_drawn_into_the_layout_it_has`,
  `a_view_as_wide_as_a_room_that_is_dragged_draws_once_at_each_width`,
  `a_view_in_a_group_that_grows_moves_along_and_answers_its_hover`,
  `a_view_with_an_edge_between_pixels_draws_where_what_it_shows_is_snapped_apart`,
  `what_goes_by_its_place_in_the_layout_draws_as_that_changes_and_by_no_scroll`,
  `what_a_view_holds_is_where_the_layout_has_it_also_as_that_view_comes_apart`,
  `what_changes_in_a_view_the_layout_took_along_has_that_one_drawn_once`,
  `a_view_goes_along_with_a_scroll_after_what_it_holds_was_drawn_alone`,
  `a_moved_view_is_drawn_where_it_stands_before_the_pointer_meets_it`,
  `a_drag_is_told_where_a_scroll_has_each_view`,
  `a_view_in_sight_draws_on_each_scroll_while_a_place_in_it_is_gone_by`,
  `a_moved_view_that_changes_is_drawn_alone_where_it_stands`,
  `a_view_out_of_sight_draws_as_it_changes_and_not_as_it_moved_or_less_shows_it`,
  `a_view_out_of_sight_draws_while_a_hitbox_of_it_is_in_sight`,
  `a_view_out_of_sight_draws_while_letters_that_hang_out_of_it_are_in_sight`,
  `a_view_out_of_sight_draws_when_the_keys_come_to_it_or_leave`,
  `what_a_view_out_of_sight_deferred_goes_where_a_scroll_takes_it`,
  `a_reader_is_told_where_a_scroll_has_what_was_not_drawn`,
  `a_view_with_no_area_that_goes_by_what_is_in_sight_draws_once_it_is`,
  `a_place_kept_from_a_drawing_tells_where_a_scroll_has_it_now`,
  `a_scroller_taken_along_out_of_sight_says_where_it_stands`,
  `a_place_kept_from_a_view_drawn_alone_after_a_scroll_is_where_it_stands`,
  `a_drag_whose_press_was_scrolled_away_begins_from_where_the_view_is_now`,
  `the_keys_moving_draw_the_view_they_left_and_the_one_they_reached`,
  `a_view_taken_with_the_one_around_it_draws_as_the_keys_reach_it`,
  `a_window_coming_to_the_front_draws_the_views_that_show_it`,
  `a_window_that_fills_the_screen_draws_the_views_that_show_it`,
  `what_covers_the_window_draws_the_views_that_go_by_it_and_told_again_none`,
  `a_press_and_its_release_draw_the_view_they_land_in`,
  `a_key_takes_the_hover_from_the_view_under_the_pointer_and_draws_no_other`,
  `a_view_drawn_under_the_pointer_gives_the_hover_up_as_the_pointer_leaves`,
  `a_tooltip_draws_the_view_it_is_of`; `crates/host/src/render/tests/page_motion.rs`:
  `a_line_rolling_in_on_a_page_goes_with_the_finger_between_the_frames_it_asked_for`;
  `crates/phone/src/shell.rs`: `an_appearance_turned_and_turned_back_draws_nothing`; and
  `src/shell/panes_tests.rs`:
  `a_switch_between_panes_or_windows_renders_no_view_tree`.
- **The debug tree says what is hidden.** `Window::debug_a11y_tree_json` leaves `hidden` out in the
  published crate, so a test of what a screen reader meets could not tell a node it skips.
  Files: `src/window/a11y/debug.rs`.
  Tests: `crates/host/src/render/tests/leaving.rs`: `the_page_that_came_is_the_screen_at_once`.
- **Truncated nowrap text is one line.** `WhiteSpace::Nowrap` alone says "no soft wrap": the text
  keeps its hard line breaks, which is how a code block draws its lines in a box that scrolls sideways.
  `Nowrap` with a `text_overflow` (`truncate()`) says "one line, cut at the end". The published
  `TextLayout::layout` still splits such text at each `\n` and draws every line; here it is laid out
  with each `\n` and `\r` as a space. The text keeps its byte length, so runs, indices and selection
  ranges keep their offsets.
  Files: `src/elements/text.rs`.
  Tests: `crates/host/src/render/tests/primitives.rs`:
  `truncated_text_draws_its_line_breaks_on_one_line`.
- **A clamped text that fits its lines as drawn is not cut.** The published crate cuts wrapping
  text with `line_clamp` and a `text_overflow` by adding up single letters' widths, which leaves
  kerning out, so a box as wide as its own words lost some of them ("Tech" drawn as "Te…"). Here the
  text is wrapped as drawn first, and cut only where it takes more rows than the clamp.
  Files: `src/elements/text.rs`.
  Tests: `a_clamped_text_that_fits_its_lines_as_drawn_is_not_cut`.
- **An element stands in a text in place of some of its words.** The published crate draws a text as
  glyphs alone, so a face in a sentence means a row of small texts, which wraps, selects and copies as
  many. `StyledText::with_elements` puts an element on the line at a range of the text: it takes its own
  width there (`InlineRoom`, which `LineLayout::with_rooms` holds open once the words are shaped), wraps
  whole and leaves the line its height, and the text keeps its words and their indices, any place on the
  element being the start of its range. `TextLayout::inline_element_at` says which words those are. A
  text cut short draws its words. Such an element is laid out by itself while the view around the text is
  asked for its layout, so where the view takes over the nodes it kept, those in the element answer for
  its new words first (`ask_adopted_in`).
  Files: `src/elements/text.rs`, `src/text_system.rs`, `src/text_system/line.rs`,
  `src/text_system/line_layout.rs`.
  Tests: `an_element_stands_on_its_line_in_the_room_it_asks_and_the_words_keep_their_indices`,
  `an_element_goes_to_the_next_row_whole_and_is_no_wider_than_it`,
  `an_element_follows_its_lines_alignment_and_a_text_cut_short_draws_its_words`;
  `crates/host/src/render/tests/drawn_ranges.rs`; `crates/host/src/render/tests/gpui_reuse.rs`:
  `what_a_text_draws_among_its_words_is_as_wide_as_what_it_says_now`.
- **A picture can ask how large a texture may be.** `Window::max_image_side` gives the sprite atlas's
  tile limit (`PlatformAtlas::max_tile_side`), so a picture clipped by a viewport asks for its actual
  display resolution and never for more than the device's texture holds.
  Files: `src/window.rs`, `src/platform.rs`.
  Tests: `crates/host/src/render/tests/picture_presentation.rs`:
  `a_picture_named_by_its_blobs_is_read_once_and_drawn_no_larger_than_the_window`.
- **What was pressed says no more of itself.** The published crate lets a tooltip that waits for its delay
  come though its element was pressed meanwhile, so it stands over the menu that press opened, and one more
  move of the hand after a press has it wait again. Here a press ends the wait, and the element shows none
  until the pointer has left it (`ActiveTooltip::Pressed`; links in a text too, by the same handlers). A
  tooltip that is itself under the pointer stays, as published.
  Files: `src/elements/div.rs`.
  Tests: `crates/host/src/render/tests/gpui_reuse.rs`:
  `a_pressed_element_shows_no_tooltip_until_the_pointer_has_left_it`.
- **Paint through a transformation.** `Window::with_element_transform` (paint phase) draws what its
  closure paints through a `TransformationMatrix`, composed with any already in effect; the host
  scales and turns a box with it. Around its children's prepaint, where nothing is painted, the same
  call only says how they will be painted, which a cached view among them has to know before it is
  reused. Quads, shadows, underlines and image and emoji sprites carry the
  matrix (`Quad` is 192 bytes with `transformation` and `pad`), glyph sprites compose with it, an svg's
  own matrix composes under it, and a path keeps its curves as drawn and has them split and binned again
  where the matrix puts them (`PaintedPath::through`, `Path::transformed`), since a curve that rises all
  the way need not once turned. A quad painted through one is shown whole: the strips the published
  crate cuts a quad's border into do not tile once turned. So the scene holds each quad whole, and cuts
  it as it shows it (`Held::parts`). A content mask pushed inside is in the
  element's own frame and the clip at entry stays exact; the scene orders a primitive by its painted box
  (`Primitive::painted_bounds`). Layout and hit testing are unchanged, and a surface is not transformed.
  Every renderer's shaders read the grown records (`vendor/gpui-apple` Metal, `vendor/gpui-wgpu` WGSL
  and WebGL); the published `gpui_renderer_d3d11` HLSL does not.
  Files: `src/scene.rs`, `src/window.rs`, `src/elements/svg.rs`, `src/path_builder.rs`,
  `src/debug_overlay.rs`.
  Tests: `crates/host/src/render/tests/motion.rs`:
  `a_box_that_enters_scaled_and_turned_is_painted_through_its_turn`,
  `a_turn_undone_by_its_inverse_lands_where_it_began`,
  `the_painted_box_of_a_turned_box_holds_its_corners`, `a_transformed_quad_is_twelve_instance_texels`,
  `a_path_is_split_anew_where_a_turn_puts_it`.
- **A change that comes too late for its draw fails a test.** In the published crate a view told of a
  change by the draw that has drawn it already stays marked, with no frame asked for and nothing said to
  whoever observes it, so the window shows what was until something else draws. Under `test-support` such
  a draw panics and names the line that told it (`Window::refuse_what_is_left`). A view the draw has not
  come to yet is drawn by the change, and one that is drawn no more has nothing to show: neither is a
  fault. A view that keeps no drawing, as a window's root does not, stayed marked even so, and was drawn
  once more with whatever drew next (`Window::drawing_now`). What a published crate leaves marked is let
  be, as `gpui-base`'s field does, which tells itself that its caret moved for whatever goes by that in
  the next frame.
  Files: `src/window.rs`, `src/view.rs`, `src/app.rs`, `src/app/context.rs`.
  Tests: `crates/host/src/render/tests/changed_while_drawn.rs`:
  `what_the_draw_has_not_come_to_is_drawn_as_it_was_changed`,
  `what_the_draw_has_drawn_is_not_changed_by_it`.
- **A part of the window is drawn and shown with nothing around it.** In the published crate one changed
  view has the window drawn whole: every view around it renders, and showing the frame renders each
  pixel of the window again. A mark that turned beside an agent at work kept a phone doing that 120
  times a second. Here every view that keeps its drawing (`cached`, `retained`, or a `part` around any
  element) is a render tree of its own (`window/alone.rs`). When all that was marked lies in such views,
  each renders, is laid out and is painted into an empty frame, its records take the place of what it
  drew last in the frame that stands, and only the boxes that changed are rendered and shown. It holds
  for any change and any such view, and whoever puts one there adds nothing for it.
  - A part goes outward only as far as it reaches. The layout tree is kept from frame to frame, so the part
    is laid out in its place there; where that moves or resizes anything around it, the nearest kept view
    that holds all of what moved is drawn in its stead, and in the end the window. That needs the tree
    whole around every part, up to what was laid out in a size it was given: where a node was let go of
    there, the nearest view around the part that can be laid out in its place is drawn.
  - A scroll or the layout takes a view along without drawing it, and a part in one is drawn alone where
    it is now (`Place::taken`, `Window::place_of`). It was then taken that much less far than the view around
    it since it was drawn (`Prepainted::scrolled`), so what takes them next takes both on together. Only one
    that a transformation paints, or something that clips it at its paint alone, is drawn with what is
    around it, and one that is shown through another transformation than it was painted through. What lies in a view that the layout took along was not told where it is laid now, so the
    first change in it has that view drawn, once (`Prepainted::is_laid_elsewhere`). So does the first one
    in a view that was cut where it was drawn and that another clip has now, as the clips in it began from
    the one that cut it (`Prepainted::is_cut_elsewhere`).
  - A view laid out again takes the place its root had, and that place is read before its elements are laid
    out (`Seat`): they may take that root along, into a box around it or out of the one it was, and then
    the tree says where it lies now and no longer where the view does. A view that draws nothing but
    another kept view has that one's root for its own. The two have one place, so the outer one is the
    part (`is_all_of_the_one_around`), and what comes apart in the inner one has in the outer.
  - No view around a part is drawn to find out whether it helps, as each one tried renders all that was
    given up in it once more. What goes by something in the views it holds says so as it is drawn
    (`Answer`), and the part is drawn along with the nearest view around it that did, or alone where none
    did: one that scrolls to something, with a list or a field that takes that (`TakesScrolls`); one that
    draws for the first time the control a key brought the keys to, with a scroller that shows it
    (`ShowsWhatKeysReach`); one that comes to hold a Tab stop or holds none any more, with a scroller that
    keys move, which is a stop only while none lies in it (`GoesByStops`). One of which another view draws
    some (`Window::drawn_in`) is drawn along with that one, and one that a reader is told of otherwise
    with the nearest that has the node around it. What the pointer comes to or leaves outside a part, as
    that one changes under it, is drawn in the same draw once every other part is, and nothing is given
    up: a hover goes by where the pointer is in the frame shown. What lies in no view that keeps its
    drawing has the window drawn for that only where it goes by the pointer itself. One that defers an
    element or asks for a tooltip has the window drawn at once, as the window alone holds those. An
    element that defers or hands its drawing to another view says so as it is laid out
    (`Window::will_defer_draw`, `Window::drawn_in`).
  - The window is drawn whole when it changed itself (`DrawnBy`: its size, scale, text size, fonts, where
    the keys are, whether it is in front or read aloud), when a font comes as a part is drawn, on `refresh`,
    and when a view that was marked, or what read an entity that was, lies in none that keeps its
    drawing. So it is where the pointer comes to a view or leaves it once more by how that one was drawn
    for it. A view that stands at two places is known at one of them alone (`DispatchTree`), so its
    mark draws every view. That draw knows nothing of parts and is always right, so whatever a part
    cannot tell is left to it.
  - A notify therefore renders no view around the one it is on. A view that shows what another one
    drew or found out has to be told by it, and what stands outside every view hears of each draw,
    also of a part, by `Context::observe_window_draws`.
  - A part that outgrew its place as it was laid out renders once in that draw: what was laid out of it
    is laid aside (`LaidAside`) and taken by what is drawn in its stead, unless it was told of a change
    since. So does one that holds what floats or is drawn in another view, but one given its size by what
    is around it, which renders again there. Nothing in either was prepainted by then, so what did not
    change in it is still taken from the last frame. One found not to fit only later renders again there,
    with all that was prepainted in it. The layouts whose measured elements hold an answer they gave as it
    was laid out stay marked until the draw ends (`asked_again`), as that is no longer what the last frame
    shows of them. A measured element says of each answer whether it is drawn by that one or by the one
    before (`Holds`). A text is drawn by the lines it is laid out in, whatever else it is asked: a column of
    limited width in a pane that gets another one asks each of its texts how it would fill the pane, and
    none of them draws for that. Nor does one that wraps where it did. It is shaped once: for another width
    it wraps the lines it holds again (`TextMeasure::measure`).
  - What a part costs goes by what it draws, not by what the window keeps. Each element's state and each
    line of text that was laid out is under a number (`numbered.rs`), and a frame's records name it by that.
    So what is taken as it was is named again by a count, with no look at its path or its text, and what no
    record names any more goes as the draw ends. The published crate has a map of each for either frame, and
    moves what is used from one to the other, which hashes the key of everything in sight on each draw.
  - Nor does it go by how deep the elements lie. A `GlobalElementId` is an element's own id and the
    identifier of the one it lies in, shared by all that lies there, where the published one is a copy of
    the whole path. An identifier that state was kept under stands in for its equal of a later frame
    (`ElementIdStack::is_kept_as`), so two paths are found to be one at the first step up.
  - For the same reason the scene is a tree. What a kept view painted, or an element that floats, is a
    `Painting` of its own, and the one around it holds it as one operation (`Placed`): which painting,
    how far it was taken from where it was painted, and what clips it there. A row that is taken
    along costs that one operation, whatever it shows, and a part drawn alone puts its painting where the
    last one was. Only then are primitives moved and clipped, as what shows in the boxes that changed is
    gathered for the renderer (`Scene::parts`), and the lists of primitives are sorted for whoever draws
    the scene whole (`Scene::finish`). What is painted in a layer, as each line of words is, has one place
    in the drawing order, so it is put in order among itself as it is painted (`Layer`), and a frame finds
    the place of the layer alone. The published scene is one list, of which each frame copies and sorts
    all that is in sight.
  - A kept view knows the kept views that lie right in it (`Prepainted::holds`), and so do the window and
    an element that floats. When a part has more or fewer records than it had, those after it are moved in
    what lies around the part and nowhere else (`Window::make_room`).
  - An element's state is recorded with the kept view that used it and nowhere else, also what the view used
    as it was laid out (`end_layout_states`). So it goes with an element that leaves a view drawn alone, and
    with a view that was laid out and not shown. It goes as the draw ends, for what is drawn after that part
    may have the element again, as a list does that loses a row and then gets the room for it. A kept view
    that left has its state till then and no last drawing, whose records went with the part's
    (`Window::forget_what_left`): it is drawn anew.
  - A part is drawn with nothing around it on the stack either. A value one element sets for those in
    it goes through `Window::provide` and is read by `Window::provided`, which a part drawn alone still
    finds; a thread-local or a global set while children draw is gone by then.
  - What moves for as long as it stands is such a part (`window/moves.rs`). As it is painted an element says
    with `Window::moves` when it looks other next and the box it reaches by then: `Moves::Smoothly` for the
    next of the thirty moments a second at which all that moves smoothly is shown (`SHOWN_A_SECOND`, the one
    place that rate is set), or `Moves::After` for one that stands until then. `Window::round` tells where
    in a round that repeats this draw is, and what to say. The view the element is in is marked as the
    moment comes, so it alone renders. What lies outside its clip is not asked about, and an inactive
    window, low power and a hot machine space these frames as they do every animation. The window keeps one
    timer, for the earliest moment, and no display link between two. Reduce Motion is for the element to
    answer.
  - A motion that ends goes by the published `with_animation` and `Window::request_animation_frame`,
    which mark the view they are in for the next frame, and that view is drawn alone as after any notify.
  - Nothing moves inside a scene that is already drawn. The published crate also turned and faded an svg
    there, with frames asked for by the scene (`Svg::with_timed_transformation`, `TimedTransformation`
    and its `Easing`, `examples/svg_animation.rs`), beside this clock and blind to what a part puts in the
    scene. That way is taken out whole, with the cap it had in the frame loop and the profiler.
  - `part(|window, cx| ..)` makes such a view of an element, and `PosedExt::posed` paints it through a
    transformation and an opacity (`PaintPose`).
  - The platform is handed the boxes (`PlatformWindow::draw_changed`, in whole pixels, none over
    another) and answers whether it showed them; `draw` follows where it did not. A part that holds a
    native view has the whole window shown, as the platform places the view then.
  - A reader is told only the nodes of the part, and a node keeps what it stands in and what takes its
    press. Whoever hands these on keeps the whole tree for a reader that comes on later, as
    `crates/a11y-platform` does.
  - `App::tell_of_draws` has the app told of each draw: what it was for, why it was of the whole window if
    it was (`Whole`, one for each reason above; that of a `refresh` names the line that called it), how
    many views rendered and the time it took, what was drawn in it and given up, each with why
    (`GivenUp`), and the time showing it took (`window/asks.rs`). What a draw is for is said by `asking`
    around the code that marks: gpui says it for an input, for text, for `Window::moves`, for the callbacks of the next frame and
    for what the platform tells of the window, and the app for its own. One that wants no draw told
    has no clock read for it. A draw is everything from what was asked until a frame stands ready: a view
    drawn once more before anything is shown is of the same one.
  - `VisualTestContext::take_shown` tells a test which boxes were shown, and
    `Window::unlike_drawn_whole` what the window has other than when all of it is drawn at that moment.

  Files: `src/window/alone.rs`, `src/window/asks.rs`, `src/window/moves.rs`, `src/window/unlike.rs`,
  `src/numbered.rs`, `src/randomized_element_tree.rs`, `src/window/reuse.rs`, `src/window/a11y.rs`,
  `src/window/a11y/debug.rs`, `src/window.rs`, `src/view.rs`, `src/elements/part.rs`,
  `src/elements/deferred.rs`,
  `src/elements/mod.rs`, `src/scene.rs`, `src/key_dispatch.rs`, `src/tab_stop.rs`, `src/taffy.rs`,
  `src/taffy/kept.rs`, `src/text_system.rs`, `src/text_system/line_layout.rs`, `src/style.rs`,
  `src/app.rs`, `src/app/context.rs`, `src/platform.rs`, `src/platform/test/window.rs`,
  `src/app/test_context.rs`, `src/elements/svg.rs`, `src/profiler.rs`, `src/profiler/journal.rs`,
  `Cargo.toml`, `examples/svg_animation.rs`.
  Tests: `what_a_layer_paints_after_a_view_in_it_covers_the_view`,
  `a_layer_shows_what_the_box_around_its_view_leaves_of_it`;
  `crates/host/src/render/tests/alone.rs`:
  `a_mark_that_moves_shows_its_own_place_and_no_more`,
  `a_row_that_comes_or_changes_shows_its_own_place_on_its_way`,
  `a_letter_typed_shows_its_field_and_no_more`,
  `an_answer_that_grows_is_drawn_alone_and_its_list_only_as_it_takes_another_line`,
  `a_box_that_comes_to_hold_others_like_it_or_lets_them_go_stands_where_it_stood`;
  `crates/host/src/render/tests/gpui_reuse.rs`: `a_reader_presses_what_was_drawn_alone`,
  `a_scroller_is_a_stop_only_while_none_came_to_a_view_in_it`,
  `a_stop_that_comes_or_goes_draws_no_more_than_the_scroller_it_is_in`,
  `a_view_that_comes_to_defer_an_element_is_drawn_with_the_window_at_once`,
  `what_the_pointer_leaves_beside_a_view_drawn_alone_is_drawn_after_it_and_nothing_around_them`,
  `what_lies_in_no_view_that_keeps_its_drawing_stands_as_a_view_drawn_alone_covers_it`,
  `what_lies_in_no_view_that_keeps_its_drawing_and_goes_by_the_pointer_is_drawn_as_one_covers_it`,
  `a_view_that_one_part_uncovers_and_another_covers_is_drawn_by_where_the_pointer_ends`,
  `what_asks_to_be_seen_draws_no_more_than_the_scroller_it_is_in`,
  `what_a_reader_is_told_anew_draws_no_more_than_the_view_with_the_node_around_it`,
  `a_control_that_had_the_keys_before_it_was_drawn_is_brought_into_sight`,
  `what_grows_is_drawn_once_with_the_views_it_moved`,
  `a_view_that_comes_to_lie_in_more_boxes_or_fewer_stays_in_its_place`,
  `a_view_and_the_one_in_it_stay_in_their_places_as_either_takes_more_boxes_or_fewer`,
  `a_view_that_draws_no_more_than_the_one_in_it_stays_in_its_place`,
  `a_view_laid_out_in_a_size_it_was_given_stays_there_in_more_boxes_or_fewer`,
  `a_view_that_is_all_a_window_draws_fills_it_in_more_boxes_or_fewer`,
  `a_view_that_is_all_a_window_draws_fills_it_as_it_boxes_the_one_it_draws`,
  `a_view_that_draws_more_than_the_one_it_drew_stays_in_its_place`,
  `a_view_told_of_a_change_after_it_outgrew_its_place_shows_it_then`,
  `a_font_that_comes_as_a_view_is_drawn_alone_has_the_window_drawn`;
  `crates/host/src/render/tests/motion.rs`:
  `a_repeating_motion_shows_thirty_frames_a_second_and_wakes_no_pane`,
  `marks_of_different_rounds_are_shown_in_the_same_frames`,
  `a_repeat_outside_what_its_pane_shows_plays_nothing`, `a_repeat_plays_on_in_a_pane_the_window_reuses`,
  `a_repeat_rests_under_reduce_motion`, `a_repeat_inside_a_repeat_moves_with_both`;
  `crates/host/src/render/tests/inputs.rs`: `a_caret_blinks_and_its_view_renders_nothing`;
  `crates/host/src/render/tests/asks.rs`:
  `a_draw_is_for_the_pointer_the_wheel_or_the_program_that_asked`,
  `a_window_told_of_its_bounds_is_drawn_whole_only_at_another_size`;
  `crates/host/src/render/tests/gpui_reuse.rs`: `a_view_found_wrong_is_drawn_once_more_alone_in_the_same_draw`;
  `crates/host/src/perf/draws/tests.rs`: `one_that_wants_no_draw_told_is_told_of_none`,
  `a_draw_of_the_whole_window_that_was_asked_for_names_the_line_that_asked`.
- **A moving picture shows its frames as a part.** The published animated `img` asks for a frame on
  every frame it draws, so a GIF on screen re-renders its whole view at the display's refresh rate
  whatever its frames' delays, and `RenderImage` holds every frame decoded, so what a picture costs in
  memory grows with how long it runs. Here a picture that moves is a `part` that says when its frame
  ends (`Moves::After`), so no view around it renders and the window sleeps while a frame stands.
  `RenderImage::moving` takes the frames as `MovingFrames`, which makes each as it is asked for, and holds
  the one it shows and the next (`src/reel.rs`), which the background executor decodes while the one before
  it stands;
  `RenderImage::new` plays frames that are held anyway the same way. A frame that is late leaves the one
  before it standing and shows as it lands, so a slow machine plays slower and never skips. Late by less
  than its own delay it still ends when it was to, so the rate a display draws at does not stretch the
  pace; later than that it stands its whole delay from when it shows, not no time at all.
  `RenderImage::bytes` is what it holds, however long it runs. The picture itself is at one frame, so
  everything that paints it shows that one and one decoder serves them all, and no method takes a frame's
  index. A frame enters the sprite atlas as it shows, through the window's own image cache, which lets it
  go as soon as another shows, since no round shows it under the same index again. In an inactive window,
  under Reduce Motion or out of sight it stands where it is, decodes nothing, and goes on from there; with
  `StyledImage::was_asked_to_move` it moves under Reduce Motion too, since the person asked for it. A
  picture's loading delay reads the executor's clock, which a test moves itself.
  Files: `src/elements/img.rs`, `src/assets.rs`, `src/reel.rs`, `src/window.rs`, `src/platform.rs`, and
  in `src/svg_renderer.rs` its tests, for the index no method takes.
  Tests: `crates/host/src/render/tests/moving_pictures.rs`:
  `a_moving_picture_plays_and_its_view_renders_nothing`,
  `a_gif_far_past_the_picture_memory_plays_at_its_pace`,
  `a_moving_picture_stands_still_behind_another_window_and_goes_on_from_there`,
  `a_moving_picture_out_of_sight_takes_no_frame`,
  `a_picture_is_at_one_frame_wherever_it_plays`,
  `a_frame_not_decoded_in_time_shows_as_it_lands`,
  `a_frame_shown_long_after_its_time_stands_its_whole_delay`,
  `a_moving_picture_opens_on_its_first_frame_however_long_the_draw_takes`,
  `a_picture_the_atlas_was_told_to_let_go_is_put_back_as_it_plays_on`;
  `crates/host/src/render/tests/plays.rs`:
  `a_picture_moves_under_reduce_motion_where_the_person_asked_for_it`.
- **A moving picture is held, sent elsewhere and asked where it is.** The published `img` keeps the frame it is
  at to itself, so nothing can show how far a GIF has played or take it to another moment. Here a
  `RenderImage` answers it at the time of a draw (`played_to`, `moves`), with how long a round is, which
  `MovingFrames` says; `holds` has it stand and `go_to` sends it elsewhere, wherever it is painted. It is there
  at once by `played_to`, and the frame there shows as soon as the background has decoded it, or at once and with
  nothing decoded where it is one of the two it holds. One sent on meanwhile shows each frame that lands, so it
  goes along with a hand that drags it. Where a picture does not play, one that was sent elsewhere is still
  painted there. `RenderImage::begun_at` has a picture nobody painted yet begin elsewhere.
  Files: `src/reel.rs`, `src/assets.rs`, `src/elements/img.rs`, `src/window.rs`.
  Tests: `crates/host/src/render/tests/plays.rs`:
  `a_picture_goes_once_to_where_it_is_sent_and_is_there_at_every_size`,
  `a_picture_opened_large_goes_on_from_where_it_is`,
  `the_last_word_on_a_picture_counts_wherever_it_is_drawn`;
  `crates/host/src/render/tests/moving_pictures.rs`:
  `a_picture_sent_into_a_frame_it_holds_is_there_with_none_decoded_anew`.
- **A picture may be held in fewer pixels than it has.** `RenderImage::of_fewer_pixels` takes a frame and
  the size of the picture it stands for. `RenderImage::size` answers that size, so layout and every
  `ObjectFit` put the picture where all its pixels would be, and the atlas holds the frame's own. The
  published crate knows one size, so a picture made smaller to save memory would be drawn smaller.
  Files: `src/assets.rs`.
  Tests: `crates/host/src/render/tests/picture_memory.rs`:
  `a_picture_held_in_fewer_pixels_is_painted_where_the_whole_one_is`.
- **What a closure paints can fade.** `Window::with_element_opacity` is `pub`, where the published crate
  keeps it to itself, and `ObjectFit` is `Copy`. The host paints the slices of a light over words with
  the one, and a picture's part keeps the other from draw to draw.
  Files: `src/window.rs`, `src/style.rs`.
  Tests: `crates/host/src/render/text/light/tests.rs`.
- **An animation plays on a clock of whoever plays it.** The published `AnimationElement` keeps when it
  began in the window's state of its element, which the window forgets with any frame that does not draw
  the element at that path: a pane covered for a moment, or one opened beside it. What had played
  plays again, for nobody's act. `AnimationElement::on_clock` takes an `AnimationClock` that its owner keeps
  beside what it plays: a chain goes on, or stays ended, wherever and whenever it is drawn next, and one
  given another clock starts from its beginning, in the same state of what is inside it. Whatever plays
  once for something that happened is given one: the host's motions, ghosts, ripples and arriving
  pictures, and the log's new lines.
  Files: `src/elements/animation.rs`.
  Tests: `crates/host/src/render/tests/motion.rs`:
  `what_played_stays_played_wherever_its_pane_is_drawn_next`,
  `a_move_under_way_goes_on_as_its_pane_moves_and_is_over_once_it_was_covered`,
  `a_look_turned_back_on_its_way_starts_from_where_it_is_drawn`;
  `crates/host/src/render/tests/picture_presentation.rs`:
  `a_picture_whose_pane_is_covered_as_it_fades_goes_on_when_the_pane_is_back`.
- **What moves begins to when its frame was asked for.** The published `AnimationElement` counts from its
  first drawing, which so shows it standing still, and whoever pressed waits for one more frame of the
  display before anything moves. `Window::asked_at` tells when the frame drawn now was asked for: a chain
  begins then, and so do a page, a sheet and an overlay the host begins to move as it draws, so the first
  frame shows it on its way. What is found moved only once it is laid out, such as a name that flies
  between two pages, is drawn on its way there and then, and the chain that plays it on is told when it
  began (`AnimationClock::begun`).
  Files: `src/window.rs`, `src/elements/animation.rs`.
  Tests: `crates/host/src/render/tests/page_motion.rs`:
  `a_page_and_the_name_it_takes_along_are_on_their_way_in_its_first_drawing`;
  `crates/host/src/render/tests/sheet.rs`: `a_sheet_is_on_its_way_in_its_first_drawing`;
  `crates/host/src/render/tests/gpui_reuse.rs`:
  `a_frame_is_asked_for_anew_once_the_one_before_it_is_drawn`.
- **An animation that takes no time is at its end from its first frame.** The published one divides by
  its length, so one of none is no number on the frame it starts in, and the shortest it can play asks
  for a frame more, in which its view is drawn again. A chain keeps its element, and so the state of
  what is in it, while there is nothing to play: the host gives every box that may move such a one, and
  a box that stands still asks for nothing.
  Files: `src/elements/animation.rs`.
  Tests: `crates/host/src/render/tests/motion.rs`:
  `what_stands_still_is_drawn_once_and_asks_for_no_frame`,
  `a_change_that_takes_no_time_is_there_from_its_first_frame`.
- **An animation that moves nothing plays under Reduce Motion.** The published `AnimationElement`
  draws a chain at its end under Reduce Motion, so a delay that keeps something on screen for a while
  takes it away at once: what a person was to read is never shown to those who asked for less
  movement. `Animation::essential` marks such a leg. It plays in its time, and every leg not marked is
  skipped as before.
  Files: `src/elements/animation.rs`.
  Tests: `crates/host/src/render/tests/motion.rs`:
  `under_reduce_motion_what_left_stands_out_its_delay_and_an_entrance_waits_for_none`.
- **A frame limit paces what animates, and never a change.** An inactive window and a hot machine
  space the frames of what animates (`WindowOptions::inactive_frame_interval`, 60 a second under
  `ThermalState::Serious`). The published window spaces its every frame while a next-frame callback
  waits, so one moving mark holds back whatever else on screen has changed. Here a window whose
  content changed draws on the frame it is offered, and that draw leaves the callbacks waiting for
  the frame the limit lets through, so nothing that animates passes the limit by it.
  `VisualTestContext::draw_at_display_frames` and `simulate_display_frame` put a test through the
  same request the platform makes.
  Files: `src/window.rs`, `src/app/test_context.rs`.
  Tests: `crates/host/src/render/tests/motion.rs`:
  `a_frame_limit_holds_what_animates_and_no_change_beside_it`.
- **Where text sits is read without showing a frame.** A platform about to answer its text system
  calls what `PlatformWindow::on_geometry_read` registered: the window draws what changed and
  nothing else, so no next-frame callback runs, no motion moves and nothing is presented. The
  platform keeps the demand it had, and its next frame presents what was drawn, a frame limit or
  not. A whole frame there presented once an answer for as long as anything on screen moved.
  `VisualTestContext::simulate_geometry_read` reads as the platform does and `frames_presented`
  counts what was shown.
  Files: `src/platform.rs`, `src/window.rs`, `src/platform/test/window.rs`, `src/app/test_context.rs`.
  Tests: `crates/host/src/render/tests/motion.rs`:
  `a_read_of_where_text_sits_draws_what_changed_and_shows_no_frame`.
- **What is typed can wait for the answer to a key.** The published window gives a key to whatever has the
  focus as it is pressed. An app whose answer to a key comes later (a view of ours on its own thread moves the
  focus once its next frame has landed) so gets the letters pressed meanwhile in the field the person just
  left. `Window::hold_keyboard` answers a `KeyboardHold`: while one lives, `dispatch_event` keeps each key
  down, key up and modifier in the order it came and answers `DispatchEventResult::held`. Once every hold is
  dropped each is given, in an update of its own, to whatever has the focus by then, and starts a wait of its
  own where it is handed on in turn. What a key nothing takes does is its platform's to say, asked by
  `PlatformWindow::keep_key` as the key is pressed: it writes a text (`KeptKey::Writes`; unless a platform
  says otherwise its character, where no modifier but Shift is down, as gpui-linux writes one), or the
  platform handles the press again from its start (`KeptKey::IsPressedAgain`), outside any update. A platform
  whose untaken key does more than write its character says so there, never here.
  Text that comes without a key (an input method's, a soft keyboard's, a paste) reaches a platform only through
  `PlatformInputHandler`, which meanwhile reads and writes text kept behind the keys, so a composition begun
  in the wait goes on where it lands. No time ends a wait. A press, or the window going to the back, gives
  what waits to the field that still has the focus, since a press says where the next keys go. A soft
  keyboard's own deletions reach only what was typed in the wait. Once nothing waits the platform is told that
  the text it reads is another (`TextInputStateChange::ContentChanged`), whatever the field holds by then.
  `Window::keyboard_moves` hears each step.
  A test writes as an input method does through `VisualTestContext::with_input_handler`, and has its
  platform press a key again through `press_kept_keys_again`.
  Files: `src/window/keyboard_hold.rs`, `src/window.rs`, `src/platform.rs`, `src/platform/test/window.rs`,
  `src/app/test_context.rs`.
  Tests: `crates/host/src/runtime/seat/entity_tests/keyboard.rs`.
- **A text can be only read.** The published platforms know a field that is written in, or none. A field that is only
  read is selected in and copied from as any other, but no keyboard comes up for it and nothing offers to change it.
  `TextInputConfiguration::read_only` says so, which every platform is told of with the rest and may leave unheeded,
  as those with no keyboard on the screen do. What an iPhone and a page do by it: `vendor/gpui-ios` and
  `vendor/gpui-web` READMEs.
  Files: `src/platform.rs`.
  Tests: `crates/host/src/text_input/tests.rs`: `a_field_answers_the_uikit_contract`.
- **A paste key carries its own clipboard item.** Reading the clipboard when the key comes out of a hold
  would give the field or the view whatever was copied in the meantime. The window starts the read as
  the key comes in and keeps it with that key. When the key is given, what has the focus takes the
  item once, during its dispatch: a key that waited goes where the focus is by then, and its paste
  with it. Replaying a previous key during that dispatch cannot borrow the item.
  Files: `src/window/keyboard_hold.rs`, `src/window.rs`, `src/platform.rs`.
  Tests: `a_replayed_prefix_cannot_take_the_next_keys_paste`;
  `crates/host/src/runtime/seat/entity_tests/keyboard.rs`: `a_paste_behind_its_key_is_written_once`,
  `two_pastes_behind_a_key_each_write_their_own`;
  `crates/host/src/render/tests/consumed_keys.rs`:
  `only_the_focused_listener_gets_what_was_pasted_even_if_the_key_waits`;
  `crates/host/src/render/tests/touch_editing.rs`:
  `a_paste_the_view_claims_is_its_key_and_offers_a_picture`.
- **A finger's press or a key leaves the keyboard on the screen up until it is answered.** The published window gives what is
  pressed the focus as the press lands, and once the frame after it is drawn it tells the platform that nothing is
  typed in any more. A phone then puts its keyboard down, though the answer of a Send or a Bold gives the field its
  focus back a moment later, and in a browser the keyboard stays down, since only a finger on a field brings it up.
  After a Return it is letters that go: a phone writes them without a key, through the input handler of the last
  frame, whose field said no from the moment the answer moved the focus until the next frame was drawn.
  Here the focus moves as published, and the platform goes on typing in the field while a `KeyboardHold` taken for a
  finger's press or a key lives (`Window::still_types`): it keeps the field's input handler and is told nothing, and a field
  that is asked whether it takes text answers by `Window::types_in`, not by its focus. Once the last
  one is dropped, the next frame says who has the focus. Where the field has it again, or another field has it,
  nothing was ever told. A field may be gone from the frame drawn meanwhile, and the focus with it only as that is
  drawn: Backspace at the start of a line joins it to the one above, which gets the focus a frame later. The window
  takes the handler out of the frame before then, or a letter typed in between had nowhere to go. Another press meanwhile ends what the hold keeps, not this. A pointer's press is
  as published. The hold is taken as the finger lifts, and the focus moved as it landed. Both are told in one go,
  and a frame may be drawn between them, for a view that moved since it was drawn
  (`Window::draw_moved_at_pointer`). So the tap counts from the landing until all have heard the lift.
  Files: `src/window/keyboard_hold.rs`, `src/window.rs`, `src/platform.rs`, `src/input.rs`.
  Tests: `a_field_a_finger_or_a_key_takes_the_focus_from_is_typed_in_until_that_is_answered`,
  `a_field_that_goes_as_a_key_is_answered_takes_letters_until_the_next_one_is_there`,
  `a_frame_drawn_between_a_taps_landing_and_its_lift_ends_no_typing`;
  `crates/host/src/runtime/seat/entity_tests/keyboard.rs`:
  `the_line_enter_was_pressed_in_takes_letters_until_its_answer_is_drawn`,
  `a_fingers_press_that_gives_the_line_its_keys_back_leaves_the_keyboard_up`,
  `a_fingers_press_that_says_nothing_of_the_keys_ends_the_typing_once_it_is_answered`.
- **Keys that nothing drawn has are heard where the window says.** The published window hears a key at its
  tree's own root while no element drawn has the focus (it was given to a handle the frame doesn't hold, or
  what had it is gone), above every element an app made, so none of the app's bindings answers there and a
  press does nothing. `Window::rest_keys_on` names the handle whose element hears keys and actions then,
  which an app gives its own outermost element. `on_focus_lost` can't cover it: it speaks of a frame that had
  the focus and one after it that has not, and a focus given twice to what isn't drawn makes no such pair.
  Files: `src/window.rs`.
  Tests: `src/shell/panes_tests.rs`: `a_shortcut_is_heard_while_nothing_drawn_has_the_keys`.
- **What floats from an element stays in it for the keys.** The published dispatch tree has one parent for an
  element, the one it is drawn in, and `defer_draw` keeps that right by drawing at the end of the window what
  it still files where it was deferred. The host draws what a view floats (a menu, a dialog, a sheet) in a
  layer of its own at the end of the pane, clipped and ordered there, so the element it floats from was not
  around it: the keys going into a menu left the line it belongs to, and a key pressed in it never went up
  that line. `Window::set_floats_from` names the handle of the element that the keys go up to instead: what
  contains the focus, who is told of it, and where keys, actions and bindings go. The tree of what is drawn
  in what stays the one before, by which views are kept, taken and drawn alone.
  Files: `src/key_dispatch.rs`, `src/window.rs`.
  Tests: `crates/host/src/render/tests/floats.rs`: `the_keys_in_what_floats_from_a_node_are_in_the_node`,
  `what_floats_from_a_node_stays_in_it_as_the_rest_of_the_view_is_drawn`,
  `what_floats_from_a_node_in_a_frame_is_in_it_whoever_draws_it`.
- **The menu the OS lists windows in is marked, not named.** The published macOS platform gives its
  window list to the menu called "Window". `Menu::windows` marks the menu, so one in another language
  gets the list too.
  Files: `src/platform/app_menu.rs`.
  Tests: `src/shell/keys.rs`: `the_window_menu_lists_the_windows_in_every_language`.
- **The test platform remembers being asked to quit.** The published one ignores `quit`, so a test
  could not see an app end with its last window; `TestAppContext::quit_asked` says it was.
  Files: `src/platform/test/platform.rs`, `src/app/test_context.rs`.
  Tests: `src/shell/entities/windows_tests.rs`: `the_app_outlives_its_last_window_until_quit`.
- **The test window takes an accessibility tree as an OS does.** Every adapter keeps what it is told in
  `accesskit_consumer`, which stops the app at an update that is no tree: a node under two parents, one
  told of and not held. The published test window only kept the update, so a drawing that told such a tree
  passed its test and closed the app of whoever had a reader on. `TestWindow` hands each update to that
  same crate, so a test that turned the tree on (`Window::simulate_a11y`) fails where the app would stop.
  Files: `Cargo.toml`, `src/platform/test/window.rs`.
  Tests: `crates/host/src/render/tests/told_walk.rs`: `what_is_told_of_parts_drawn_alone_is_a_tree`.
- **An element says more of itself than one caller knows.** The published `a11y_synthetic_children` keeps
  the last closure it was given, so a text field that says it is required lost its text runs, or the other
  way round. Every closure runs, in the order given.
  Files: `src/elements/div.rs`.
  Tests: `crates/host/src/render/tests/heard.rs`:
  `a_reader_hears_what_is_typed_in_the_field_that_has_the_keys`.
- **What no element draws has a place all the same.** The published `A11ySubtreeBuilder` pushes a synthetic
  child with no bounds that gpui knows of, so a link among a text's words stood nowhere: a reader's cursor
  had nothing to go around, a scroll into view did nothing, and a press at its place missed.
  `push_child_at` takes the child's box in the window and holds it as an element's node is held, scaled,
  in its scroller and moved with a view that is kept. `set_active_descendant` lets such a child be the one
  the keys are on, which the published crate takes from an element alone.
  Files: `src/element.rs`, `src/window/a11y.rs`.
  Tests: `a_synthetic_child_is_held_as_an_elements_node_is`,
  `a_synthetic_child_has_the_focus_only_while_its_element_does`; `crates/host/src/render/tests/links.rs`:
  `a_reader_brings_a_link_out_of_sight_to_where_it_is_pressed`,
  `the_link_the_arrows_picked_is_the_one_a_reader_is_on`.
- **A list beside its field shows a reader where the arrows are.** The published `aria_active_descendant`
  counts only inside the focused element. A combo box's list is no child of its field, so the picked row
  was never told. `aria_active_descendant_of` names the handle whose keys walk the row, wherever the row
  stands.
  Files: `src/elements/div.rs`, `src/window/a11y.rs`.
  Tests: `crates/host/src/render/tests/heard.rs`:
  `a_row_beside_the_field_that_walks_it_has_the_readers_focus`.
- **What scrolls moves by keys.** The published scrollers hear a wheel and a finger alone. An element
  that says `scroll_by_keys` moves by the arrows, Page Up and Page Down, Home and End, from any stop
  inside it that leaves those keys alone. Where it holds no Tab stop and there is something to scroll to
  it is one stop itself, and Space moves it too; one that takes focus already stays the stop it is. An
  element that holds what scrolls says how with `scroll_by_keys_of` and a `KeyScrolled`, which a
  `ListState` is: a list knows no height of a row it has not measured, so by keys it goes a page over
  such rows as the wheel does, and Home and End go to its first and last row
  (`KeyScrolled::scroll_to_start`, `scroll_to_end`).
  Files: `src/elements/div.rs`, `src/elements/list.rs`, `src/tab_stop.rs`, `src/window/a11y.rs`.
  Tests: `a_page_with_no_stop_in_it_is_one_and_keys_read_it_to_its_end`, `a_box_moves_what_it_holds_by_keys`;
  `crates/host/src/render/tests/reached.rs`: `a_list_is_read_by_keys_past_the_rows_it_has_measured`,
  `home_and_end_go_over_rows_nobody_measured_and_a_page_is_a_page_between_them`;
  `crates/host/src/a11y/tests.rs`: `text_that_fits_its_page_is_no_stop`.
- **What a hidden box holds is not built.** The published crate lays out and prepaints everything in a
  box whose visibility is hidden and paints none of it, so a row whose buttons show under the pointer
  builds them each time it is drawn. A `div` with an id that is hidden, `absolute` and of a width and a
  height it says itself leaves them out: nothing around it goes by them. One that has the keys in it
  keeps them. Its hitbox stands as ever, so the pointer finds the same boxes either way.
  - The layout has to know what the paint will say, so an element keeps the hitboxes whose hover it was
    last painted by (`ElementHoverState`) and its next layout asks those where the pointer is now
    (`HitboxId::was_hovered`). The published one keeps the two answers, which only a mouse event brings
    up to date: not a scroll. An element that was not there before is laid out as one the pointer is not
    on, and the first move of a pointer that is on it draws it again.
  - What an element was painted by is its own once that frame stands (`Frame::hovers`). A part whose
    drawing is given up leaves it what the frame before showed, as the pointer's own hit test is that
    frame's again.
  - Where the paint knew better, as with a box first drawn under the pointer, what it holds is drawn
    with the next frame, and the box is not shown before that.
  Files: `src/elements/div.rs`, `src/key_dispatch.rs`, `src/window.rs`.
  Tests: `crates/host/src/render/tests/gpui_reuse.rs`:
  `a_hidden_box_of_its_own_size_builds_what_it_holds_as_the_pointer_shows_it`,
  `a_hidden_box_first_drawn_under_the_pointer_is_shown_by_the_next_frame`,
  `a_hidden_box_that_holds_the_only_stop_of_a_scroller_is_shown_with_it`,
  `words_first_drawn_under_the_pointer_take_its_color_as_it_moves`,
  `a_hidden_box_is_laid_out_by_what_it_holds_where_it_has_no_size_or_takes_room`,
  `a_hidden_box_keeps_what_has_the_keys`.
- **What the keys come to is brought into sight.** In the published window a Tab onto a control below
  the fold of a scroller leaves it there. A control says `seen_by_keys`, and a scroller around it
  `shows_what_keys_reach`: as a key brings the keys to the control, each such scroller moves by the
  least that shows it, for the next frame, and only once, so what is scrolled after stays. Where a
  pointer brought them nothing moves. The app's views answer for theirs in the host, which knows what
  stands over a list (`crates/host/src/render/reached.rs`).
  Files: `src/elements/div.rs`, `src/window.rs`.
  Tests: `crates/host/src/a11y/tests.rs`: `a_control_the_keys_come_to_is_shown_by_every_scroller_around_it`,
  `a_control_shown_once_leaves_the_page_where_it_is_scrolled_after`,
  `a_press_moves_no_page_nor_the_first_key_after_it`.
- **A mark can be painted over what an element holds.** The published crate paints an element's inset
  shadows under its children, as CSS does, so a ring said by `focus_visible` was gone wherever a child
  fills the control: an ink plate, a picture. While that style is worn its inset shadows are painted
  once more after the children, and `shadows_over_children` paints others there whatever has the keys,
  as a list needs for the row its arrows are on. Both are painted in the element's own bounds, so in a
  scroller they stay where they are. `Window::painted_shadows` answers what was painted, for tests.
  Files: `src/elements/div.rs`, `src/window.rs`.
  Tests: `crates/host/src/render/tests/reached.rs`:
  `the_ring_a_view_says_is_the_apps_and_is_over_what_the_control_holds`;
  `crates/host/src/render/tests/keys.rs`:
  `the_ring_round_a_row_is_a_line_of_ink_and_one_of_the_page_whatever_the_row_shows`.
- **A row can hold stops that Tab passes.** A list is one stop of the Tab key and its arrows walk its
  rows, yet each link and button drawn in a row was a stop, so a room was dozens of presses deep. The
  published crate has a tab stop or none, said by each handle, and a view that is kept keeps what its
  handles said. `Window::without_tab_stops` paints what stands in a row the arrows are not on: its
  handles take the keys from a press and keep their place in the order, and Tab goes past them. The
  order's history holds where that begins and ends, as it holds a tab group, since a kept view and one
  drawn alone (`TabStopMap::graft`) put stops back from the history and paint nothing.
  Files: `src/tab_stop.rs`, `src/window.rs`.
  Tests: `crates/host/src/render/tests/keys.rs`.
- **A window draws its content larger, as a browser zooms a page.** The published window's scale is the
  display's alone, so an app whose text is asked for at twice the size would have to scale every length it
  writes, and would miss some. `Window::set_zoom` draws what is laid out that many times its size: the scale
  factor is times it, the room there is to lay out in is over it, and what the platform hands in (a press, a
  scroll, where the pointer is, the insets) is divided by it as it comes, so an element meets only its own
  pixels. What goes out to the platform (where the caret is for an input method, the window's menu, its client
  inset, corners and input region) is times it again. `Window::bounds` stays the platform's.
  Files: `src/window.rs`, `src/interactive.rs`.
  Tests: `crates/host/src/a11y/tests.rs`: `a_window_drawn_larger_is_pressed_where_it_is_drawn`.
- **A mouse's side button is a stroke of the key table.** The published window gives every mouse button to
  the mouse listeners under the pointer alone, so an app that goes back on one needs a listener on each part
  of the window that keeps the pointer to itself, and whatever listens for any button there hears the press
  as well. Here a press of a `MouseButton::Navigate` is first a keystroke, `mouseback` or `mouseforward`
  (`MouseButton::stroke`) with the modifiers held, resolved as a key is from what has the focus. A press an
  action takes goes no further: no mouse listener hears it, its release, or that the button is down while
  the mouse moves, and neither do the keystroke interceptors and key listeners, since no key was pressed.
  One that no binding has, or that its action lets propagate, goes to the mouse listeners as before.
  Files: `src/window/bound_buttons.rs`, `src/window.rs`.
  Tests: `crates/host/src/render/tests/side_buttons.rs`:
  `a_side_press_a_binding_takes_reaches_no_listener_and_another_reaches_every_one`; `src/shell/panes_tests.rs`:
  `a_mouses_side_buttons_and_the_keys_walk_the_tab_in_front_back_and_forward`,
  `a_mouses_side_buttons_walk_the_places_of_a_window_of_its_own`.
- **Files dragged in are dragged by the mouse.** While the last input was a key, nothing under the pointer
  counts as hovered. The published window hears of a drag from another program through `FileDropEvent` alone
  and does not take it for the mouse, so after a key no element lights up under the files and the drop
  reaches none. Here such an event says the mouse is in use, as a move and a press do.
  Files: `src/window.rs`.
  Tests: `crates/host/src/render/tests/file_drop.rs`:
  `files_dropped_after_a_key_reach_the_node_they_are_let_go_over`.
- **A test reads the words a frame painted.** The published window keeps no record of its text, so
  nothing tells a word drawn from a word a screen reader is given. `Window::painted_words` lists each
  string an element drew, with where, in builds with `test-support` alone. They are kept among the
  frame's debug bounds (`Debugged`), so a part drawn again from what is kept brings its own along.
  `Window::drawn_as` lists where a `debug_selector` was drawn, every time it was.
  Files: `src/window.rs`, `src/elements/text.rs`.
  Tests: `crates/host/src/ax/tests.rs`, and every screen of the shells' tests, by AX-125.
- **It builds with the app's Rust.** `GpuiBorrow` ends its lease in a `Drop` of its own, as gpui-pre
  0.3.10's did, where the published one keeps it in `std::mem::DropGuard`, which the Rust that
  `rust-toolchain.toml` names does not have (`vendor/gpui-macros` is kept for the same reason and says when
  it goes).
  Files: `src/app.rs`.
  Tests: none, nothing of the app builds without it.
- **What the person asks of every app reaches the app.** The published crate hands on the system's dark mode
  and text size and none of its other accessibility settings, so each reader would have to ask each OS for
  itself. `App::accessibility_preferences` answers two more, less motion and more contrast, and
  `on_accessibility_preferences_change` says when either changed. A setting an OS does not have reads as not
  asked. The text size keeps its own pair, `text_scale_factor`: every OS says its change apart from these.
  The test platform answers all three as a test has its person set them.
  Files: `src/platform.rs`, `src/app.rs`, `src/platform/test/platform.rs`, `src/app/test_context.rs`.
  Tests: `accessibility_preferences_are_read_and_followed`; `crates/host/src/motion.rs`:
  `less_motion_is_what_the_system_asks_as_it_changes`.
- **A test turns the system light or dark.** The published test platform's system is light for good, so what an
  app does as the system turns with none of its windows open could not be tried.
  `TestAppContext::simulate_system_appearance` turns it: `App::window_appearance` answers it from then on, and a
  window opened later appears so.
  Files: `src/app/test_context.rs`, `src/platform/test/platform.rs`, `src/platform/test/window.rs`.
  Tests: `src/shell/entities/windows_tests.rs`:
  `a_window_opens_in_the_look_the_system_took_while_none_was_open`.
- **A test counts what a press on the title bar asked of the window.** The published test window panics as it is
  asked to go with the pointer and forgets a double press on its title bar, so what moves a window the app draws the
  top of could not be tried. `VisualTestContext::window_moves_started` and `titlebar_double_clicks` count both.
  Files: `src/app/test_context.rs`, `src/platform/test/window.rs`.
  Tests: `src/shell/screens_tests/title_bar.rs`.
- **A copy says whether it was made.** `write_to_clipboard` answers nothing, and a browser may refuse a write, late.
  `write_to_clipboard_async` on `Platform` and `App` resolves once the clipboard has the item, or to the
  `ClipboardWriteError` it was refused with, as `read_from_clipboard_async` does for a read. A platform that takes a
  write as it is asked keeps the default, which is ready at once. `TestAppContext::refuse_clipboard_writes` refuses as
  a browser does.
  Files: `src/platform.rs`, `src/app.rs`, `src/app/test_context.rs`, `src/platform/test/platform.rs`.
  Tests: `crates/host/src/runtime/clipboard.rs`: `a_copy_is_done_only_once_the_clipboard_has_it`;
  `src/shell/ink.rs`: `a_copy_button_says_for_a_moment_how_each_press_went`.
- **A copied SVG has a PNG beside it where few programs read an SVG.** On an iPhone and on a page
  `App::write_to_clipboard` and its `_async` hand the platform both (`ClipboardItem::with_svgs_as_png`): UIKit draws no
  SVG, and Safari and Firefox take none on a clipboard. `Image::to_png` makes that PNG and the one `vendor/gpui-linux`
  offers of any picture. AppKit reads every format that is copied, so a Mac is handed the item as it is.
  Files: `src/platform.rs`, `src/app.rs`.
  Tests: `a_copied_svg_has_a_png_of_its_own_size_beside_it_and_nothing_else_has`.
- **On a page a pasted file's path is no words.** `ClipboardItem::text` answers the paths of an item that has files and
  no words, which a text field then types. A page's paths are the names `vendor/gpui-web` holds the browser's files
  under, so there the item has no text, as one that holds a picture has none.
  Files: `src/platform.rs`.
  Tests: `crates/web-shell/src/page.rs`: `a_pasted_files_path_is_no_words`; what a field does with such an item,
  `vendor/gpui-base/src/input/base/state.rs`: `test_paste_without_text_leaves_the_selection_alone`.
- **A window keeps its picture until what goes with it is there.** The published window is drawn at its next frame
  whatever else is on its way, so an app that gives a window another size and other content shows the new content in the
  old size, and one that moves a part of a window to a new window shows it in neither. `Window::hold_picture` answers a
  `PictureHold`: while one lives the window is never dirty to whoever draws it, so no frame, no press and no read of
  where text sits draws it, and a press lands on what is seen. Its entities go on changing, `on_next_frame` is answered
  as before, and the platform may show the same frame again. Dropping the last one asks for the frame that shows all of
  it. A platform that lost its pictures draws the window whatever holds it.
  Files: `src/window/picture_hold.rs`, `src/window.rs`.
  Tests: `what_changes_while_the_picture_is_held_is_drawn_as_one_frame`; `src/shell/entities/windows_tests.rs`:
  `a_pane_on_its_way_to_a_window_of_its_own_is_seen_until_that_stands`.
- **A window can show nothing and go on being drawn.** Where an app can't put a window behind another, as on Wayland, it
  can only take what it shows off the screen, and one that is unmapped is placed anew as it comes back.
  `Window::set_shows_nothing` presents an empty scene in place of the one that was drawn: the window keeps its place, its
  entities, its scrolling and its accessibility tree, and the whole of it is presented as it shows itself again. What
  stands behind it is seen only with a transparent ground, and pressed only with an empty input region, which the caller
  sets. `VisualTestContext::primitives_shown` says how much the last frame presented held.
  Files: `src/window.rs`, `src/app/test_context.rs`, `src/platform/test/window.rs`.
  Tests: `a_window_that_shows_nothing_is_drawn_all_the_while`; `src/shell/entities/windows_tests.rs`:
  `where_no_window_can_be_let_down_the_others_show_nothing_while_one_asks`.
