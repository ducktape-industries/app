# gpui-kit: a `multithreaded` feature

gpui-kit 0.8.1 as the gpui-pre fork carried it (moved here from
duck://duckpond-725bcad1/forge/gpui-pre `vendor/gpui-kit` at cc1441fd, J-857). Published sources
retained; upstream tests unchanged. The app's `[patch.crates-io]` puts it in place by path.

One change, in `Cargo.toml` only. `Cargo.toml.orig` is left as published.

Published gpui-kit (0.7.3, where this change began) takes `gpui-pre-platform` and `gpui-pre-web` with their default features.
That default is `multithreaded`, which pulls `wasm_thread` into a wasm build through
`gpui-pre-scheduler/wasm-threads`. `wasm_thread` needs a nightly compiler, so an
application on gpui-kit could not build for `wasm32-unknown-unknown` on stable, and it
had no way to turn the feature off.

Now `gpui_platform` and `gpui_web` have `default-features = false`, and a kit feature
`multithreaded` turns their `multithreaded` back on. `multithreaded` is in the kit's
`default`, so every build that keeps the kit's default features gets the same packages
and the same code as before.

A wasm build that names `default-features = false, features = ["component", "assets"]`
leaves `wasm_thread` out and builds on stable. With the feature off, gpui-pre-web's
dispatcher starts no worker threads and runs background tasks on the browser's main thread.

The optional `gpui-fast-platform` and `gpui-fast-web` have the same default and are left as
published here: nothing in ducktape turns on the kit's `gpui-fast` feature, and a weak feature
on them would add a line to every consumer's `Cargo.lock`. A fix upstream should cover them
too.

Drop this vendored copy when a published gpui-kit has the feature.
