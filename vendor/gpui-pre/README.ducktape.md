# gpui-pre, ours

The GPUI core is outside the app's workspace: as a member, every optional feature it
has would resolve, and its hot reload's and stacker's crates would enter `Cargo.lock`.
Published sources and the Apache-2.0 license retained.

## Changes

- **The window owns each scroll gesture.** The published scrollers (`div`'s `overflow_scroll`,
  `list`) each took their own share of every `ScrollEvent` under the pointer, so one wheel turn or
  trackpad swipe moved a page and the table inside it at once. Now each scroller offers itself from
  its capture-phase listener (`Window::offer_scroll`, a `ScrollOffer`: its `ScrollTargetId`, axes,
  offset, reach), the window picks one scroller and one axis when the gesture's first movement
  arrives (`scroll_gesture.rs`), and only that scroller moves, by `Window::scroll_take` in its
  bubble-phase listener, until the gesture ends. A gesture runs from `TouchPhase::Started` to
  `Ended` or `Cancelled`, through a touch fling's momentum; an event with no phase (a wheel notch,
  a Mac fling, X11, the web) is a gesture of its own. The pick: along the gesture's main axis,
  the innermost scroller with room that way, else the innermost along that axis; with none, the
  innermost one-axis scroller across it that does not `restrict_scroll_to_axis` takes it across.
  The published per-element axis lock (`OngoingScroll` in `div`, a 28 ms gap between events) is
  gone from `div`; `OngoingScroll` itself stays for gpui-base's own areas, which give it the
  executor's time (`filter_at`, public here). A region beside a
  scroller that scrolls it (a scroll bar's gutter) offers the scroller's own `ScrollTargetId`
  (`ScrollHandle::scroll_target`, `UniformListScrollHandle::scroll_target`,
  `ListState::scroll_target`), so the scroller itself moves and nothing else does. An element that a
  sideways drag moves though it scrolls nothing (a row pulled aside) contends the same way with
  `on_pan` and its `PanWay`, so a pull is never split with the list around it or a block that
  scrolls inside it, and it hears only its own, `Started` first: the window's gesture can have
  started before without moving, when a finger catches a glide. A finger that lands while a pan's
  own glide goes on catches nothing (`ScrollOffer::pans`), so it can tap.
  A sheet contends so too, by `PanWay::Down` and, while it can still grow, `PanWay::UpOrDown`: a
  finger alone pulls it (a wheel or a trackpad scrolls what is in it), and what scrolls inside it
  hands a pull down over once it stands at its start. One that can grow takes a pull up before a
  scroller inside that stands at its start (`ScrollOffer::grows`), as UIKit's sheet grows to its
  next detent before its list scrolls.
  `Window::is_scrolled_by_a_gesture`, asked while an element is prepainted, says whether a gesture
  or its glide is moving a scroller around that element up or down, and so tells what a finger
  moved from what the program did; `div`, `list` and `uniform_list` say what stands in them
  (`Window::with_scroller`). Tests: ducktape's host `render/tests/pans.rs`,
  `render/tests/detents.rs` and `render/tests/sheet/touch.rs`.
- **What a finger threw is told as it lets go.** The published recognizer kept a finger's speed to
  itself, for the glide it plays after a scroll, and left a `TouchDragEvent` with none; so each
  element that is let go of in motion measured a speed of its own from the moves it heard, and a
  flick shorter than its sample read as standing still. `Window::touch_throw`, read at the `Ended`
  of a finger's `ScrollEvent` or `TouchDragEvent`, says the speed the recognizer took for it and
  how much further a scroller thrown so fast would go (`TouchThrow`), by the same tracker and the
  same `ScrollPhysics` for both; it is `None` for a finger that had stopped first. The recognizer
  tells time by `BackgroundExecutor::now`, as the animations do, so a test throws at the speed it
  means with `advance_clock`. Tests: ducktape's host `render/tests/sheet/touch.rs`
  (`a_short_flick_goes_the_way_it_was_thrown`,
  `a_finger_that_stops_before_it_lets_go_throws_nothing`).
- **A list's reach passes its edge while rows are left.** A `list` knows how far it scrolls only
  from the rows it has measured, an unmeasured row counting as no height, and the published one
  stopped measuring once its rows reached the viewport's bottom plus its overdraw. With no
  overdraw, rows ending exactly on that edge (where its own clamp leaves it after each wheel turn)
  kept the next row unmeasured, so its reach (`max_offset_for_scrollbar`, the reach its
  `ScrollOffer` gives) said it was at its end with rows still below, and the wheel stopped there.
  It now measures until its rows pass the edge, so its reach ends short of its last row only when
  no row is left.
- **A list measures the items it has not laid out a view ahead per frame, while its owner asks.** The published list
  counts an item it has not measured as no height, unless its owner gave every item one uniform
  hint up front, and forgets every measured height when its width changes; so a list that lays
  out only the items in view reaches only as far as those, and the published `measure_all` gets
  the whole reach by laying out every item in one frame, again at each new width.
  `ListState::set_measures_ahead` makes each prepaint, after the items it lays out, measure the
  items not measured yet in order (reached through the tree's `unrendered_count`, never a walk of
  every item) until those it measured fill the list's height, and ask for another frame while any
  is left (`StateInner::measure_ahead`); a new width keeps each item's last height as its hint
  until it is measured again. The reach and scrollbar are the sum of every item's real height a
  few frames after the list opens, and no frame lays out more than its view and one view of items
  ahead (the host's List node, when the view sent every row).
- **A view that draws again keeps the cached views in it that did not change.** The published
  crate reused a cached view only while nothing around it drew: a view that drew again set the
  window refreshing for as long as it did, so one changed row laid out and painted its whole pane.
  The rule now is one for every cached view (`window/reuse.rs`): it draws again when it, or a view
  in it, was marked, or when what it took from around it moved (its bounds, content mask, text
  style, rem size, opacity, transform, or the hitbox of a group it asked for, also where there was
  none), and is taken whole from the last frame otherwise, whatever its parent did.
  - Its records are kept as ranges from the start of the cached view around it
    (`Around::Window`, `View`, `Deferred`), so a view replayed whole carries those in it with
    nothing to move. One found under another view than last frame draws. A deferred element has no
    identity of its own from frame to frame, so each drawing of one has a number (`DeferredId`),
    which it keeps while it is taken whole. What lies in it names the drawing it was in, and is
    found by where the last frame put that one.
  - `Entity::retained` and `AnyView::retained` are `cached` for a view whose size is its content's
    own. It keeps its layout nodes too, so the layout around it asks it for a size without a
    render. A clean one that has to draw anyway, as when it only moved, renders into the nodes it
    kept, and takes each measured leaf at the size it settled on. One that comes out otherwise
    than it was kept, as an animation does when it moves between the frames it asked for, draws
    once more, and until then the engine asks each measured leaf it took again: a size it holds is
    the answer of the element that gave it, never of the one that took its node.
    `ViewElement::holding` lets a cached view's drawing hold a value for just as long as it is kept.
  - What cannot be known until a view is painted (a look its hover changed, an autoscroll that
    took its drawing back) puts it in the window's `again` set, and the window draws once more
    before it presents. That set only grows, so it ends.
  - A mark is never lost. `App::notify` finds the windows that hold a view by the entities their
    last frame touched, and a reused view answers for the ones it touched when it drew, as a
    deferred element does for its own: those are in no view's, since it is drawn after them. The
    published `detect_accessed_entities` left out those another view had touched first in that
    frame, so a view reused a frame later could be missing from the set, and its notify found no
    window until something refreshed. The set is now whole, paint included. It decides nothing
    else: a view that only reads an entity is still redrawn by a notify on itself or on a view in
    it, never by that entity's. A mark made during a draw counts for every view the draw has not
    reached; one made for a view already drawn, by itself or by one it holds, waits for the next
    frame and asks for none.
  - A replayed view's accessibility nodes, their bounds, listeners and focus come with it, when
    the last frame built its tree whole; the published one dropped them. A drawing that
    `Window::transact` takes back takes its nodes with it. `Window::simulate_a11y` turns the tree
    on in a test, and `Window::hitbox_index` is a hitbox's place in the frame shown, by which two
    listeners over one point tell which lies in front whatever frame each was drawn in.
  - What a view asks the window as it draws is an input to its drawing, as its bounds are: who has
    the keys (`FocusHandle::is_focused`, `contains_focused`, `within_focused`, `Window::focused`),
    whether the window is in front or under the pointer, and which kind of input came last. Its
    drawing keeps the answers (`Answer`), and a frame draws again the views that would be answered
    otherwise. The published crate refreshed the window when any of these moved, so a press in
    another pane drew every pane twice, and one in another window three times. What moves an answer
    asks for a frame (`Window::ask_again`) and never refreshes, and a new thing to ask the window
    that no notify tells of is a new `Answer`.
  - A press, a release and a tooltip mark the view they are in and refresh nothing. So a handler
    that changes what another view shows notifies that view: no redraw hides one that does not.
    A drag still refreshes, since every place it may be dropped on draws by it.
  - A look a hover gives goes by what was painted. The published listener compared the pointer
    with what the last mouse move had said, so an element drawn under a still pointer (a row
    scrolled there, a menu that opened there) kept the look as the pointer left, until something
    refreshed; and one with no id never drew for its hover at all. It hears every mouse event, as
    a press may be the first to find the pointer elsewhere (`Window::on_any_mouse_event`).
  - `Window::refresh` still draws everything. The lines a kept text shows stay shaped through it
    (`HeldLines`).

  Tests: ducktape's host `render/tests/gpui_reuse.rs`.
- **Truncated nowrap text is one line.** Two styles say two things. `WhiteSpace::Nowrap` alone says
  "no soft wrap": the text keeps its hard line breaks, as the published crate has it, which is how a
  code block draws its lines in a box that scrolls sideways. `Nowrap` with a `text_overflow`
  (`truncate()`) says "one line, cut at the end". The published `TextLayout::layout` still split
  such text at each `\n` and drew every line; it now lays it out with each `\n` and `\r` as a
  space. The text keeps its byte length, so runs, indices and selection ranges keep their offsets.
- **Picture resolution.** `Window::max_image_side` exposes the sprite atlas's tile limit so a picture clipped by a viewport can ask for its actual display resolution without exceeding a device texture.
- **Paint through a transformation.** `Window::with_element_transform` (paint phase) draws what its
  closure paints through a `TransformationMatrix`, composed with any already in effect; the host
  scales and turns a box with it. Around its children's prepaint, where nothing is painted, the
  same call only says how they will be painted, which a cached view among them has to know before
  it is reused. Quads, shadows, underlines and image and emoji sprites carry the
  matrix (`Quad` grew `transformation` and `pad` to 192 bytes, `Shadow`, `Underline` and
  `PolychromeSprite` grew `transformation`), glyph sprites compose with it, an svg's own matrix
  composes under it and a path's vertices are mapped on the CPU. A content mask pushed inside is
  in the element's own frame and the clip at entry stays exact; the scene orders a primitive by
  its painted box (`Primitive::painted_bounds`). Layout and hit testing are unchanged, and a
  surface is not transformed. Every renderer's shaders read the grown records (`vendor/gpui-apple`
  Metal, `vendor/gpui-wgpu` WGSL and WebGL); the published `gpui-pre-windows` HLSL does not.
- **Animations keep the executor's time.** `AnimationElement`, `SpringAnimationElement` and an
  animated `img` (its frames and its loading delay) read `BackgroundExecutor::now`, the real clock
  in an app and the test scheduler's in a test, where the published ones read `Instant::now`. A
  test steps them a frame at a time with `advance_clock` and never waits on real time.
- **A moving picture plays in the scene.** The published animated `img` asked for a frame on every
  frame it drew (`Window::request_animation_frame`), so a GIF on screen re-rendered its whole view
  at the display's refresh rate whatever its frames' delays, and `RenderImage` held every frame
  decoded, so what a picture cost in memory grew with how long it ran. Now the scene plays it as
  below (`Window::paint_moving_image`, `MotionRound::Kept`, `PaintPose::tile`): no view renders,
  and the window sleeps while a frame stands. `RenderImage::moving` takes the frames as an iterator
  and holds the one it shows and the next (`src/reel.rs`), which the background executor decodes
  while the one before it stands; `RenderImage::new` plays frames that are held anyway the same
  way. A frame that is late leaves the one before it standing and shows as it lands, so a slow
  machine plays slower and never skips. Late by less than its own delay it still ends when it was
  to, so the rate a display draws at does not stretch the pace; later than that it stands its
  whole delay from when it shows, not no time at all. `RenderImage::bytes` is what it
  holds, however long it runs. A window's atlas keeps the last frame it drew and the one before it
  (`MovingTiles`). The picture itself is at one frame, so everything that paints it shows that one
  and one decoder serves them all; the scene holds it weakly, so it never puts a dropped one back.
  In an inactive window, under Reduce Motion or out of sight it stands where it is, decodes
  nothing, and goes on from there. Tests: ducktape's host `render/tests/moving_pictures.rs`.
- **A stepped animation wakes its view at its next step.** The published `AnimationElement` asked
  for a frame on every frame it drew, however its value moved, so a stepped or held animation
  re-rendered its whole view at the display's refresh rate. `Animation::with_steps(n)` declares
  that the eased value only changes where normalized time crosses a multiple of `1/n`; the element
  keeps one timer for the next crossing (`AnimationState::next_step`) and notifies its view then. A
  leg that ends and hands over to the next still asks for one frame; an animation without steps is
  unchanged. The position into a leg is kept in whole nanoseconds and the crossing is booked in
  integers, so the wake lands on the step itself rather than where f32 rounding puts it; the delta
  the easing reads is taken from that position in f64.
- **A repeating motion plays in the scene.** The published crate has one way to move an element
  for as long as it stands: `AnimationElement`, which notifies its view on every frame, so a
  loading circle re-rendered and laid out the whole pane it stood in at the display's refresh
  rate. `Window::with_motion` (paint phase; `PlayedExt::played` for an element) records what its
  closure paints as a `PaintMotion` of the frame's `Scene`: a round, a delay, a pose at each
  point of the round (`PaintPose`: a transformation, an opacity, one solid colour shown for
  another wherever it is painted inside, another tile for a picture) and the box it stays within.
  With nothing else to draw, `Scene::advance` moves those primitives where they lie and the window
  presents: no render, no layout, no paint, and no present when nothing moved (a stepped pose
  between two steps). What moves smoothly is shown thirty times a second (`SHOWN_A_SECOND`) and
  never at the display's rate, because a present is the whole window drawn again: at a phone's
  120 Hz one small mark beside an agent at work had the phone draw its whole screen 120 times a
  second for as long as the agent worked. A
  cached view's replayed paint keeps its motions, every motion shares the app's animation clock
  (so one that appears joins the round under way, and its delay is where in the round it stands),
  what lies outside its clip plays nothing, an inactive window or a hot machine limits its frames,
  and Reduce Motion draws the start of the round of every motion not marked `essential`. Layout
  and hit testing stay at rest, and a surface does not move. A motion that only moves from step to
  step says so (`MotionRound::Even`, or `Kept` where something else keeps the steps, as a moving
  picture does). The window asks for no frame and keeps one timer for the next moment something it
  plays moves (`Window::settle_motion`), so a blinking caret costs a present a step and no display
  link in between, and marks that move smoothly keep to the same moments of the clock, however many
  stand. `App::motion_clock` is the clock they share, for
  a round that starts at a moment of its own; one that starts as it is laid out or painted takes
  `Window::draw_clock`, the one time the whole draw is posed at. `Window::simulate_motion` is a display frame in a
  test, and `VisualTestContext::simulate_scheduled_frame` one the window asked for. Tests:
  ducktape's host `a_caret_blinks_and_its_view_renders_nothing` and
  `a_repeating_motion_shows_thirty_frames_a_second_and_wakes_no_pane`.
- **A frame limit paces what animates, and never a change.** An inactive window and a hot machine
  space the frames of what animates (`WindowOptions::inactive_frame_interval`, 60 a second under
  `ThermalState::Serious`). The published window spaced its every frame while a next-frame callback
  waited, so one moving mark held back whatever else on screen had changed. Now a window whose
  content changed draws on the frame it is offered, and that draw leaves the callbacks waiting for
  the frame the limit lets through, so nothing that animates passes the limit by it.
  `VisualTestContext::draw_at_display_frames` and `simulate_display_frame` put a test through the
  same request the platform makes. Test: ducktape's host
  `a_frame_limit_holds_what_animates_and_no_change_beside_it`.
- **Where text sits is read without showing a frame.** A platform about to answer its text system
  calls what `PlatformWindow::on_geometry_read` registered: the window draws what changed and
  nothing else, so no next-frame callback runs, no motion moves and nothing is presented. The
  platform keeps the demand it had, and its next frame presents what was drawn, a frame limit or
  not. A whole frame there presented once an answer for as long as anything on screen moved.
  `VisualTestContext::simulate_geometry_read` reads as the platform does and `frames_presented`
  counts what was shown. Test: ducktape's host
  `a_read_of_where_text_sits_draws_what_changed_and_shows_no_frame`.
- **The test platform remembers being asked to quit.** The published one ignores `quit`, so a test
  could not see an app end with its last window; `TestAppContext::quit_asked` says it was.
- **A wrapped text is cached by how many lines it may take.** `LineLayoutCache` kept a wrapped line
  by its text, font and width alone, so a text drawn by its first lines (`line_clamp`) and then
  whole at the same size and width got the short one's breaks back: the lines left out were one line
  that ran past the edge. `max_lines` is part of the key now. Test: ducktape's host
  `a_text_unfolded_from_its_first_lines_wraps_to_its_end`.
