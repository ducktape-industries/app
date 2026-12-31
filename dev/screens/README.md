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

## Pictures of many frames

On Linux, `render::tests::look::look` (`crates/host/src/render/tests/look.rs`)
draws any number of frames with one start of the renderer, which is most of
what a picture costs. It takes them from standard input as they are made: first
a line of JSON, then each frame as four bytes that say how long it is, the least
first, and the frame as `view_wire::encode` writes it.

```sh
{ echo '{"size":[390,844],"scale":3,"dark":false,"out":"shots"}'; cat frames; } |
    cargo test --locked -p ducktape-host --lib -- render::tests::look::look --exact --ignored
```

`shots/0.png`, `shots/1.png` and so on are 390 by 844 points at three pixels a
point. Cargo runs the test in `crates/host`, so `out` counts from there. `dark`
is the app's theme. With `--nocapture` it says each picture's path once that is
written, so whoever waits for them can take each as it comes.

Each frame is a whole one, as a view test's `TestAppContext::whole_frame` gives
it: one that only says what moved since the last has nothing to draw. It asks no
network for anything, so a picture the frame names by its blobs is not drawn, and
a view brings the bytes of those it shows. A view writes such a stream from a
test of its own, built for the same machine.
