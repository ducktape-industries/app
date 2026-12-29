# Moves an install still makes

When a build keeps something in another place or shape than the build before it, the new one carries the old over the first time it opens. That code is only for installs that have not opened it yet, and once none is left it is dead weight that reads like a rule. This page is kept: a change that adds such a move adds its row, and the change that deletes the move deletes the row.

A move is finished when every install its publisher knows of has opened a build that makes it. An install that updated by itself but was never opened again has made none of them. What an account's keys say helps: a device adds a post-quantum key (ML-DSA) to its account the first time it opens a build from 10 December 2026 or later, so a device without one has made no move below that began after it. For a later move only the person can say, from the version in Settings › About.

On 23 December 2026 one desktop its publisher knows of had opened nothing newer than 9 December, so everything that began about then or later stays.

| What moves | Where | Since | What a person loses if it goes too early |
|---|---|---|---|
| What each view keeps on this device, from a store per signing key to one per account | `File::carried`, `crates/host/src/runtime/store.rs` | 11 December 2026 | What each view remembered here, the sidebar's arrangement among it |
| The screens Spotlight offers first, from a list per network to one for the app | `seeded`, `crates/host/src/backend/spotlight_recent.rs` | 8 December 2026 | The order they had come to |
| The Mac's login item, to a name that carries the app's bundle | `carry_over`, `src/backend/login_item.rs` | 18 December 2026 | The switch for it: the old item goes on starting the app, and Settings no longer sees it |
| Which networks were open at quit, from `windows.json` to `open.json` | `Before`, `seeded`, `src/shell/entities/open_networks.rs` | 20 December 2026 | The windows of the networks that were open, once |
| The halo program an earlier release kept beside the app's files | `retire_released_binary`, `src/backend/halos.rs` | 21 December 2026 | Nothing but the space it takes |
| Networks and their nodes, from keys of their own in `prefs.json` to one record each | `crates/host/src/backend/networks/former.rs` | 22 December 2026 | The networks this device knows, and which node each is reached by |
| A network's key folder, marked with its genesis | the unmarked folder `bind` claims, `crates/noded-client/src/keyring.rs` | 22 December 2026 | The device key: the account no longer knows this device |
| Grammars a network's node gave, which the app now carries itself | `let_go_of_grammars_a_network_gave`, `crates/host/src/backend/views/unused.rs` | 26 December 2026 | Nothing but the space they take |
| The Menu bar layout, which is no more, read as the Sidebar | `load_layout`, `crates/host/src/backend/prefs.rs` | 26 December 2026 | Nothing: the app asks for the layout again, once |
| The view states earlier builds left readable, each sealed under a key the device's key store keeps | `crates/host/src/runtime/left/former.rs` | 24 December 2026 | Words nobody sent that only such a copy holds, and the copy stays readable on the device |
| The key an account knows this device by, from Ed25519 to ML-DSA-65, on each network as it is next reached | `move_key`, `crates/host/src/backend/upgrade.rs` | 10 December 2026 | This device's place in the account: the only key it holds there is one no build opens any more |
| How a device finds a network's node, from the access info one node signed to the network's link, by a key its account holds | `lets_in`, `crates/host/src/backend/by_link.rs` | 29 December 2026 | The way in to a network at home, where the node's address is no public one |
| The device key itself, from the Mac's file keychain, from an item of its own behind Touch ID, or from a file a password locks | `src/backend/device_key.rs`, `src/backend/key_dir.rs` | 6 to 20 December 2026 | The device key, which nothing gives back. These go last, and only when no install can still hold one |
