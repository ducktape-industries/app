# Drawing a view's tree

A seated view's tree is drawn by a `ViewTree` (`crates/host/src/render.rs`)
that its pane holds as a cached gpui view. gpui reuses the tree's last
drawing while nothing under it moved, and renders it again otherwise. The
stages here say how often each happened and what a render cost. They land
under the seat's key once a widget owns the tree. Times are µs.

## The owners of a tree

What a change draws is an owner, not the tree. Each container a view gives an
id, each overlay, and each `List` and `UniformList`, is a gpui view of its own
(`Boundary` in `crates/host/src/render/boundary.rs`), as large as what it
holds. A change notifies the owner it stands in, and gpui draws and shows that
one alone, with nothing around it (`vendor/gpui/README.ducktape.md`, A part of
the window is drawn and shown with nothing around it). Where the change gave it
another size, the nearest owner that holds all it moved is drawn with it, and
the others in that one keep their drawing. So an answer that grows on its last
line costs its row, and one that takes another line costs the list around it
(`crates/host/src/render/tests/alone.rs`).

- Whether a node is an owner is decided by the node alone (`owns`), never by
  what it holds now. gpui files the state of everything inside a view under
  that view, so an owner that came and went would drop a scroller's place or a
  running motion each time.
  A view sends an overlay with nothing open as a container under the same id,
  so an overlay is an owner as that container is: were it none, a dialog that
  opened would play again every motion that had ended under it.
- The root, two nodes at one path, and what an open layer holds (a sheet, a
  deferred menu, an anchored card, an overlay's second child) are no owners:
  their layer is drawn whole with the owner that places it, in each drawing of
  the tree. What places something in a layer that another gpui view draws is
  drawn in the same frame as that view (`Window::drawn_in`).
- A node that goes on moving (`moving::goes_on`: one that repeats, or follows a
  voice) is an owner wherever it stands, in an open layer too, with an id or
  without one: it draws thirty times a second, and nothing else with it. What it
  recolours in the nodes it holds is `Recoloured`, handed down with `Inherited`.
- What an owner takes from around it is `Inherited`: that nothing in it may be
  selected, that something around it is faded, its place among its rows where a
  reader is told of one, and the size a held resize gives it. When one of them
  moved, its parent notifies it as it places it.
- The size of the body a view stands in is no part of that. A sheet alone goes by
  it and asks for it as it is drawn (`supplies::Body`), in the tree or in a frame
  that shares its layer, so another size marks what holds a sheet and nothing else
  (`ViewTree::set_body`). With none open nothing is drawn for it. With one open the
  tree whose layer it lies in is drawn with it.
- What a node draws by something elsewhere in the tree is told to its owner by
  whatever moves that: the shell's controls going to another title row
  (`find_title_row`), a name taking another node's motion to a path
  (`owners_below`). A scroller moves by more hands than one (a wheel, a finger,
  its bar, a row it is asked to show), and each of them draws some of the tree.
  What the tree does once in a frame that draws any of it is `ViewTree::passes`,
  run by the first of it to be drawn, so there the tree tells the owners of what
  follows a scroller whose share of the pose has changed (`Follows::scroll`,
  `left_behind`), and the shell that floats its controls over the title row
  (`tell_of_title_row`). A layout moves a scroller too, as a list that opens at
  its end or gains a row, so the tree asks once more when the draw is over
  (`passed`), and who is left behind draws in the next frame. That draw is not
  followed by another of its kind: a head that shrinks as its list moves makes
  room in that list, which could move it back for ever.
- State the tree keeps for a node (its links, claims, pictures, motions) is
  held by the drawing of the owner it stands in (`Owned`), so a row that
  scrolled away leaves none behind, and one that was kept keeps its own. What
  outlives a drawing must not hold it: how a field draws its tokens is kept with
  the field, so it reaches its owner by `Standing::while_drawn`. A node
  that a name (`Moves::name`) takes to another path has its motion taken
  there from the drawing it was in, for the next drawing alone
  (`Moving::follow`). A list draws the rows in sight and the one that holds the
  keys (`ViewTree::row_typed_in`), so a name can lead to a row that is not
  drawn: the node is then drawn leaving past that edge of
  the list, for as long as it is not drawn where it stands (`Ghost::to`), and
  one from such a row comes in over the edge (`Start::Past`).
- What is drawn again with no node of the tree moved is a part (`ViewTree::part`)
  and an owner too: what its drawing holds is its own (`Owned`) and goes with it,
  and nothing of it is left to the owner around it, which is not drawn again. The
  pixels of a field are one ([Fields](#fields)). What leaves the tree is another,
  and each step of its way draws it and nothing else: a line that rolls through a
  list on every act of a network is on its way much of the time, and whatever is
  drawn in the same frame waits for it.
- What leaves is drawn by the nearest container with an id that held it and stands
  on, over all that holds (`ViewTree::stage`), at the place it had there, so it goes
  where a layout, a scroll or a motion takes the container, is cut as the container
  cuts, and is gone when the container is. Only a height on its way does not cut it
  (`Fold::over`): dust rises past the place that closes behind it. A list draws its
  rows as it lays them out and a row with no id is no one row, so neither holds what
  leaves and the container around them does. Each container that may have to, which
  the tree says and no drawing (`Index::holds_an_exit`), marks where it stands, and
  one that a frame brings a first exit below is drawn again for its mark. The root
  draws the rest where it stood in the window: what nothing holds that stands on,
  what lay in a layer, which stands by the window and not by what holds it, and what
  a name took out of a list's sight. A menu leaves in the layer it stood in, so one
  that lies past its pane leaves whole. All of them set off in the first drawing
  after they left (`Moving::begin`), since where the frame before had them is known
  only then.
- What is drawn over the window (`gpui::deferred`) is drawn with all of the
  window, and no view around it is drawn alone for as long as it is there. A tree
  whose layer lies over the window (`set_over_window`, the sidebar's) puts it
  there only while a menu or a tooltip is in it (`OverWindow`).
- A framed view is kept the same way: a change beside its frame leaves its
  drawing. What it puts in a layer of the tree around it (a frame that shares
  the pane's layer) is placed again in each drawing of that tree, which empties
  the layer, and with nothing there the frame is not drawn for it
  (`ViewTree::frames_place_again`).
- An owner that is laid elsewhere at the size it had is not drawn again: its last
  drawing goes there, as it goes along with a scroll. So a row that grows draws
  none of those under it, and a column of one width is not drawn as the edge of
  its pane is dragged. One in which something slides to its new place is drawn,
  and one that comes to lie at another part of a device pixel, if an edge in it
  is snapped otherwise there (`LastDrawing::is_laid_alike`).
- An owner that is given another width is drawn only if something it shows goes by
  that. So of the rows of a pane whose edge is dragged, those are drawn whose words
  wrap otherwise, or that have a shadow, something at their right end or something
  cut. A background and a border are not among it: gpui has them follow the box
  they are of. What a row shows only under the pointer costs nothing while the
  pointer is elsewhere. An element of the host's own says how much of its
  box it shows (`Element::shows`, `Canvas::showing`): one that says nothing has the
  row that holds it drawn at every width
  (`crates/host/src/render/tests/gpui_reuse/fit.rs`).
- An owner that shows nothing of the width itself is not drawn for one in it that
  does. gpui takes what is the owner's own from the last frame and draws the one
  in it in its place there, so a list that is given another width costs neither
  the pane, the page nor the rows it lies in
  (`crates/host/src/render/tests/gpui_reuse/around.rs`). An owner that puts
  something in a layer of the tree is drawn with what it holds.
- A node with a motion that is at rest costs its row nothing there. Where it was
  drawn is kept for the next drawing to set out from, and that one asks where the
  last frame had it (`Stood::was`), so the row need not be drawn to tell. Only a
  node that slides to its new place asks where the layout has it, and is drawn as
  that changes. Where a scroller goes along with what a person opened in it, the
  layout says nothing of that for what stands above, so all that slides is drawn
  (`Owned::slides`). None slides in the draw that gives its ground another box, which is
  the tree's or that of the page or the sheet around it (`Ground::is_still`),
  whatever box it was drawn on last (`crates/host/src/render/tests/widths.rs`). A
  page is a ground only on its way: once it has come to rest, what it holds stands
  on what is around it, drawn again since or not (`Ground::stood`).
- A scroll draws the rows it brings in sight that were drawn far from there, once
  each, and no other, in a plain box as in a list. The last drawing of every
  other row stands and goes with the scroll, in sight, cut by an edge and out of
  sight, with all it holds: its motion, scroll, focus and words, and a press that
  began there. A list builds no row it does not show. Those within its overdraw are
  only got ready (`ViewTree::readied`): the view is asked for the ones it did not
  send, and the pictures in the others are read.
  A row draws again when it changes or claims the scroll, and before it is told of a
  press or a move there. What looks otherwise as the pointer comes to it or leaves it
  is drawn alone, and so is what changes in a row that was taken along. A row
  larger than what shows it draws as an edge cuts it, and so
  does one in which something asks how much of it is in sight
  (`Window::content_mask`), as a sensor does, and a field that draws a frame
  around some of its words. Three things draw a row
  in sight on each scroll: the field that is typed into, since the platform goes
  by its place; an element that tells its place
  to something outside the row; and anything that goes by the places of many
  rows for as long as it lasts, as a drag and a selection do. This is gpui's rule
  for every cached view (`vendor/gpui/README.ducktape.md`), so nothing in the
  host or in a view says which rows are in sight. What still costs by how many
  rows there are: a `window.refresh()`, as a drag or a theme asks for, and a
  change of the width of the rows.
  `crates/host/src/render/tests/out_of_sight.rs` holds it by count.
- A text finds what is selected of it by its own place and those of the selection's two
  ends (`Router::painted`), and goes through no other text: a zoom draws every text in
  sight in each frame, so what one costs must not grow by how many there are
  (`a_text_is_painted_without_going_through_the_others`).
- An element of the host's own says whether it goes along with a scroll
  (`Element::moves_along`, `Canvas::moving_along`). It does where all it keeps of
  its place is in what it painted, in its hitboxes and in `DrawnBounds`. It does
  not where a place it was given in `prepaint` or `paint` goes to anything that
  uses it after that frame, and then it says nothing: `false` is what gpui takes
  an element to answer. One that says nothing without need costs every row that
  holds it a drawing on each scroll, so what rows are made of is held to going
  along (`whatever_a_row_holds_goes_with_a_scroll`).
- A view reaches as far as the boxes of its elements and hitboxes, those with no
  area too. A hitbox that only marks an order therefore stands in the element it
  is for: one at the window's corner has the row that holds it reach there, cut
  by the scroller's edge wherever the row is, and drawn on each scroll, out of
  sight too. The mark before what a node with a tooltip holds was such a one.
- What cuts the rows of a scroller has to stand still while it scrolls. A row
  larger than its cut, or drawn far out of it, holds what the cut let through, so
  a cut that moves otherwise than the row does has it drawn on every frame. The
  rows under what a scroller holds at its top are cut where that ends once held,
  also while it is on its way there (`crates/host/src/render/stays.rs`,
  `a_scroll_under_what_stays_draws_no_row_it_cuts_again_and_none_out_of_sight`). A
  box that clips (`overflow_hidden()`) around the rows, inside the scroller, is a
  cut that moves while an end of it is in view.
- What shows only under the pointer says its own size. A box that is `invisible()`
  until a `hover` or a `group_hover` makes it visible is drawn with every row that
  holds it. Where it is `absolute` and has a width and a height of its own, what
  it holds is built once the pointer shows it and not before; without those it is
  laid out by what it holds, for every row
  (`a_hidden_box_of_its_own_size_builds_what_it_holds_as_the_pointer_shows_it`).
- What keeps the place of something drawn, to use it after that frame, asks gpui
  where it stands now: a scroll may have taken it on without a drawing.
  `Window::drawn_bounds` keeps it and `DrawnBounds::now` answers, as the door
  and a reader's press do. Which pictures are in sight, and so have the picture
  memory first, a tree asks of their places once a frame that drew any of it is
  over (`pin_pictures`): a scroll that brings a picture in sight draws no row to
  find that out, only the one whose picture is then decoded finer. A framed tree
  asks for itself, as each scroll that moves it in sight draws its root.
- A scroll starts no slide. A node whose place eases slides when it is laid
  elsewhere, and where it is laid is what gpui says (`Window::laid_at`): its
  place less the whole pixels the scrolls around it moved it by. Taking off the
  scroll itself, which stops between pixels under a trackpad, would tell every
  such node in the pane that it moved
  (`a_scroll_by_part_of_a_pixel_slides_no_row`).
- What an owner asked the window as it drew (whether a field in it has the
  keys, whether the pointer is over it, what the keyboard covers) is kept with
  its drawing, and it draws again when the answer would be another. The keys
  going from one field to another draw the two owners, and no other.
- A theme, a text size and a locale refresh every window, which draws every
  owner.

A pane whose whole content changed still draws whole, on the one thread every
pane shares: an owner bounds what a small change costs and nothing else.
`crates/host/src/render/tests/redraw.rs` holds these rules, against a window
that is told to draw everything anew.

## What a frame asks of the tree before it is drawn

A frame carries what moved, and the host asks for no more on its way to the
drawing: a letter in a page of thousands of lines costs its line there too.

- `wire::Held` (programs `crates/sdk/view-wire/src/held.rs`) is a tree with each
  named node filed under its path. A frame's patches fall into it where they
  lie, what they brought is judged there, and the answer says what they moved
  (`wire::Moved`): the names whose own nodes are others now, and those that
  came.
- The view holds that tree twice (`crates/host/src/runtime/held_twice.rs`), since
  the screen draws one while the next frame falls into the other. Whoever keeps
  one of the two past a frame has the next frame copy the page.
- `ViewTree::replace_moved` (`crates/host/src/render/frame.rs`) asks what the
  frame moved of the state it keeps for each node, by path. A question of the
  whole tree (is a sheet open, which row is the title's, what goes on moving) is
  a `Kind` of `crates/host/src/render/index.rs`, kept by what each frame moved,
  and is answered from there: no code walks the tree for it, and a new question
  is a new kind. A kind is answered whole, so it is for what a page holds a few
  of. What each row may be is kept by what asks for it: the fields whose arrows
  walk a list are kept by that list, and are asked for when it comes or leaves.
- Whatever is kept by node hears of what a frame moved in one go
  (`ViewTree::takes_what_moved`): once through what the frame took and once
  through what it brought. One more thing kept joins it there and goes through
  nothing itself, since a page that opens brings thousands of names in one frame.
- What came stands where no owner did, so whoever holds it is told, once however
  much came to it (`ViewTree::arrived`).
- What is drawn after the view took it back (a node that fades, a sheet going
  down) is a copy, which no frame says anything of: what drawing it keeps is let
  go of with the first frame after it was drawn last (`render/copies.rs`). A
  scroller in it is the copy's own from the frame that took it back, so it stays
  where it stood, and a node that comes to the same path meanwhile begins anew.
- What may cost the page: a tree that comes whole, a page that turns, and a node
  with a handle that leaves (whoever takes the keys next is found among all that
  have one).

`crates/host/src/render/tests/long_page.rs` holds it by the blocks of memory a
letter asks for beside hundreds of lines and beside thousands, holds a page that
opens to a few times what going through it once asks for, and holds what is kept
from frame to frame to what the whole tree says.

## The stages

| Stage | Kind | Where | What it measures |
|---|---|---|---|
| `draws` | counter | `seat_element` (`src/shell/layers/panes.rs`) | the pane drawing the seat |
| `renders`, `render` | counter, samples | `ViewTree::render` | the tree rendered again, and that render's time |
| `owners` | counter | `ViewTree::draw_boundary` (`crates/host/src/render/boundary.rs`) | owners of the tree drawn |
| `replace` | samples | `Seat::turn` (`crates/host/src/runtime/seat/entity.rs`) | handing the `ViewTree` the tree and what the frames since the last one moved; a pane nobody sees hands over none until it shows (`Seat::rests`) |
| `tree.arrivals`, `tree.changes` | counter | `crates/host/src/render/rerenders.rs` | trees that reached the renderer, and those that differed from the one before it (its root or an existing style definition; a style table only extended is not a change) |
| `activations` | counter | `crates/host/src/render/commands.rs` | presses, keys and typing that activated a node |
| `layout.request`, `layout.solve`, `prepaint`, `paint` | samples | `render::deferred::Layer` (`crates/host/src/render/deferred.rs`) | gpui's passes over the tree |

## Hits and misses

A draw the cache answers runs no render and no pass, so a reader derives
`misses` as `renders` and `hits` as `draws − renders`. A miss draws the tree's
root and the owners that moved, which `owners` counts. A change that an owner
holds is neither a draw nor a render: `owners` alone counts it. When gpui reuses a
cached view's drawing is the rule in `vendor/gpui/README.ducktape.md`; a
`window.refresh()` renders every cached view in its window again. The keys
moving, the window coming to the front and a press do not refresh.

A seated view's tree renders again only for a tick that changed it, however
often its window draws: at rest `renders ≤ ticks + 2`. `an_idle_view_renders_no_more_than_it_ticks`
(`crates/host/src/runtime/seat/entity_tests.rs`),
`a_desk_redraw_with_nothing_changed_renders_no_view_tree`
(`src/shell/panes_tests.rs`) and `an_unchanged_view_tree_is_not_drawn_again`
(`crates/host/src/render/tests/layout.rs`) hold that rule on the counters.
How the shell's layers keep their own caches is in
[shell.md](shell.md#the-cache-rule).

## The passes

On a miss gpui runs, in a row, `ViewTree::render`, the tree's layout and
its prepaint, and paints it later in the frame. `render` holds the first
alone: the root and what stands outside every owner. The `deferred::Layer`
every element of the tree sits under times the rest, one timer a pass for the
whole tree:

- `layout.request`: every element's `request_layout`, which resolves its
  style, reads its element state and makes one layout node. An owner that
  moved renders here; one that did not gives the layout node it kept. Nothing
  is solved yet.
- `layout.solve`: from that call's return to the tree's prepaint, which is
  gpui's layout solve of the view's tree with its text measures. An owner
  whose size stood is not solved again.
- `prepaint`: bounds from the solved layout, element state again,
  hitboxes, and the rows of a list, which gpui builds and lays out as the
  list prepaints. An owner kept where it was, or one a scroll only moved, is
  copied, and one that comes in sight from far away renders here.
- `paint`: element state a third time, quads, text, the frame's listeners
  and a canvas's commands, and a copy of what was kept.

A view's deferred content and a tooltip are prepainted and painted later in
the frame, in neither sample. Nor is an owner drawn alone, whose passes the
`Layer` is not in.

## Fields

A field's pixels are a part of their own (`gpui_kit::part`), in their place in
the tree (`ViewTree::field_part`, `crates/host/src/render/inputs.rs`). A letter
typed and the caret draw and show the field alone, and neither its tree nor the
shell around it is drawn (`a_letter_typed_shows_its_field_and_no_more`,
`crates/host/src/render/tests/alone.rs`). Its keys, focus and a11y stay on the
node around it. One that takes a row more is drawn by the nearest owner around
it that keeps its size, with what its height moves in there
(`a_field_that_has_the_keys_grows_and_is_moved_with_no_drawing_of_the_window`).

So a field is laid out where it stands like any other node, whether it has the
keys or not. One drawn anywhere else, over its place, is outside the view that
moves when something around it grows, and the window is drawn for it.

What a field asks to have in sight as it is typed in is brought there by the
scroller around it in the tree, and the asking stays in the part
(`crates/host/src/render/typed.rs`): gpui draws the window for a part that asks
what is around it to scroll.
`a_letter_typed_in_a_programs_field_redraws_the_field_and_not_its_tree`
(`crates/phone/src/shell/tests/typing.rs`) and
`typing_redraws_the_field_and_not_its_tree`
(`crates/host/src/render/tests/typed.rs`) hold it on the two sides.

## Under a11y

Layers, trees and owners stay cached with a11y on: gpui replays a reused
view's accessibility nodes, so an unchanged pane neither renders nor lays out
again, and its nodes keep their ids and places
(`a_reader_is_told_of_the_rows_that_were_kept` in
`crates/host/src/render/tests/redraw.rs`). The nodes of a row out of sight are
told where the scroll has them now, though the row is not drawn
(`a_reader_is_told_where_each_row_is_after_a_scroll`).
A window with a11y on (`a11y_on` in `/perf`) still builds its accessibility
tree on every draw of the whole window; a part drawn alone tells its own nodes
and no other. In such a draw an owner is drawn with any in it that has to be, where
it would keep its own drawing with a11y off. It is on while something reads the tree, a call of the door for
as long as the call goes on, so a measurement that must not carry the door's
draws uses the press that reads nothing ([README.md](README.md#the-door)).
