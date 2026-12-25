# gpui-pre-mobile, ours

The phone builds its Android `Application` on it, without its default features; on iOS it uses
`vendor/gpui-ios` instead. The crate is a member of the app's workspace, so the app's gates lint it and run
its tests, but its Android and iOS code is compiled out there.

Its sources are the repository's own (`UPSTREAM.toml` names the commit), since nothing newer is published.

## Changes

- **The app stands a platform of its own around Android's.** `android::host::wrap_platform` takes a function
  the render thread runs once on `AndroidPlatform` before it builds the `Application`, so the host's
  accessibility layer (`ducktape_host::ax::wrap`) sits between gpui and the OS.
  Files: `src/android/host.rs`.
  Tests: none, no gate builds Android.
- **It builds on the app's gpui.** The published manifest names the `gpui-pre` snapshots, wgpu 30 and an
  older font-kit; here it names zed's own `gpui` and `gpui_renderer_wgpu`, wgpu 31 and the font-kit they use.
  The Android window hands the surface's configuration to the adapter's probe, and the atlas it keeps while
  it has no renderer answers what gpui asks of every atlas. This gpui opens a window a step after it is asked
  for one, so the surface each Activity brought waits its turn, in the order asked, until its window opens; a
  second Activity's window would else open on the first one's surface. The published pin of libc 0.2.189 waits for a
  release whose iOS build works, and 0.2.191 is one.
  Files: `Cargo.toml`, `src/android/window.rs`, `src/android/host.rs`, `src/android/platform.rs`.
  Tests: none, the app builds on it or does not.
- **A key that waited writes nothing itself.** What is typed can wait for the answer to a key
  (`vendor/gpui` README), and the window then asks what a key nothing took does. Text on Android comes by the
  keyboard's own events, never by a key's, so `keep_key` answers that it writes none.
  Files: `src/android/window.rs`.
  Tests: none, only a device's hardware keyboard sends the event.
- **No offscreen renderer.** The published `offscreen` feature draws a window into a picture through methods
  that no published renderer has, so it needs a renderer patched to match. Nothing of ours turns it on, so
  the feature, its module, its page in the README and the repository's own patched renderer are gone, and
  `vendor/gpui-wgpu` carries nothing for it.
  Files: `Cargo.toml`, `README.md`, `src/lib.rs`, `src/offscreen.rs`, `src/android/platform.rs`,
  `src/ios/platform.rs`, `vendor/`.
  Tests: none, there is nothing left to test.
- **No example app and no screenshots.** `crates/phone` is this crate's one user here.
  Files: `README.md`, `example/`, `screenshots/`.
  Tests: none, there is nothing left to test.
- **The fling guard's test moves the clock.** The app's gpui times a touch by the executor's clock, which
  stands still in a test, so without this the swipe has no speed and nothing coasts.
  Files: `src/fling_guard.rs`.
  Tests: `a_contact_that_lands_on_a_fling_is_still_offered_as_a_drag`.
- **Two lints are allowed.** The app's gates refuse every clippy warning, and the published sources hold two.
  Files: `Cargo.toml`.
  Tests: none, the app's lint job refuses the build without it.
- **A frame of a part shows that part.** `PlatformWindow::draw_changed` goes to `WgpuRenderer::draw_changed`
  (`vendor/gpui-wgpu` README, Only what changed of a window is rendered).
  Files: `src/android/window.rs`.
  Tests: none, it needs a screen.
- **What the person asks of every app is the host's to say.** Android says none of it natively, so the Activity
  hands it over (`host::accessibility_preferences`, and `host::text_scale_factor` for the font scale) as the app
  starts and each time it changes, and the platform answers with the last.
  Files: `src/android/host.rs`, `src/android/platform.rs`.
  Tests: none, it needs an Android device.
