# gpui-pre-macros, ours

The style macros gpui-base, gpui-component and gpui-kit share. The crate is outside the app's workspace, so its
own tests do not run in the app's gates.

Published sources and the Apache-2.0 license retained.

## Changes

- **It builds with the app's Rust.** One line reads `strip_prefix(' ').unwrap_or(&line)` where the published
  crate calls `str::trim_prefix`, which Rust has from 1.100 and `rust-toolchain.toml` names an older one. The
  words mean the same. The copy goes once the app builds with 1.100: `tools/upstream-check` fails then, by
  `until_rust` in `UPSTREAM.toml`. `vendor/gpui-macros` is kept for the same line.
  Files: `src/derive_inspector_reflection.rs`.
  Tests: none, nothing of the app builds without it.
- **A test's end runs what the test registered for it.** `TestAppContext::on_quit` says its hooks run once the
  test is over, and nothing ran them. Each `#[test]` a context is given to now ends with
  `TestAppContext::run_on_quit`, its windows still open, so a shell holds what its tests leave on screen to
  the accessibility audit there (`crates/host/src/ax/held.rs`).
  Files: `src/test.rs`.
  Tests: `crates/phone/src/shell.rs`: `hold`, which every test of the phone's shell that opens a window calls.
