# wgpu-hal, ducktape's

The root `Cargo.toml` patches the renderer's wgpu-hal. Its wgpu and wgpu-core require
an older major than the release with the fix.

## Changes

- **A lost device's surface drops without a panic** (gfx-rs/wgpu#10230, fixing gfx-rs/wgpu#9277).
  On a lost device wgpu-core's present and discard return early and leave the acquired frame's
  image in the surface, holding its swapchain semaphores. Dropping that surface for the renderer's
  device recovery then panicked in `NativeSwapchain::release_resources` ("Trying to destroy a
  SwapchainAcquireSemaphore that is still in use by a SurfaceTexture"), and the app aborted.
  `release_resources` now destroys only the semaphores no live surface texture still holds
  (`destroy_swapchain_semaphores`, `src/vulkan/swapchain/native.rs`), as upstream's trunk does.

This crate goes once the renderer can use the fix: the patch line leaves the root
`Cargo.toml` and this folder is deleted.
