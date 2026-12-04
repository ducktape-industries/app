# wgpu-hal, ducktape's

wgpu-hal 30.0.2 as crates.io published it (the commit before this file's), with one upstream fix
that no wgpu release carries yet. The root `Cargo.toml` patches crates.io's wgpu-hal with it.

## Changes

- **A lost device's surface drops without a panic** (gfx-rs/wgpu#10230, fixing gfx-rs/wgpu#9277).
  On a lost device wgpu-core's present and discard return early and leave the acquired frame's
  image in the surface, holding its swapchain semaphores. Dropping that surface for the renderer's
  device recovery then panicked in `NativeSwapchain::release_resources` ("Trying to destroy a
  SwapchainAcquireSemaphore that is still in use by a SurfaceTexture"), and the app aborted.
  `release_resources` now destroys only the semaphores no live surface texture still holds
  (`destroy_swapchain_semaphores`, `src/vulkan/swapchain/native.rs`), as upstream's trunk does.

This crate goes once a wgpu release carries that fix: the patch line leaves the root
`Cargo.toml` and this folder is deleted.
