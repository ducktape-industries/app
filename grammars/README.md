# grammars

Each language's tree-sitter grammar (arborium 2.18.2) as one import-free wasm module the app carries and runs to colour code (`crates/host/src/code.rs`), and the ones a network adds to them (below). A module exports `memory`, `alloc(len) -> ptr` and `highlight(ptr, len) -> ptr << 32 | len`, which answers a UTF-8 text's captures: a count and each capture name (length, bytes), then a count and each span (start, end, name index), every number a little-endian u32.

The crate is its own workspace, built for `wasm32-unknown-unknown` one `lang-*` feature at a time, with `GRAMMAR` naming the language. A scanner's C library calls that arborium's wasm sysroot leaves undefined are defined in `src/c.rs`, each behind its `c-*` feature.

A grammar comes from arborium's crate for its language, save two (`src/own.rs`). For nginx arborium packs a GPL-3.0 one, and the app carries nothing under the GPL (`deny.toml`), so that one is `tree-sitter-nginx`'s (MIT), with its repository's query (`src/nginx.scm`). For WGSL it packs none, so that one is `tree-sitter-wesl`'s (MIT), and the app doesn't carry it: `apart` in `Cargo.toml` names the languages built here for a network alone.

`python3 build.py [ROOT]` builds every module and writes, into this checkout or `ROOT`, what the app carries:

- `assets/grammars/<language>.zst`, each module packed with zstd against `shared.zst`. Every module holds the same tree-sitter runtime beside its own tables, so the smallest module stands as that shared file and the others take a third of what they would alone;
- `assets/grammars/LICENSES.txt`, each grammar's crate, license and source;
- `crates/host/src/code/grammars.json`, each language, every name and extension that means it (arborium's `detect_language` and its aliases), and its module's sha256;
- `crates/host/src/code/packed.rs`, the packed files as the app holds them.

A module that does not link, or that still imports anything, fails the build, which writes nothing. The four are committed together: the app holds the bytes its index names, so no network and no cleanup of one can take a language's colours away. A new arborium or a new grammar is this build run again on a trusted machine (`compute_run`, toolchain `rust-1.96.1`, with `ROOT` `$OUT`) and its output committed. An app build never runs it.

## A network's own languages

A language the app lacks, a name it doesn't know a language by, or one whose colours a network wants another way needs no new app. The network says it in the code of the program that fills its role `languages`, in custom sections the app reads (`crates/host/src/runtime/kernel/languages.rs`), and every member's app follows as that program's code is Set:

- `ducktape.languages` is JSON, one entry a language with every other name and extension that means it: `{"languages": [{"language": "wgsl", "names": ["wesl"]}, {"language": "make", "names": ["makefile", "mk"]}]}`. A text's language is looked up as it was asked for, then as its file's name, then as its extension, letter case aside, and at each of the three what the network says stands before what the app carries.
- `ducktape.language.<language>` is that language's module, as `build.py` writes it, not packed. It exports what the app's own do and `init`, which is called once before its first text. A language with no such section is the one the app carries under that name, so an entry can add names alone.

Any module with those exports will do, whatever it was made with; it may import nothing but a view's `ducktape_view.panicked`. The app runs it as it runs a view, since the network wrote it and not the app: metered, held to the memory a view may have, one text at a time, on a thread of its own or in a worker of the page. A text it traps on stays plain and the next one is read by a fresh instance. One it never finishes stays plain and holds up that language's other texts until nobody has it on screen, which ends the call.

What a network adds counts there alone. Where no program fills the role, and until its code has come once, the app reads with what it carries. A text drawn already keeps its colours until it is drawn anew.

`python3 build.py OUT wgsl` builds a module for this from a grammar this crate knows; a grammar it doesn't is a `lang-*` feature more, named in `apart`. The programs repository's `crates/app/languages` is such a program.
