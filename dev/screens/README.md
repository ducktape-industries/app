# Frame PNGs (Linux, no display)

`dev/screens/png.sh FRAME_JSON OUT_PNG [WxH] [light|dark]` draws one whole
serialized `view_wire::Frame` (a tree and its style table) to a PNG with no
display: the host's headless wgpu renderer (Mesa's lavapipe where there is no
GPU), the app's theme, the bundled faces, Noto Color Emoji, IBM Plex Sans (the face
gpui draws a family nobody installed in, so no font of the machine is needed) and the bundled assets
(`gpui_kit::assets::AllAssets`, so a view's icons draw). It creates no
node or network runtime and needs no X server, so it runs in a compute run.
The size defaults to 1100x760, the theme to light. It is an ignored host test
(`crates/host/src/render/tests/snap.rs`, Linux only) the script runs with
`SNAP_FRAME`, `SNAP_OUT`, `SNAP_SIZE` and `SNAP_THEME`; the PNG is at the
renderer's scale (2x).

Frames come from the matching programs SDK: a view test's
`TestAppContext::whole_frame`. The renderer takes a frame as the host takes
one, so a frame the sanitizer refuses does not draw.

What is below the fold: export the frame from a view laid out at the full height, and shoot it at
that height. In the view test, `cx.simulate_resize(390., 2400.)` before `cx.whole_frame()`, then
`dev/screens/png.sh frame.json shot.png 390x2400`. One tall image shows the whole page, with no
scrolling.

## A picture of a running view

On Linux, to draw an element that needs the network's data, use `render::tests::look::look`
(`crates/host/src/render/tests/look.rs`). It opens the routes in order in one
seat. The host gets the view from the node at `DUCKTAPE_NODE`, runs it in
Wasmtime and answers its reads. Use a node that allows these reads without a
person signing in. The tool has no person's keys. Its test host offers
one-shot reads, not standing queries or block notices: the workspace reader
can sign an HTTP question as the computer, but not open a signed feed.

Pass one JSON object on standard input. Give the program's full name, its routes
and the element id the view gives its drawing. For instance, for a view named
`studio/plans` that shows its map at `map`:

```sh
mkdir -p crates/host/shots crates/host/compiled
cargo test --locked -p ducktape-host --lib -- \
    render::tests::look::look --exact --ignored --nocapture <<'END'
{"program":"studio/plans","element":"map",
 "routes":[{"route":"ground","required":"room:reception"},
           {"route":"first","required":"room:cafe"}],
 "size":[390,844],"scale":3,"touch":true,"dark":true,
 "cache":"compiled","out":"shots"}
END
```

Cargo runs the test in `crates/host`. There `shots/0.png` and `shots/1.png`
each hold a 390 by 844 point map at three pixels per point. `touch` requests
the touch layout. `dark` selects the dark or light app theme, without changing
colours set by the document. Motion is reduced. Keep `cache` between calls
to reuse the compiled view code.

The host draws each frame and answers the view's requests until the seat has
finished its turns and no next-frame callback ran on the last draw. Even a
turn with no visible change wakes the host. It measures how much room the
rest of the view takes, then enlarges the window by that much. The command
fails if the map doesn't fill the requested space or the route's `required`
element isn't there, for instance if the view shows a read error instead of
the floor plan.
