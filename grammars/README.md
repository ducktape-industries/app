# grammars

Each language's tree-sitter grammar (arborium 2.18.2) as one import-free wasm module the app runs to colour code (`crates/host/src/code.rs`). A module exports `memory`, `alloc(len) -> ptr` and `highlight(ptr, len) -> ptr << 32 | len`, which answers a UTF-8 text's captures: a count and each capture name (length, bytes), then a count and each span (start, end, name index), every number a little-endian u32.

The crate is its own workspace, built for `wasm32-unknown-unknown` one `lang-*` feature at a time, with `GRAMMAR` naming the language. A scanner's C library calls that arborium's wasm sysroot leaves undefined are defined in `src/c.rs`, each behind its `c-*` feature.

`python3 build.py OUT INDEX KIND` builds every module into `OUT` and writes `INDEX`: each language, every name and extension that means it (arborium's `detect_language` and its aliases), and the module's blob id as the network frames a blob of `KIND`. A module that does not link or still imports anything is left out, and the run says why.

The app's modules are built on a trusted machine with `KIND` `grammar`, each one put on the network as a blob of that kind; the index that build writes is `crates/host/src/code/grammars.json`, which the app carries. A new arborium or a new grammar is a new build and a new index.
