//! The launcher's frame and the screen inside it agree, over every stage.
use super::*;
use gpui_kit::TestAppContext;

fn drawn_ids(window: &mut Window, cx: &mut gpui_kit::App) -> std::collections::BTreeSet<String> {
    let nodes = draw(window, cx);
    nodes
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|node| {
            let names: Vec<String> = node["at"]
                .as_str()
                .unwrap_or_default()
                .split('.')
                .map(str::to_owned)
                .collect();
            match names.iter().position(|name| name == "launcher") {
                Some(at) => names.get(at + 1).cloned(),
                None => names.into_iter().find(|name| name == "menubar"),
            }
        })
        .collect()
}

#[gpui_kit::test]
fn the_launcher_size_agrees_with_the_screen_drawn(cx: &mut TestAppContext) {
    use crate::shell::entities::{AccountStep, Screen};
    use crate::shell::layers::tests::Seed;
    let words = || {
        Some(crate::shell::entities::Secret::from(String::from(
            "canoe pond forest",
        )))
    };
    let screens: Vec<(Screen, &str)> = vec![
        (Screen::Connect, "connect"),
        (Screen::Unlock { awaiting: false }, "sign-in"),
        (Screen::Unlock { awaiting: true }, "sign-in"),
        (Screen::Phrase { quiz: None }, "recovery"),
        (
            Screen::Phrase {
                quiz: Some([0, 1, 2]),
            },
            "recovery-check",
        ),
        (Screen::Recover, "recover"),
        (
            Screen::Account {
                step: AccountStep::Name,
            },
            "account-step",
        ),
        (
            Screen::Account {
                step: AccountStep::Link,
            },
            "link-waiting",
        ),
        (Screen::Layout, "layout-step"),
        (Screen::Desk, "menubar"),
    ];
    let names: std::collections::BTreeSet<&str> = screens.iter().map(|(_, id)| *id).collect();
    for (screen, id) in &screens {
        for bits in 0..6u8 {
            let mut seed = Seed::boot();
            seed.screen = *screen;
            if matches!(screen, Screen::Phrase { .. }) {
                seed.phrase = words();
            }
            if let Screen::Account {
                step: AccountStep::Link,
            } = screen
            {
                seed.account.link_code = "ABCD-EFGH".into();
            }
            seed.account.key = match bits {
                0 => ducktape_host::backend::KeySeat::Closed,
                1 => ducktape_host::backend::KeySeat::Open("ab".into()),
                2 => ducktape_host::backend::KeySeat::Locked,
                3 => ducktape_host::backend::KeySeat::Password,
                4 => ducktape_host::backend::KeySeat::Opening,
                _ => ducktape_host::backend::KeySeat::Failed("no".into()),
            };
            let launcher = *screen != Screen::Desk;
            let (_view, mut native) = open(seed, cx);
            let ids = native.update(drawn_ids);
            let drawn: Vec<_> = names
                .iter()
                .filter(|screen| ids.contains(**screen))
                .collect();
            assert_eq!(drawn, vec![id], "{id} with bits {bits:03b}");
            assert_eq!(launcher, *id != "menubar", "{id} with bits {bits:03b}");
        }
    }
}

#[gpui_kit::test]
fn the_launcher_is_fixed_and_the_desk_resizes(cx: &mut TestAppContext) {
    use crate::shell::entities::Screen;
    let (view, mut native) = open(Seed::boot(), cx);
    let resizable = |native: &mut VisualTestContext| {
        let id = native.update(|window, _| window.window_handle().window_id());
        crate::shell::windows::RESIZABLE.with_borrow(|told| {
            let last = told.iter().rev().find(|(at, _)| *at == id);
            last.map(|(_, resizable)| *resizable)
        })
    };
    assert_eq!(
        resizable(&mut native),
        Some(false),
        "the launcher opens fixed"
    );
    for (screen, expected) in [(Screen::Desk, true), (Screen::Connect, false)] {
        set_screen(&view, screen, &mut native);
        native.run_until_parked();
        assert_eq!(resizable(&mut native), Some(expected), "{screen:?}");
    }
}

#[gpui_kit::test]
fn a_size_the_compositor_gave_the_console_stays_across_the_crossing(cx: &mut TestAppContext) {
    use crate::shell::entities::Screen;
    let given = size(px(1000.), px(700.));
    for compositor_sizes in [false, true] {
        let (view, mut native) = open(Seed::boot(), cx);
        let app = entities(&view, &mut native);
        if compositor_sizes {
            native.update(|_, cx| {
                app.windows
                    .update(cx, |windows, _| windows.compositor_sizes_for_test())
            });
        }
        native.simulate_resize(given);
        native.run_until_parked();
        set_screen(&view, Screen::Desk, &mut native);
        native.run_until_parked();
        let (id, drawn, work) = native.update(|window, cx| {
            draw(window, cx);
            let display = window.display(cx).expect("a display");
            let (id, drawn) = (window.window_handle().window_id(), window.viewport_size());
            (id, drawn, display.visible_bounds().size)
        });
        let asked = crate::shell::windows::BOUNDED.with_borrow(|told| {
            told.iter()
                .rev()
                .find(|(at, _)| *at == id)
                .map(|(_, asked)| *asked)
        });
        match compositor_sizes {
            false => assert_eq!(
                asked,
                Some(work),
                "the desk fills its display's work area where the app sizes it"
            ),
            true => {
                assert_eq!(asked, None, "the compositor's size was asked over");
                assert_eq!(drawn, given, "the desk lays out to the size it was given");
            }
        }
    }
}

#[gpui_kit::test]
fn the_code_a_new_device_waits_under_copies(cx: &mut TestAppContext) {
    use crate::shell::entities::{AccountStep, Screen};
    use crate::shell::layers::tests::Seed;
    let mut seed = Seed::boot();
    seed.screen = Screen::Account {
        step: AccountStep::Link,
    };
    seed.account.link_code = "ABCD-EFGH".into();
    let (_view, mut native) = open(seed, cx);
    native.update(|window, cx| press("link-waiting", "link-code-copy", window, cx));
    native.run_until_parked();
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("ABCD-EFGH"));
}

#[gpui_kit::test]
fn an_open_that_never_answers_still_offers_unlock(cx: &mut TestAppContext) {
    use crate::shell::entities::Screen;
    use crate::shell::layers::tests::Seed;
    cx.executor().allow_parking();
    let hung = [
        (Screen::Desk, "key-opening"),
        (Screen::Unlock { awaiting: false }, "sign-in"),
    ];
    for (screen, within) in hung {
        let mut seed = Seed::boot();
        seed.screen = screen;
        seed.account.presumed_signed_in = true;
        seed.account.key = crate::backend::KeySeat::Opening;
        let (view, mut native) = open(seed, cx);
        let app = entities(&view, &mut native);
        let seat = app.account.update(&mut native, |account, _| {
            account.seed_network("", "testkit", "hung-testkit");
            account.seat().clone()
        });
        let _hung = seat.open_key(seat.client(""), "hung-testkit", false);
        native.update(|window, cx| press(within, "unlock", window, cx));
        native.run_until_parked();
        let key = native.update(|_, cx| app.account.read(cx).get().signer_key().to_owned());
        assert!(
            !key.is_empty(),
            "{screen:?}: Unlock waited on the open that never answers"
        );
    }
}

#[gpui_kit::test]
fn the_team_model_list_opens_upward_once_the_room_above_the_footer_runs_out(
    cx: &mut TestAppContext,
) {
    use crate::shell::entities::Screen;
    use crate::shell::layers::tests::Seed;
    use ducktape_host::session::{FoundingState, LoginId, LoginRow, Stage};
    use gpui_kit::test::*;
    for (count, upward) in [(3usize, false), (6, true), (12, true)] {
        let mut seed = Seed::boot();
        seed.screen = Screen::Founding;
        let (view, mut native) = open(seed, cx);
        native.update(|_, cx| cx.set_reduce_motion(true));
        native.simulate_resize(size(px(960.), px(640.)));
        native.run_until_parked();
        let app = entities(&view, &mut native);
        let offered: Vec<serde_json::Value> = (0..count)
            .map(|n| serde_json::json!({"id": format!("model-{n}"), "name": format!("Model {n}")}))
            .collect();
        let row = LoginRow {
            login: LoginId {
                provider: "openai".into(),
                name: "work".into(),
            },
            status: String::new(),
            models: serde_json::from_value(serde_json::Value::Array(offered)).unwrap(),
        };
        let state = FoundingState {
            stage: Stage::Details,
            logins: vec![row],
            ..Default::default()
        };
        app.net
            .founding
            .update(&mut native, |founding, cx| founding.seed(state, cx));
        native.run_until_parked();
        let trigger = native.update(|window, cx| {
            draw(window, cx);
            let trigger = window.find("founding-team-model").bounds();
            window.within("founding-team-model").click("input", cx);
            trigger
        });
        native.run_until_parked();
        let (search, footer_top) = native.update(|window, cx| {
            let nodes = draw(window, cx);
            let [_, found_top, _, _] = bounds(&nodes, "shell:founding-found");
            let search = window
                .elements()
                .into_iter()
                .find(|element| element.label() == Some("Search..."))
                .map(|element| element.bounds());
            (search, found_top)
        });
        let search = search.unwrap_or_else(|| panic!("{count} models: the list did not open"));
        let middle = trigger.top() + trigger.size.height / 2.;
        match upward {
            true => assert!(
                search.bottom() < middle,
                "{count} models: the list opened below its trigger at {search:?}, over the footer"
            ),
            false => {
                assert!(
                    search.top() > middle,
                    "{count} models: the list opened above its trigger at {search:?}"
                );
                assert!(
                    f32::from(search.bottom()) < footer_top,
                    "{count} models: {search:?}"
                );
            }
        }
    }
}
