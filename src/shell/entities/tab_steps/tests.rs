//! A tab's own Back and Forward over the console (`tab_steps.rs`): what the tab is told, where its steps lead, and the
//! visits a tab loaded again has.
use super::super::arrangement_tests::{close, launched, seeded, show};
use super::super::tests::desk_of;
use super::super::{Entities, Overlay, Screen, SettingsPage};
use super::{tell, walk};
use crate::runtime::WindowKey;
use crate::ui::layout::Side;
use ducktape_host::backend::Typed;
use ducktape_host::contract::testing::TestTab;
use ducktape_host::history::Steps;
use gpui_kit::TestAppContext;

struct Tab {
    told: &'static TestTab,
    app: Entities,
    console: WindowKey,
}

fn steps(back: usize, forward: usize) -> Steps {
    Steps { back, forward }
}

impl Tab {
    fn opens(chain: &str, is_loaded_again: bool, cx: &mut TestAppContext) -> Self {
        let told = TestTab::kept(is_loaded_again);
        let (app, console) = launched(chain, cx);
        cx.update(|cx| tell(&app.windows, cx));
        Self { told, app, console }
    }

    fn on_chat(chain: &str, cx: &mut TestAppContext) -> Self {
        let tab = Self::opens(chain, false, cx);
        seeded(&tab.app, tab.console, cx);
        tab
    }

    fn opens_a_program(&self, program: &'static str, cx: &mut TestAppContext) {
        desk_of(&self.app, self.console, cx).update(cx, |desk, cx| desk.another(program, cx));
        cx.run_until_parked();
    }

    fn walks(&self, by: isize, cx: &mut TestAppContext) -> Steps {
        cx.update(|cx| walk(&self.app.windows, by, cx));
        cx.run_until_parked();
        *(self.told.walked.lock().unwrap())
            .last()
            .expect("an answer")
    }

    fn shows(&self, cx: &TestAppContext) -> &'static str {
        desk_of(&self.app, self.console, cx).read_with(cx, |desk, _| {
            let layout = desk.get();
            layout.panes[layout.focused()].content.word()
        })
    }

    fn stands(&self) -> Option<Steps> {
        self.told.stood.lock().unwrap().last().copied()
    }

    fn overlays(&self, open: Overlay, cx: &mut TestAppContext) {
        let overlays = self.app.windows.read_with(cx, |windows, _| {
            windows
                .own(self.console)
                .expect("its window")
                .overlays
                .clone()
        });
        overlays.update(cx, |overlays, cx| overlays.open(open, cx));
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_tabs_back_and_forward_walk_the_screens_of_the_desk(cx: &mut TestAppContext) {
    let tab = Tab::on_chat("tab-walks#41414141", cx);
    assert_eq!(tab.stands(), Some(steps(0, 0)));
    tab.opens_a_program("files", cx);
    tab.opens_a_program("task", cx);
    assert_eq!(tab.stands(), Some(steps(2, 0)));
    assert_eq!(tab.walks(-1, cx), steps(1, 1));
    assert_eq!(tab.shows(cx), "files");
    assert_eq!(tab.walks(1, cx), steps(2, 0));
    assert_eq!(tab.shows(cx), "task");
    assert_eq!(tab.walks(-2, cx), steps(0, 2), "two presses heard as one");
    assert_eq!(tab.shows(cx), "chat");
    assert_eq!(
        tab.walks(-1, cx),
        steps(0, 2),
        "answered with nowhere to go"
    );
}

#[gpui_kit::test]
fn a_tabs_back_goes_on_into_the_place_the_person_was_in_before(cx: &mut TestAppContext) {
    let tab = Tab::on_chat("tab-split#42424242", cx);
    tab.opens_a_program("files", cx);
    let desk = desk_of(&tab.app, tab.console, cx);
    desk.update(cx, |desk, cx| desk.carry(Side::Right, cx));
    cx.run_until_parked();
    assert_eq!(tab.stands(), Some(steps(1, 0)), "chat is beside it");
    assert_eq!(tab.walks(-1, cx), steps(0, 1));
    assert_eq!(tab.shows(cx), "chat");
    assert_eq!(tab.walks(1, cx), steps(1, 0));
    assert_eq!(tab.shows(cx), "files");
}

#[gpui_kit::test]
fn a_tabs_back_closes_what_covers_the_desk_first(cx: &mut TestAppContext) {
    let tab = Tab::on_chat("tab-covered#43434343", cx);
    tab.opens_a_program("files", cx);
    tab.overlays(Overlay::Settings(SettingsPage::default()), cx);
    assert_eq!(tab.stands(), Some(steps(2, 0)));
    assert_eq!(tab.walks(1, cx), steps(2, 0), "nothing is ahead of it");
    assert_eq!(tab.walks(-1, cx), steps(1, 0));
    assert_eq!(tab.shows(cx), "files");
    tab.overlays(Overlay::Network, cx);
    assert_eq!(
        tab.stands(),
        Some(steps(1, 0)),
        "a list hung over it is no screen"
    );
    assert_eq!(tab.walks(-1, cx), steps(0, 1));
    assert_eq!(tab.shows(cx), "chat");
}

#[gpui_kit::test]
fn a_tabs_back_presses_the_launchers_and_hears_nothing_while_the_app_connects(
    cx: &mut TestAppContext,
) {
    let tab = Tab::on_chat("tab-launcher#44444444", cx);
    show(
        &tab.app,
        Screen::Recover {
            typed: Typed::ToJoin,
        },
        cx,
    );
    assert_eq!(tab.stands(), Some(steps(1, 0)));
    assert_eq!(tab.walks(-1, cx), steps(0, 0));
    let screen = tab.app.screen.read_with(cx, |screen, _| *screen.get());
    assert!(matches!(screen, Screen::Account { .. }), "{screen:?}");
    let told = tab.told.stood.lock().unwrap().len();
    show(&tab.app, Screen::Unlock { awaiting: true }, cx);
    assert_eq!(tab.told.stood.lock().unwrap().len(), told);
}

#[gpui_kit::test]
fn the_browser_leaves_the_profile_before_it_leaves_setup(cx: &mut TestAppContext) {
    use ducktape_host::session::{FoundingState, Stage};
    let tab = Tab::on_chat("tab-workspace#45454545", cx);
    let setup = &tab.app.net.founding;
    setup.update(cx, |setup, cx| {
        setup.seed(
            FoundingState {
                stage: Stage::Names,
                ..FoundingState::default()
            },
            cx,
        )
    });
    show(&tab.app, Screen::Founding, cx);
    assert_eq!(tab.stands(), Some(steps(1, 0)));
    setup.update(cx, |setup, cx| {
        setup.ask_profile(["pond", "", ""].map(str::to_owned), cx)
    });
    assert_eq!(tab.stands(), Some(steps(2, 0)));
    assert_eq!(tab.walks(-1, cx), steps(1, 0));
    setup.read_with(cx, |setup, _| {
        assert_eq!(setup.get().stage, Stage::Names);
        assert!(!setup.get().profile);
    });
    assert_eq!(tab.walks(-1, cx), steps(0, 0));
    assert_eq!(
        tab.app.screen.read_with(cx, |screen, _| *screen.get()),
        Screen::Connect
    );
}

fn left_on_files(chain: &str, cx: &mut TestAppContext) {
    let tab = Tab::on_chat(chain, cx);
    tab.opens_a_program("files", cx);
    (tab.app.windows).update(cx, |windows, cx| windows.quit(cx));
    close(&tab.app, tab.console, cx);
}

#[gpui_kit::test]
fn a_tab_loaded_again_goes_back_to_the_screen_before(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    const CHAIN: &str = "tab-again#45454545";
    left_on_files(CHAIN, cx_a);
    let again = Tab::opens(CHAIN, true, cx_b);
    assert_eq!(again.shows(cx_b), "files");
    assert_eq!(again.stands(), Some(steps(1, 0)));
    assert_eq!(again.walks(-1, cx_b), steps(0, 1));
    assert_eq!(again.shows(cx_b), "chat");
}

#[gpui_kit::test]
fn a_new_tab_has_nothing_before_its_first_screen(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    const CHAIN: &str = "tab-new#46464646";
    left_on_files(CHAIN, cx_a);
    let new = Tab::opens(CHAIN, false, cx_b);
    assert_eq!(new.shows(cx_b), "files");
    assert_eq!(new.stands(), Some(steps(0, 0)));
}
