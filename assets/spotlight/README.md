# The Spotlight view the app carries

`spotlight_view.wasm` lays ⌘K out for everyone who picked no other view in Settings › Spotlight, and with no network at
all; for someone whose picked view lays no asking out, it lays out that alone. It is the program view
`crates/app/spotlight/view` of the `programs` repository, taken as any network's own Spotlight is
(`crates/host/src/runtime/view/spotlight.rs` says what one may ask for).

Its `ducktape.source` section names the `programs` commit it was built from. The commit the workspace pins (`Cargo.toml`)
may be older or newer: the wire only grows, and this view asks for nothing but Spotlight, as a network's own does, which is
often newer than the app that runs it. Settings › Spotlight reads what it says a person gets with it from its manifest.
No app build makes it: whoever changes the view builds it there, with

```sh
make wasm-program P=spotlight-view
```

and commits `target/wasm32-unknown-unknown/release/program/spotlight-view.wasm` here under this name. It is kept as
built, not packed: the browser build packs every file it serves, and a second format would need its own unpacking.
