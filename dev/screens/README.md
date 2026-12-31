# Pictures of screens (no display)

A view's own screens are drawn by `ducktape-screens` (`crates/screens`), which goes out with each
release beside the node: in the programs repository, or in any repository an app is built in,
`tools/screens.py VIEW_CRATE` runs the test that writes them and draws them on a few sheets. With a
change to the renderer in hand, build it here and name it there:

```sh
cargo build --release -p ducktape-screens
DUCKTAPE_SCREENS=../app/target/release/ducktape-screens tools/screens.py calendar-view
```

It paints on the processor what the app's shaders paint on a GPU, and
`crates/screens/src/tests.rs` holds the two to the same pixels. A frame the host's sanitizer refuses
does not draw. To see what is below the fold, name a screen at its full height:
`Screen { height: 2400, ..Screen::computer("whole-list", "list") }`.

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
