# zed-xim, ours

The X11 input-method client of `vendor/gpui-linux`. The crate is a member of the app's workspace, so the
app's gates lint and test it with the features the app turns on (`gpui_platform_linux` asks for
`x11rb-client`).

`gpui_platform_linux` requires exactly this version, so a newer one waits for a newer platform crate.

Published sources and the MIT license retained.

## Changes

- **Korean and Chinese decode.** `xim-ctext` 0.4.1 (published: zed's 0.3.0) decodes KS C 5601 and GB 2312,
  which ibus (Ubuntu's default input method) sends Hangul and Chinese in through Xlib, and reads the return
  to ASCII between them, which zed's own copy leaves as `(B` in the text.
  Files: `Cargo.toml`, `src/client.rs`.
  Tests: `hangul_in_ks_c_5601_decodes`.
- **Nothing the server sends panics.** The published client expects every text to decode, so one string from
  another process ended the app. `decode_text` logs and drops a text it cannot decode, for a reset, a commit
  and a preedit draw.
  Files: `src/client.rs`.
  Tests: `undecodable_text_is_dropped`.
- **No examples.** The published examples need a nightly compiler (`#![feature(trait_alias)]`), so they
  build nowhere here.
  Files: `Cargo.toml`, `examples/`.
  Tests: none, there is nothing left to test.
- **Two lints are allowed.** The app's gates refuse every warning, and the published sources hold these.
  Files: `Cargo.toml`.
  Tests: none, the app's lint job refuses the build without it.
- **Its tests load `libxcb` when they run.** `x11rb` links the library by name, and this crate has no
  dependency whose build script tells the linker where the machine keeps it, as fontconfig's does for the app.
  The tests turn on `x11rb`'s `dl-libxcb`, so their program links without it. The app itself is unchanged.
  Files: `Cargo.toml`.
  Tests: `hangul_in_ks_c_5601_decodes`, whose program does not link without it on the check machines.
