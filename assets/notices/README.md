# The list of notices the app carries

`notices_view.wasm` lists the notices this device holds, under the bell on a computer and in the phone's Notifications
tab, on a network whose sidebar names no program that lists them. It is the program view `crates/app/notices-view` of the
`programs` repository, the one such a sidebar names (`crates/host/src/runtime/roster.rs`, `Network::notices`).

Its `ducktape.source` section names the `programs` commit it was built from, one the workspace pinned (`Cargo.toml`).
The pin may move on without it, since the wire only grows. No app build makes it: whoever changes the view builds it
there, with

```sh
make wasm-program P=notices-view
```

and commits `target/wasm32-unknown-unknown/release/program/notices-view.wasm` here under this name, as built and not
packed.
