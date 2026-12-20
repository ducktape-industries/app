# gpui-pre-apple, ours

The Metal renderer, atlas
and text system that `vendor/gpui-macos` and `vendor/gpui-ios` draw with.

It keeps the published package name and version, and the app's `[patch.crates-io]` puts it in place
of the published crate, so both platforms build on this one copy.

Published sources and the Apache-2.0 license retained.

## Changes

- **Manifest.** `publish = false` and the description; name and version stay the published ones
  (the patch needs both). The published `Cargo.lock` is dropped: this crate resolves in the app's
  lock.
- **Path rasterization texture sized to the paths.** The published renderer keeps one
  window-sized texture for rasterizing paths (canvas drawings, charts) and allocates it at every
  drawable resize, so a window that drew one small path held a whole window's pixels in GPU memory.
  `reserve_path_intermediate_textures` sizes it, each frame, to the region the frame's paths cover
  (grown only when a frame needs more, dropped on a frame without paths and on a resize); paths are
  rasterized offset by that region's origin, and `path_sprite_vertex` samples it there
  (`SpriteInputIndex_AtlasTextureSize` carries the region).
- **BGRA surfaces, held until the GPU is done with them.** `paint_surface` also takes a `32BGRA`
  pixel buffer (the web view's frames, `crates/web/src/frame.rs`), drawn from one texture by
  `bgra_surface_fragment`; the published renderer asserted 4:2:0 YCbCr. The CoreVideo textures made
  for a frame's surfaces, and the surfaces' buffers, are held until that frame's command buffer
  completes, where the published renderer let them go once the draw was encoded, so a buffer a pool
  hands out again is never one the GPU still reads.
- **A shader library that names no build path.** `build.rs` compiles `shaders.metal` without
  `-gline-tables-only` and `-MO`. With them the metallib recorded the absolute paths of the staged
  shader and its `.air` under `OUT_DIR`, and the app embeds the metallib, so a shipped iOS app named
  the build machine's home folder; `-ffile-prefix-map` and `-fdebug-prefix-map` do not reach those
  records. The library carries no shader line tables for a GPU frame capture.
- **Transformed records.** `shaders.metal` reads the grown `Quad`, `Shadow`, `Underline` and
  `PolychromeSprite` records (`vendor/gpui-pre` README, Paint through a transformation): a vertex
  goes through its record's matrix and a fragment maps back into the box's own frame. The header
  `build.rs` makes comes from `vendor/gpui/src/scene.rs`, a copy of `vendor/gpui-pre/src/scene.rs`
  that must stay identical to it.

The crate is a member of the app's workspace, so the app's gates lint it and run its tests (on
Linux its Apple code is compiled out).

The Metal atlas reports its existing maximum tile side to GPUI for image sizing.
