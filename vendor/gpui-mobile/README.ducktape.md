# gpui-pre-mobile

Source: longbridge/gpui-mobile at `c24a1308e1dcb47ce94d9ef8d8d05ca4d77d2aa7` (main on
2026-10-15), the whole tree as `git archive` gives it. Not published on crates.io.

Three things differ from upstream. First, `Cargo.toml` line 128:

```
accesskit_android = "0.7.5"   ->   accesskit_android = "0.9"
```

Why: this fork asks for accesskit 0.25 (fork README "AccessKit 0.25": a disabled control
reads as disabled over AT-SPI). `accesskit_android` 0.7.5 is built on accesskit 0.24, so
gm's `src/android/accesskit_adapter.rs` fails with five `E0277`/`E0271` errors against the
fork ("multiple different versions of crate `accesskit`"); 0.9.0 is built on accesskit
0.25.1 and the same adapter compiles unchanged (S0-android §B, 2026-10-15). Published
gpui-pre 0.3.9 asks for accesskit 0.24, so upstream gm cannot take the line until a
gpui-pre release asks for 0.25; it is offered to longbridge as a PR to land then. Drop this
vendored copy the day gm's own manifest says `"0.9"` (or later).

Second, upstream's own copy of `gpui-pre-wgpu` (`vendor/gpui-pre-wgpu`, the published crate
plus an `offscreen` feature) is not here: the app's `[patch.crates-io]` takes
`vendor/gpui-wgpu`, which carries that `offscreen` set and the Linux color emoji change. With
both copies, cargo said `skipping duplicate package` and took this nested copy, without the
emoji change (desktop Linux emoji drew as tofu). When dropping this vendored tree, drop
nothing from `vendor/gpui-wgpu`.

Third, `src/android/host.rs` has `wrap_platform`: a host's wrapper stands between GPUI and
`AndroidPlatform` when the `Application` is built (ducktape's AX test door wraps it in
`A11yPlatform`, as its desktop and iOS starts wrap theirs; J-254). Upstream builds the
platform inside `on_surface_created` with no such seam.

`diff -rq <git archive c24a130> vendor/gpui-pre-mobile` lists `Cargo.toml`, `src/android/host.rs`, this file, and
`Only in <archive>: vendor`.

Consumers depend on it with `default-features = false` and build Android with
`cargo ndk --platform 26` (below 26 the link fails on `-lnativewindow`). Its iOS half is not
used: iOS is `vendor/gpui-pre-ios`.

Check (Linux, NDK): a consumer crate depending on this path with the app's
`[patch.crates-io]`, `cargo ndk -t arm64-v8a -t x86_64 --platform 26 check`.
