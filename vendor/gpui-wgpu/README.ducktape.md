# gpui_renderer_wgpu, ours

The renderer, sprite atlas and text system that `vendor/gpui-linux` and `vendor/gpui-web`
draw with. It is outside the app's workspace, because its published tests need zed's
own tree (fonts beside the crate, gpui's headless renderer), so none of its tests is a gate. The tests named
below are its own: they run where the crate is checked out alone beside `vendor/gpui`.

Published sources and the Apache-2.0 license retained.

## Changes

- **Paint through a transformation.** The WGSL (`shaders.wgsl`) and WebGL (`shaders_webgl.wgsl`) shaders
  read the grown `Quad` (192 bytes, 12 texels: `transformation` and `pad`), `Shadow`, `Underline` and
  `PolychromeSprite` records (`vendor/gpui` README, the entry of the same name): a vertex goes through its
  record's matrix, and a fragment of a turned box maps back into the box's own frame before its SDF, gradient
  or wave and is clipped there. An unturned quad keeps the fast path and pays nothing new; a turned one
  stays out of the opaque pass, whose rows and columns it does not follow.
  Files: `src/shaders.wgsl`, `src/shaders_webgl.wgsl`, `src/wgpu_renderer.rs`.
  Tests: `webgl_record_sizes_match_shader_word_strides`,
  `crates/host/src/render/tests/motion.rs`: `a_transformed_quad_is_twelve_instance_texels`.
- **Frames in dmabufs (Linux).** The web view's pages arrive as dmabufs CEF's GPU process rendered
  (`OnAcceleratedPaint`). On Vulkan the device opens with VK_KHR_external_memory_fd,
  VK_EXT_external_memory_dma_buf, VK_EXT_image_drm_format_modifier and VK_EXT_queue_family_foreign (and what
  they build on) where the adapter offers them (`dmabuf::open_device`), else as published. `copy_dmabuf`
  first asks the device whether it takes the frame, and refuses one it doesn't (`DmabufRefusal`; the web view
  then paints that page on the CPU): the frame's modifier must be one the device lists for the format, with
  the frame's plane count and copyable, its image importable from a dmabuf at its size, and the dmabuf must
  hold the memory that image needs. A frame on a lost device is refused too. It then imports the frame (its
  memory released with the texture; planes are one buffer when their fds open the same file), acquires it
  from the foreign queue family, copies it on the GPU into a texture of its own, releases it back and waits
  for the copy, so CEF may reuse the buffer once its callback returns. That texture is a `TextureImage` (the
  next entry). `imports_dmabufs` says whether the device can. Each page's first frame is logged with its size,
  format, modifier, planes, dmabuf size and the adapter.
  Files: `src/dmabuf.rs`, `src/dmabuf/tests.rs`, `src/gpui_renderer_wgpu.rs`, `src/wgpu_context.rs`,
  `src/wgpu_atlas.rs`, `src/wgpu_renderer.rs`, `Cargo.toml`.
  Tests: `a_modifier_the_device_offers_with_the_frames_planes_is_taken`,
  `a_modifier_the_device_does_not_offer_is_refused`,
  `a_frame_with_other_planes_than_its_modifier_lays_out_is_refused`,
  `a_modifier_whose_images_cannot_be_copied_from_is_refused`,
  `an_image_the_device_imports_at_its_size_is_taken`, `an_image_the_device_does_not_import_is_refused`,
  `an_image_its_dmabuf_holds_is_taken`, `an_image_larger_than_its_dmabuf_is_refused`.
- **A texture somebody else drew is an image (Linux).** `TextureImage` puts a texture of the renderer's own
  device under a placeholder `RenderImage`'s id, and the atlas hands it out as that image's tile, so
  `paint_image` draws it with no upload and no copy. `drawing_device` gives that device and its queue: what is
  submitted there before a frame is in that frame, so nobody waits for it. The web view's frames
  (`copy_dmabuf`) and the figures of the first opening (`crates/gpu-canvas/src/linux.rs`) come this way.
  The headless renderer says its device too.
  Files: `src/texture_image.rs`, `src/gpui_renderer_wgpu.rs`, `src/wgpu_atlas.rs`, `src/wgpu_renderer.rs`.
  Tests: `crates/host/src/render/tests/intro_pixels.rs`, through the headless renderer.
- **Text is not hinted.** The published text system snaps a face's heights and horizontal strokes to whole
  pixels but not its vertical ones, which squashed bold text; Core Text on macOS does not hint either.
  Files: `src/cosmic_text_system.rs`.
  Tests: none, only an eye on a screen tells it.
- **A colour emoji font loads by its family name.** The published text system leaves out a face without the
  letter "m", and only a loaded family can sit in a caller's fallback chain, so the app could not name the
  emoji face it wants.
  Files: `src/cosmic_text_system.rs`.
  Tests: none, it needs the machine's own emoji font.
- **The atlas says how large a tile may be.** `max_tile_side` gives the device's largest 2D texture side,
  which `Window::max_image_side` hands to a picture (`vendor/gpui` README, A picture can ask how large a
  texture may be).
  Files: `src/wgpu_atlas.rs`.
  Tests: none, the atlas is made on a graphics device.
- **Only what changed of a window is rendered.** `WgpuRenderer::draw_changed` takes the boxes in which a frame
  is other than the one shown (`vendor/gpui` README, A part of the window is drawn and shown with nothing around
  it). A surface does not say what the texture it hands out still holds, so the renderer keeps a texture of what
  the window shows, renders the boxes into another, laid one under another (`Scene::parts`), copies each to its
  place there, and draws the kept texture onto the surface (`wgpu::util::TextureBlitter`), as a surface takes no
  copy in any browser. That is one pass and one of each texture, however many boxes there are; those that
  together are higher than a texture may be have all of the kept one rendered. A window drawn whole goes
  straight to the surface as before, and the kept texture is rendered again as the next part is shown. The two
  last depth textures are held, as a window and a part of it take turns.
  Files: `src/wgpu_renderer.rs`.
  Tests: `crates/host/src/render/tests/picture_pixels.rs`:
  `a_window_of_which_parts_are_drawn_is_as_one_drawn_whole`, through the headless renderer.
- **The renderer says whether the order of subpixels is another.** `WgpuRenderer::set_subpixel_layout` answers
  it, so a window has itself drawn anew only then (`vendor/gpui-linux` README, A window told again of what it
  knows stands as drawn).
  Files: `src/wgpu_renderer.rs`.
  Tests: none, the renderer is made on a graphics device.
- **A page's renderer recovers from a lost device.** `recover` is there on the web too, with the context and the surface
  its window opened anew, and both ways end in `draw_on`. `DeviceErrorState::when_lost` tells the window of a loss, which a
  page that draws nothing new would not notice, and `lose` marks one the canvas alone hears of, a WebGL context's. What
  the page does with them is in `vendor/gpui-web/README.ducktape.md` (The page draws on after its graphics are lost).
  Files: `src/wgpu_context.rs`, `src/wgpu_renderer.rs`, `src/wgpu_atlas.rs`.
  Tests: none, the renderer is made on a graphics device.
- **One thread at a time draws with the headless device.** Every headless renderer of a process shares one device.
  wgpu locks a GL device for each thing it does there and panics in a thread that has waited six seconds for that
  lock, so on a busy machine a test that drew could fail because another one was drawing. A renderer now holds
  the device for as long as it lives (`HeadlessTurn`), and a thread may have several. A device for each thread is
  no way out: with one each, the test program ended with signal 11 in 21 of 72 rounds on a busy machine. A picture
  is read back however long it takes to draw: the published wait gives up after 30 seconds, and on GL after about
  two.
  Files: `src/headless_turn.rs`, `src/wgpu_context.rs`, `src/gpui_renderer_wgpu.rs`, `src/wgpu_renderer.rs`.
  Tests: `crates/host/src/render/tests/picture_pixels.rs`:
  `a_renderer_has_the_device_to_itself_until_the_last_of_its_thread_goes`.
