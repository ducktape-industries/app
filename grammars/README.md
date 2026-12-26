# grammars

Each language's tree-sitter grammar (arborium 2.18.2) as one import-free wasm module the app carries and runs to colour code (`crates/host/src/code.rs`). A module exports `memory`, `alloc(len) -> ptr` and `highlight(ptr, len) -> ptr << 32 | len`, which answers a UTF-8 text's captures: a count and each capture name (length, bytes), then a count and each span (start, end, name index), every number a little-endian u32.

The crate is its own workspace, built for `wasm32-unknown-unknown` one `lang-*` feature at a time, with `GRAMMAR` naming the language. A scanner's C library calls that arborium's wasm sysroot leaves undefined are defined in `src/c.rs`, each behind its `c-*` feature.

A grammar comes from arborium's crate for its language, save nginx's: arborium packs a GPL-3.0 one, and the app carries nothing under the GPL (`deny.toml`), so that one is `tree-sitter-nginx`'s (MIT), with its repository's query (`src/nginx.scm`).

`python3 build.py [ROOT]` builds every module and writes, into this checkout or `ROOT`, what the app carries:

- `assets/grammars/<language>.zst`, each module packed with zstd against `shared.zst`. Every module holds the same tree-sitter runtime beside its own tables, so the smallest module stands as that shared file and the others take a third of what they would alone;
- `assets/grammars/LICENSES.txt`, each grammar's crate, license and source;
- `crates/host/src/code/grammars.json`, each language, every name and extension that means it (arborium's `detect_language` and its aliases), and its module's sha256;
- `crates/host/src/code/packed.rs`, the packed files as the app holds them.

A module that does not link, or that still imports anything, fails the build, which writes nothing. The four are committed together: the app holds the bytes its index names, so no network and no cleanup of one can take a language's colours away. A new arborium or a new grammar is this build run again on a trusted machine (`compute_run`, toolchain `rust-1.96.1`, with `ROOT` `$OUT`) and its output committed. An app build never runs it.
