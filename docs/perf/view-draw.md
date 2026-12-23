# Drawing a view's tree

A seated view's tree is drawn by a `ViewTree` (`crates/host/src/render.rs`)
that its pane holds as a cached gpui view. gpui reuses the tree's last
drawing while nothing under it moved, and renders it again otherwise. The
stages here say how often each happened and what a render cost. They land
under the seat's key once a widget owns the tree. Times are µs.

| Stage | Kind | Where | What it measures |
|---|---|---|---|
| `draws` | counter | `seat_element` (`src/shell/layers/panes.rs`) | the pane drawing the seat |
| `renders`, `render` | counter, samples | `ViewTree::render` | the tree rendered again, and that render's time |
| `replace` | samples | `Seat::turn` (`crates/host/src/runtime/seat/entity.rs`) | handing a fresh tree to the `ViewTree` |
| `tree.arrivals`, `tree.changes` | counter | `crates/host/src/render/rerenders.rs` | trees that reached the renderer, and those that differed from the one before it (its root or an existing style definition; a style table only extended is not a change) |
| `activations` | counter | `crates/host/src/render/commands.rs` | presses, keys and typing that activated a node |
| `layout.request`, `layout.solve`, `prepaint`, `paint` | samples | `render::deferred::Layer` (`crates/host/src/render/deferred.rs`) | gpui's passes over the tree |
| `floats`, `float.prepaint`, `float.paint` | counter, samples | `crates/host/src/render/floating.rs` | a focused field drawn over its slot |

## Hits and misses

A draw the cache answers runs no render and no pass, so a reader derives
`misses` as `renders` and `hits` as `draws − renders`. gpui reuses a cached
view's drawing when its bounds, content mask and text style match, the view
is not dirty and the window is not refreshing (`gpui/src/view.rs`, the
`AnyView` prepaint reuse). A `window.refresh()` therefore renders every
cached view in its window again.

A seated view at rest is drawn by its window every frame, but its tree
renders again only for a tick that changed it: at rest `renders ≤ ticks +
2`. `an_idle_view_renders_no_more_than_it_ticks`
(`crates/host/src/runtime/seat/entity_tests.rs`),
`a_desk_redraw_with_nothing_changed_renders_no_view_tree`
(`src/shell/panes_tests.rs`) and `an_unchanged_view_tree_is_not_drawn_again`
(`crates/host/src/render/tests/layout.rs`) hold that rule on the counters.
How the shell's layers keep their own caches is in
[shell.md](shell.md#the-cache-rule).

## The passes

On a miss gpui runs, in a row, `ViewTree::render`, the tree's layout and
its prepaint, and paints it later in the frame. `render` holds the first
alone. The `deferred::Layer` every element of the tree sits under times
the rest, one timer a pass for the whole tree:

- `layout.request`: every element's `request_layout`, which resolves its
  style, reads its element state and makes one layout node. Nothing is
  solved yet.
- `layout.solve`: from that call's return to the tree's prepaint, which is
  gpui's layout solve of the view's tree with its text measures.
- `prepaint`: bounds from the solved layout, element state again,
  hitboxes, and the rows of a list, which gpui builds and lays out as the
  list prepaints.
- `paint`: element state a third time, quads, text, the frame's listeners
  and a canvas's commands.

A view's deferred content and a tooltip are prepainted and painted later in
the frame, in neither sample.

## Floating fields

Every shell draws a seat's tree through `render::seated`, which holds it as
the cached view: the desktop's pane (`seat_element`) and the phone's program
page (`running::body` in `crates/phone/src/shell/running.rs`), the browser's
touch shell with it. A tree cached any other way lets no field float, and
every letter typed in it renders the whole tree, the frames inside it
included. A focused field with no menu, modal, sheet, tip or fade over it
leaves its pixels out of the tree and draws them over its slot each frame,
so typing and the caret draw the field alone while the cached tree hits. Its
keys, focus and a11y stay at its slot in the tree. A change in the field's
row count, or the field sinking back, renders the tree once.
`a_letter_typed_in_a_programs_field_redraws_the_field_and_not_its_tree`
(`crates/phone/src/shell/tests/typing.rs`) and
`typing_in_a_seated_field_redraws_the_field_and_not_its_tree`
(`crates/host/src/render/tests/floating.rs`) hold it on the two sides.

## Under a11y

Layers and trees stay cached with a11y on: the gpui fork the app pins
replays a reused view's accessibility nodes, so an unchanged pane neither
renders nor lays out again, and its nodes keep their ids and places.
A window with a11y on still builds its accessibility tree on every draw,
which `/perf` reports as `a11y_on`. The app has no call that turns a11y
back off, so a measurement that must not carry the door's draws uses the
press that reads nothing ([README.md](README.md#the-door)).
