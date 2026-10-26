# ducktape-web-shell

ducktape in a browser: the host (`ducktape-host`, without its default features) on gpui's web platform, views run by the page's own WebAssembly (`ducktape-host-web`), one program's view on the page. The crate is a cdylib for `wasm32-unknown-unknown`; natively it is only the path reading below and its test.

**The browser's services** (`src/os.rs`). Kept files are a mirror of IndexedDB's `disk` store, read whole before the host starts and written through on each write, each in a transaction of its own, which IndexedDB runs in the order they were made. The device key is a WebCrypto Ed25519 pair whose private half is not extractable, kept in IndexedDB's `keys` store under its keyring's name (`KeyLevel::Browser`); it signs commonware's `union_unique(namespace, message)` as the node checks it. Queries sign with a throwaway key made per tab. Banners are `Notification`s, raised once the person allowed them (`ask_for_banners`, called from a gesture). A hidden tab is the host's `Background`, a shown one its `Foreground`.

**Signing in.** The host opens the device key on connecting. When the node says the key holds no account, the page starts the host's link step, and its banner names the code to approve on a device that's signed in; once approved, the page signs and posts as that account.

- **Which node.** `/config.json`'s `node` where the server gives one (the web image's deployment mounts it), else the page's own origin where it answers `/v1/status`, else the node the build names (`DUCKTAPE_WEB_NODE` at build time, else `https://duckpond.ducktape.industries`). The node answers any origin (core noded's CORS), so the page may live on a hostname of its own.
- **Which view.** The page's path is a duck link: `/<chain>/<program>/<route…>` opens `<program>`'s view with `<route…>` handed to it (`host.route`), and `/` opens chat. A link the view opens loads its path when it is a duck link, opens in a new tab when it is an http or https link (the scheme in any case), and is refused otherwise (`link::opening`, tested natively) (a view is untrusted, and a `javascript:` link would run as the page).
- **Renderer.** gpui's `Auto` (WebGPU, else WebGL2); `?renderer=webgl` or `?renderer=webgpu` picks one.

Build: `ops/web/build.sh [<dir>]` (cargo with the `web` profile, wasm-bindgen `--target web`, `wasm-opt -Oz`, then a brotli and a gzip copy of each file). The image: `ops/web/image.sh [<commit>]` builds `ops/web/Containerfile`, Caddy serving that directory on 8080 from `/srv/web`, sending the precompressed copies and `index.html` for every path it has no file for, except `/config.json` and the node's `/v1/*`, which answer 404 there: on a host that serves the node too, those go to the node ahead of the page's server.

Tests: `cargo test --target wasm32-unknown-unknown -p ducktape-web-shell` runs the services' tests in a browser through `wasm-bindgen-test-runner` (headless Chrome and chromedriver); the path's reading also runs natively.

Not in the browser yet: making an account, recovery words and passkeys (the desk's screens), the desk and launcher (the desktop's shell, `src/shell`), the live lane (`live.*` answers `live_unavailable`), view sockets, calls, CEF artifacts, file picks and saves, and a blob cache that outlives the tab.
