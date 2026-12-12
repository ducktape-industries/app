# ducktape-xim

The X11 input-method client of our Linux platform crate (`vendor/gpui-linux`).

Published sources and the MIT license retained.

## Changes

- **Name.** Package `ducktape-xim`, library `ducktape_xim`, `publish = false`. The published
  `Cargo.lock` is dropped: as a path dependency this crate resolves in the app's lock.
- **Korean and Chinese decode, and nothing the server sends panics.** `xim-ctext` 0.4.1
  (published: 0.3.0) decodes KS C 5601 and GB 2312, which ibus (Ubuntu's default input method)
  sends Hangul and Chinese in through Xlib; the published decoder read neither and `.expect()`ed
  the result, so the first composed syllable crashed the app. `client::decode_text` logs and drops
  text it cannot decode, for a reset, a commit and a preedit draw.
  `hangul_in_ks_c_5601_decodes` and `undecodable_text_is_dropped` pin it.

- **No examples.** The published examples are gone: they named the crate `xim` and needed a
  nightly compiler (`#![feature(trait_alias)]`), so they built nowhere.

The crate is a member of the app's workspace, so the app's gates lint and test it with the
features the app turns on (`ducktape-gpui-linux` asks for `x11rb-client`).
