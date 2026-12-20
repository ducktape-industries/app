# gpui-pre-wgpu, ducktape's

For `vendor/gpui-mobile`, the headless renderer is behind an `offscreen` feature instead of `test-support` / `bench-support`, a constructor takes the wgpu instance (iOS needs Metal), and methods release its render target and clear its sprite atlas between captures.

## Changes

- **Frames in dmabufs (Linux, J-884).** The web view's pages arrive as dmabufs CEF's GPU process
  rendered (`OnAcceleratedPaint`). On Vulkan, `create_device` opens the device with
  VK_KHR_external_memory_fd, VK_EXT_external_memory_dma_buf, VK_EXT_image_drm_format_modifier and
  VK_EXT_queue_family_foreign (and what they build on) where the adapter offers them (`dmabuf::open_device`), else as before.
  `copy_dmabuf` first asks the device whether it takes the frame, and refuses one it doesn't
  (`DmabufRefusal`; the web view then paints that page on the CPU): the frame's modifier must be
  one the device lists for the format, with the frame's plane count and copyable
  (`vkGetPhysicalDeviceFormatProperties2`), its image importable from a dmabuf at its size
  (`vkGetPhysicalDeviceImageFormatProperties2`), and the dmabuf must hold the memory that image
  needs. A frame on a lost device is refused too. Each page's first frame is logged with its size,
  format, modifier, planes, dmabuf size and the adapter. It then imports the frame (its memory
  released with the texture; planes are one buffer when their fds open the same file), acquires it from the foreign queue family, copies it on the GPU
  into a texture of its own, releases it back and waits for the copy, so CEF may reuse the buffer once its callback
  returns. That texture is registered under a placeholder `RenderImage`'s id, and `WgpuAtlas`
  hands it out as that image's tile, so `paint_image` draws it with no upload.
  `imports_dmabufs` says whether the device can.
- **Transformed records.** The WGSL (`shaders.wgsl`) and WebGL (`shaders_webgl.wgsl`) shaders read
  the grown `Quad` (192 bytes, 12 texels: `transformation` and `pad`), `Shadow`, `Underline` and
  `PolychromeSprite` records (`vendor/gpui-pre` README, Paint through a transformation): a vertex
  goes through its record's matrix and a fragment maps back into the box's own frame before its
  SDF, gradient or wave. An unturned quad keeps the fast path.

The atlas reports the device's maximum 2D texture side to GPUI for image sizing.
