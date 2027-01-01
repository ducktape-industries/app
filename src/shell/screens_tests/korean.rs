//! Each of the shell's screens with Korean chosen: none of them holds words left in English, and as
//! its window is left open, each is held to docs/ax.md when the test ends (`ax::held`). A name, an
//! address, a key's label (`AS_IS`), a path, this build's version, the codec's credit line and the
//! manual a person hands an agent for the app's gateway (`gateway::guide`) are the same in either language.
use super::*;
use ducktape_host::backend::{KeySeat, Retype, Typed};
use ducktape_host::session::Linking;

const AS_IS: [&str; 25] = [
    "Ducktape",
    "testkit",
    "far",
    "ada",
    "http",
    "https",
    "English",
    "canoe",
    "pond",
    "forest",
    "ABCD",
    "EFGH",
    "Ctrl",
    "Alt",
    "Shift",
    "Enter",
    "Tab",
    "Esc",
    "MiB",
    "KiB",
    "wasm",
    "halo",
    "stable",
    "dev",
    "Spotlight",
];
const CREDIT: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";
const MANUAL: &str = "The Ducktape app on this computer serves a local gateway: ";

fn left_in_english(native: &mut VisualTestContext) -> Vec<String> {
    native.update(draw);
    let version = crate::version();
    let mut left = native.update(|_, cx| ducktape_host::locale::left_in_english(&AS_IS, cx));
    left.retain(|said| {
        let is_the_same_in_both = said.starts_with('/') | said.starts_with(MANUAL);
        !is_the_same_in_both & (*said != version) & (said != CREDIT)
    });
    left
}

fn open_in_korean(
    scene: impl Into<Scene>,
    cx: &mut TestAppContext,
) -> (Entity<WindowRoot>, VisualTestContext) {
    let (view, mut native) = open(scene, cx);
    native.update(|_, cx| ducktape_host::locale::choose(Some("ko"), cx));
    native.run_until_parked();
    (view, native)
}

fn launcher(screen: Screen, key: KeySeat) -> Seed {
    let mut seed = Seed::boot();
    seed.known.networks.clear();
    seed.screen = screen;
    seed.account.key = key;
    seed.phrase = Some(super::entities::Secret::from(String::from(
        "canoe pond forest",
    )));
    if matches!(
        screen,
        Screen::Account {
            step: AccountStep::Link
        }
    ) {
        seed.account.link = Linking::Waiting("ABCD-EFGH".into(), None);
    }
    seed
}

fn speaks_korean(screen: Screen, cx: &mut TestAppContext) {
    let mut left = Vec::new();
    for key in [
        KeySeat::Closed,
        KeySeat::Open("ab".into()),
        KeySeat::Locked,
        KeySeat::Password,
        KeySeat::Opening,
    ] {
        let (_view, mut native) = open_in_korean(launcher(screen, key), cx);
        left.extend(left_in_english(&mut native));
    }
    left.dedup();
    assert!(left.is_empty(), "{left:#?}");
}

mod every_launcher_screen_speaks_korean {
    use super::*;

    const fn account(step: AccountStep) -> Screen {
        Screen::Account { step }
    }

    const fn retyped(retype: Retype) -> Screen {
        Screen::Recover {
            typed: Typed::Again(retype),
        }
    }

    each! { speaks_korean:
        connect => Screen::Connect,
        unlock => Screen::Unlock { awaiting: false },
        unlock_awaiting => Screen::Unlock { awaiting: true },
        phrase => Screen::Phrase,
        recover => Screen::Recover { typed: Typed::ToJoin },
        recover_to_approve => Screen::Recover { typed: Typed::ToApprove },
        recover_to_open_messages => retyped(Retype::OpenMessages),
        recover_to_move => retyped(Retype::Move),
        account_name => account(AccountStep::Name),
        account_link => account(AccountStep::Link),
        account_passkey => account(AccountStep::Passkey),
        founding => Screen::Founding,
        layout => Screen::Layout,
    }
}

#[gpui_kit::test]
fn the_desk_and_what_opens_over_it_speak_korean(cx: &mut TestAppContext) {
    let overlays = [
        None,
        Some(Overlay::Spotlight),
        Some(Overlay::Approve),
        Some(Overlay::Network),
        Some(Overlay::Menu(Popover::Account)),
        Some(Overlay::Menu(Popover::Notifications)),
        Some(Overlay::Menu(Popover::Node)),
        Some(Overlay::Menu(Popover::NetworkTile(0))),
        Some(Overlay::Settings(SettingsPage::Appearance)),
        Some(Overlay::Settings(SettingsPage::Notifications)),
        Some(Overlay::Settings(SettingsPage::Spotlight)),
        Some(Overlay::Settings(SettingsPage::Shortcuts)),
        Some(Overlay::Settings(SettingsPage::Networks)),
        Some(Overlay::Settings(SettingsPage::Updates)),
        Some(Overlay::Settings(SettingsPage::Sessions)),
        Some(Overlay::Settings(SettingsPage::Devices)),
        Some(Overlay::Settings(SettingsPage::Check)),
        Some(Overlay::Settings(SettingsPage::About)),
    ];
    let mut left = Vec::new();
    for overlay in overlays {
        let scene = Scene(seeds::with_another(seeds::desk()), overlay);
        let (_view, mut native) = open_in_korean(scene, cx);
        left.extend(
            left_in_english(&mut native)
                .into_iter()
                .map(|said| format!("{overlay:?}: {said}")),
        );
    }
    assert!(left.is_empty(), "{left:#?}");
}

#[gpui_kit::test]
fn help_speaks_korean(cx: &mut TestAppContext) {
    let (view, mut native) = open_in_korean(seeds::desk(), cx);
    let app = entities(&view, &mut native);
    super::layers::tests::open_help(&app, &mut native);
    let left = left_in_english(&mut native);
    assert!(left.is_empty(), "{left:#?}");
}
