# gpui_platform_apple, ours

The Metal renderer, sprite atlas and text system that `vendor/gpui-macos` and `vendor/gpui-ios` draw
with. The crate is a member of the app's workspace, but on Linux its Apple code is compiled out, so its
own tests run only on a Mac and none of them is a gate.

Published sources and the Apache-2.0 license retained.

## Changes

- **Paint through a transformation.** `shaders.metal` reads the grown `Quad`, `Shadow`, `Underline` and
  `PolychromeSprite` records (`vendor/gpui` README, the entry of the same name): a vertex goes through its
  record's matrix and a fragment maps back into the box's own frame. The header the shaders include is made
  by `build.rs` from `vendor/gpui/src/scene.rs`, so the two always agree on a record's shape.
  Files: `src/shaders.metal`.
  Tests: none, the shaders are compiled by Apple's Metal compiler and drawn by a Mac's GPU.
- **BGRA surfaces, held until the GPU is done with them.** `paint_surface` also takes a `32BGRA` pixel
  buffer (the web view's frames, `crates/web/src/frame.rs`), drawn from one texture by
  `bgra_surface_fragment`; the published renderer asserts 4:2:0 YCbCr. The published renderer holds the
  CoreVideo textures it makes for a frame's surfaces until that frame's command buffer completes; here the
  surfaces' own pixel buffers are held as long, so a buffer a pool hands out again is never one the GPU
  still reads.
  Files: `src/metal_renderer.rs`, `src/shaders.metal`.
  Tests: none, a web view's frame reaches it only in a running Mac app.
- **A shader library that names no build path.** `build.rs` compiles `shaders.metal` without
  `-gline-tables-only` and `-MO`. With them the library records the absolute paths of the staged shader and
  its `.air` under `OUT_DIR`, and the app embeds the library, so a shipped iOS app named the build machine's
  home folder; `-ffile-prefix-map` and `-fdebug-prefix-map` do not reach those records. A GPU frame capture
  has no shader line tables for it.
  Files: `build.rs`.
  Tests: none, only Apple's Metal compiler makes the library.
- **The shader compiler writes only under `OUT_DIR`.** `metal` keeps its module cache in a folder of the
  user's unless told otherwise, which a build confined to its own tree may not write, so `build.rs` names one
  under `OUT_DIR` with `-fmodules-cache-path` and starts it empty. The compiler ignores the
  `CLANG_MODULE_CACHE_PATH` that moves clang's.
  Files: `build.rs`.
  Tests: none, only Apple's Metal compiler makes the library.
- **The atlas says how large a tile may be.** `max_tile_side` gives the largest texture side the atlas
  makes, which `Window::max_image_side` hands to a picture (`vendor/gpui` README, A picture can ask how
  large a texture may be).
  Files: `src/metal_atlas.rs`.
  Tests: none, the atlas is made on a Metal device.
- **Only what changed of a window is rendered.** `MetalRenderer::draw_changed` takes the boxes in which a frame
  is other than the one shown (`vendor/gpui` README, A part of the window is drawn and shown with nothing around
  it). The layer hands out a few drawables in turn, each of which still holds the frame it showed, so
  `Presented` keeps the one shown last and, for every other, the boxes it has missed since. A frame copies those
  from the last one, renders the changed boxes alone into a texture of their own, laid one under another
  (`Scene::parts`), and copies each to its place: one pass, however many of them there are. A small target apart
  from the drawable is what an Apple chip wants: it loads and stores a whole one however little is drawn on it.
  Boxes that together are higher than a texture may be have the window drawn whole. All of it is forgotten, and
  `draw` renders the window whole, once the layer changes its size or transparency, a frame fails, or the window
  tells `forget_presented` that it was hidden, as a layer may drop its drawables then. No more of them are held
  than the layer hands out, so one it dropped goes too. The layer is made with `framebufferOnly` off, which a
  copy to a drawable needs; the published crate does so in debug builds alone.
  Files: `src/metal_renderer.rs`, `src/metal_atlas.rs`.
  Tests: `a_window_of_which_parts_are_drawn_is_as_one_drawn_whole`, on a Mac with a Metal device.
- **Buffers somebody else draws into.** `SurfacePool` hands out `32BGRA` pixel buffers of one size, each an
  IOSurface, and `texture` is a Metal texture over one, on whatever device is asked for: another renderer, or
  a web view, draws into it, and `paint_surface` samples it in place, so no picture is read back or copied on
  its way. The pool hands a buffer out again only once nobody holds it, and the entry on BGRA surfaces holds
  what a frame samples, so nothing is drawn over while it shows. Metal does not order the work of two queues:
  whoever draws into a buffer has it finished before it is painted. The web views' frames
  (`crates/web/src/frame/surface.rs`) and the first opening's figures (`crates/gpu-canvas/src/apple.rs`)
  come so.
  Files: `src/surface_pool.rs`, `src/gpui_platform_apple.rs`, `Cargo.toml`.
  Tests: none, only an Apple system makes an IOSurface.
- **A tick asks for one frame at a time.** `DisplayLinkFrames` says whether a tick is to ask for a frame (`asks`)
  and, once the main queue comes to it, whether that one is still to be drawn (`comes_to_draw`), as the window may
  have been hidden meanwhile (`vendor/gpui-macos` README, A frame takes its turn on the main queue).
  Files: `src/display_link.rs`.
  Tests: `ticks_ask_for_one_frame_at_a_time_and_a_stopped_link_draws_none`, on a Mac.
