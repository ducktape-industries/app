//! Where a new account stands first beside a sidebar that opens something by itself once it has read:
//! where that takes them, or else at the app's own help.
use super::{Entities, turn};
use crate::runtime::{
    Intent, WindowKey, intent_for_test, seat_drawing_for_test, seat_for_test, slot,
};
use crate::shell::entities::Screen;
use crate::shell::layers::tests::{Seed, open_console};
use crate::ui::layout::{Content, Seat};
use gpui_kit::{TestAppContext, VisualTestContext};

const ROOMS: &str = "arriving-rooms";
const HELP: &str = Content::Help.word();

struct Arrival {
    app: Entities,
    console: WindowKey,
    native: VisualTestContext,
    sidebar: &'static str,
}

impl Arrival {
    fn beside_one_that_reads(sidebar: &'static str, cx: &mut TestAppContext) -> Self {
        let mut seed = Seed::boot();
        seed.roster = Default::default();
        seed.center = Default::default();
        seed.screen = Screen::Desk;
        seed.session.chain = format!("{sidebar}#0a1b2c3d");
        let (app, console, _, mut native) = open_console(seed, cx);
        let network = &app.net.network;
        let roles = abi::Roles::from_iter([(slot::ROLE, sidebar)]);
        network.roster().bind(Some(roles));
        seat_for_test(network, ROOMS, 400);
        seat_drawing_for_test(network, sidebar, 200, reads());
        let listed = crate::runtime::Roster::listing(&[ROOMS, sidebar]);
        app.rail
            .update(&mut native, |rail, cx| rail.read_off(listed, cx));
        turn(&app, &mut native);
        let mut arrival = Self {
            app,
            console,
            native,
            sidebar,
        };
        let account = arrival.app.account.clone();
        account.update(&mut arrival.native, |account, cx| account.welcome(cx));
        turn(&arrival.app, &mut arrival.native);
        assert!(arrival.seated().is_some(), "no sidebar is seated");
        assert_eq!(arrival.opened(), [""; 0], "its sidebar reads still");
        assert!(arrival.is_greeted());
        arrival
    }

    fn seated(&self) -> Option<u64> {
        self.app.windows.read_with(&self.native, |windows, cx| {
            let own = windows.own(self.console).expect("the console");
            own.sidebar.read(cx).hosted().map(|hosted| hosted.instance)
        })
    }

    fn is_greeted(&self) -> bool {
        slot::greets_on(&format!("{}#0a1b2c3d", self.sidebar))
    }

    fn its_person_opens(&mut self, content: Content) {
        let desk = super::desk_of(&self.app, self.console, &self.native);
        desk.update(&mut self.native, |desk, cx| {
            desk.open(content, Seat::Any, cx)
        });
        turn(&self.app, &mut self.native);
    }

    fn its_sidebar_has_read(&mut self, and_opens: Option<&str>) {
        let network = self.app.net.network.clone();
        let seated = self.seated().expect("a seated sidebar");
        seat_drawing_for_test(&network, self.sidebar, 200, view_wire::Node::empty());
        if let Some(link) = and_opens {
            let opens = Intent::OpenLink(link.to_owned());
            intent_for_test(&network, self.sidebar, seated, opens);
        }
        turn(&self.app, &mut self.native);
        assert!(!self.is_greeted());
    }

    fn opened(&self) -> Vec<&'static str> {
        let desk = super::desk_of(&self.app, self.console, &self.native);
        desk.read_with(&self.native, |desk, _| {
            let words = desk.get().panes.iter().map(|pane| pane.content.word());
            words
                .filter(|word| *word != Content::Empty.word())
                .collect()
        })
    }
}

fn reads() -> view_wire::Node {
    let interactivity = view_wire::Interactivity {
        aria: view_wire::Aria {
            busy: true,
            ..Default::default()
        },
        ..Default::default()
    };
    view_wire::Node::Container(view_wire::ContainerNode {
        id: Some(view_wire::ElementIdWire::Name("reads".into())),
        style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
        interactivity: Some(Box::new(interactivity)),
        children: Vec::new(),
    })
}

#[gpui_kit::test]
fn a_new_account_stands_where_its_sidebar_takes_it_and_not_at_help(cx: &mut TestAppContext) {
    let mut arrival = Arrival::beside_one_that_reads("arriving-taken", cx);
    arrival.its_sidebar_has_read(Some(&format!("duck://{ROOMS}/founders")));
    assert_eq!(arrival.opened(), [ROOMS]);
}

#[gpui_kit::test]
fn a_new_account_its_sidebar_takes_nowhere_stands_at_help(cx: &mut TestAppContext) {
    let mut arrival = Arrival::beside_one_that_reads("arriving-left", cx);
    arrival.its_sidebar_has_read(None);
    assert_eq!(arrival.opened(), [HELP]);
}

#[gpui_kit::test]
fn nothing_opens_by_itself_over_what_a_new_account_opened_while_its_sidebar_reads(
    cx: &mut TestAppContext,
) {
    for (sidebar, content) in [
        ("arriving-at-help", Content::Help),
        ("arriving-at-memory", Content::Memory),
        ("arriving-at-rooms", Content::View(ROOMS)),
    ] {
        let mut arrival = Arrival::beside_one_that_reads(sidebar, cx);
        arrival.its_person_opens(content);
        assert!(!arrival.is_greeted(), "{sidebar}");
        arrival.its_sidebar_has_read(None);
        assert_eq!(arrival.opened(), [content.word()]);
    }
}
