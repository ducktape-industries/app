//! A field walks a list that stands elsewhere, a node is told as the keys come into it and leave, and
//! Tab passes what stands in a row the arrows are not on.
use super::heard::told_to_a_reader;
use super::*;
use gpui_kit::{Role, VisualTestContext};
use std::cell::RefCell;
use std::rc::Rc;

pub(super) const NEAR: u32 = 7;

pub(super) fn acts(node: &mut wire::Node) -> &mut wire::Interactivity {
    let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = node else {
        unreachable!()
    };
    interactivity.get_or_insert_default()
}

fn row(key: &str, is_active: bool, holds: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    let mut row = container(key, holds);
    let acts = acts(&mut row);
    acts.role = Some(Role::ListBoxOption);
    acts.aria.label = Some(key.to_owned().into());
    acts.aria.selected = Some(is_active);
    acts.aria.active_descendant = is_active;
    row
}

fn list(rows: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    let mut list = container("people", rows);
    let acts = acts(&mut list);
    acts.role = Some(Role::ListBox);
    acts.aria.label = Some("People".into());
    acts.focusable = true;
    acts.tab_stop = Some(true);
    list
}

fn walking(mut field: wire::Node) -> wire::Node {
    if let wire::Node::Field { options, .. } = &mut field {
        options.walks = Some(named_id("people"));
    }
    field
}

pub(super) struct Shown {
    pub(super) tree: Entity<ViewTree>,
    pub(super) native: VisualTestContext,
    told: Rc<RefCell<Vec<bool>>>,
}

impl Shown {
    pub(super) fn new(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        let (tree, mut native) = super::typed::seated(root, cx);
        native.update(|window, _| {
            window.activate_window();
            window.simulate_a11y();
        });
        native.run_until_parked();
        let told = Rc::<RefCell<Vec<bool>>>::default();
        let hears = told.clone();
        native.update(|_, cx| {
            let events = cx.subscribe(&tree, move |_, event, _| {
                if let wire::Event::FocusWithin { handler, within } = event {
                    assert_eq!(*handler, NEAR);
                    hears.borrow_mut().push(*within);
                }
            });
            events.detach();
        });
        let mut shown = Self { tree, native, told };
        shown.drawn();
        shown
    }

    pub(super) fn drawn(&mut self) {
        self.native.run_until_parked();
        self.native.update(crate::render::draw_frame);
        self.native.run_until_parked();
    }

    pub(super) fn focus(&mut self, path: &[&str]) {
        let target = path.iter().map(|key| named_id(key)).collect();
        let command = wire::WidgetCommand::Focus { target };
        self.native.update(|window, cx| {
            let moved = |tree: &mut ViewTree, cx: &mut Context<ViewTree>| {
                tree.execute_widget_command(command, window, cx).unwrap();
            };
            self.tree.update(cx, moved);
        });
        self.drawn();
    }

    fn a_key(&mut self, key: &str) {
        self.native.simulate_keystrokes(key);
        self.drawn();
    }

    fn tab(&mut self) -> Option<String> {
        self.native.update(|window, cx| window.focus_next(cx));
        self.drawn();
        self.keys()
    }

    pub(super) fn keys(&mut self) -> Option<String> {
        self.native
            .update(|window, cx| keys_at(self.tree.read(cx), window))
    }

    pub(super) fn becomes(&mut self, root: wire::Node) {
        (self.tree).update(&mut self.native, |tree, cx| tree.replace(root, &[], cx));
        self.drawn();
    }

    pub(super) fn said(&mut self) -> Vec<bool> {
        std::mem::take(&mut self.told.borrow_mut())
    }
}

#[gpui_kit::test]
fn the_row_a_field_walks_is_heard_while_the_field_has_the_keys(cx: &mut gpui_kit::TestAppContext) {
    let page = |active: usize, is_open: bool| {
        let rows = ["Ada", "Bea"].iter().enumerate();
        let rows = rows.map(|(at, name)| row(name, at == active, []));
        let list = is_open.then(|| list(rows));
        let field = walking(input("Who", false, false));
        container("page", [field].into_iter().chain(list))
    };
    let mut shown = Shown::new(page(0, true), cx);
    shown.focus(&["page", "i"]);
    let told = told_to_a_reader(&mut shown.native);
    assert_eq!(told.focused().unwrap()["label"], "Ada");
    let field = |shown: &mut Shown| {
        let told = told_to_a_reader(&mut shown.native);
        let field = told.named("Who").clone();
        (field["role"].clone(), field["expanded"].clone())
    };
    assert_eq!(field(&mut shown), ("EditableComboBox".into(), true.into()));

    shown.becomes(page(1, true));
    let told = told_to_a_reader(&mut shown.native);
    assert_eq!(told.focused().unwrap()["label"], "Bea");

    shown.becomes(page(1, false));
    assert_eq!(field(&mut shown), ("EditableComboBox".into(), false.into()));
    let told = told_to_a_reader(&mut shown.native);
    assert_eq!(told.focused().unwrap()["label"], "Who");
}

#[gpui_kit::test]
fn a_row_drawn_before_the_field_that_walks_it_is_heard_too(cx: &mut gpui_kit::TestAppContext) {
    let people = list([row("Ada", true, [])]);
    let field = walking(input("Who", false, false));
    let mut shown = Shown::new(container("page", [people, field]), cx);
    shown.focus(&["page", "i"]);
    let told = told_to_a_reader(&mut shown.native);
    assert_eq!(told.focused().unwrap()["label"], "Ada");

    shown.focus(&["page", "people"]);
    let told = told_to_a_reader(&mut shown.native);
    assert_eq!(told.focused().unwrap()["label"], "Ada");
}

#[gpui_kit::test]
fn a_press_in_a_field_leaves_the_page_where_it_is_until_another_row_is_marked(
    cx: &mut gpui_kit::TestAppContext,
) {
    let tall = |key: &str, height: f32| {
        let style = div().h(px(height)).flex_none().style().clone();
        container_with_style(key, style, [])
    };
    let page = |active: usize| {
        let rows = ["Ada", "Bea"].iter().enumerate();
        let rows = rows.map(|(at, name)| {
            let mut marked = row(name, at == active, [tall("words", 40.)]);
            acts(&mut marked).aria.selected = None;
            marked
        });
        let mut style = div().size_full().flex().flex_col();
        style.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
        let field = walking(input("Who", false, false));
        let shows = [field, tall("between", 600.), list(rows)];
        container_with_style("page", style.style().clone(), shows)
    };
    let scrolled = |shown: &Shown| {
        let tree = shown.tree.read_with(&shown.native, |tree, _| {
            tree.scrolled_for_test(&[named_id("page")])
        });
        tree.unwrap()
    };
    let mut shown = Shown::new(page(0), cx);
    assert_eq!(scrolled(&shown), 0.);
    let on_the_field = gpui_kit::point(px(10.), px(10.));
    (shown.native).simulate_click(on_the_field, gpui_kit::Modifiers::none());
    shown.drawn();
    let told = told_to_a_reader(&mut shown.native);
    assert_eq!(told.focused().unwrap()["label"], "Ada", "the field walks");
    assert_eq!(scrolled(&shown), 0., "the press moves nothing");
    shown.native.simulate_keystrokes("a");
    shown.drawn();
    assert_eq!(scrolled(&shown), 0., "no other row is marked yet");
    shown.becomes(page(1));
    assert!(scrolled(&shown) < -300., "Bea is brought into sight");
}

#[gpui_kit::test]
fn a_node_is_told_as_the_keys_come_into_it_and_leave_it(cx: &mut gpui_kit::TestAppContext) {
    let page = |has_card: bool| {
        let mut card = container("card", [button("open", "Open"), button("share", "Share")]);
        acts(&mut card).on_focus_within = Some(NEAR);
        let card = has_card.then_some(card);
        let before = [button("before", "Before")];
        container("page", before.into_iter().chain(card))
    };
    let mut shown = Shown::new(page(true), cx);
    shown.focus(&["page", "before"]);
    assert!(shown.said().is_empty());
    assert_eq!(shown.tab().as_deref(), Some("page/card/open"));
    assert_eq!(shown.said(), [true]);
    assert_eq!(shown.tab().as_deref(), Some("page/card/share"));
    assert!(shown.said().is_empty(), "a move inside it is not told");
    assert_eq!(shown.tab().as_deref(), Some("page/before"));
    assert_eq!(shown.said(), [false]);

    shown.focus(&["page", "card", "open"]);
    assert_eq!(shown.said(), [true]);
    shown.becomes(page(false));
    assert!(shown.said().is_empty(), "it went with the keys in it");
}

#[gpui_kit::test]
fn tab_passes_what_stands_in_a_row_the_arrows_are_not_on(cx: &mut gpui_kit::TestAppContext) {
    let page = |active: usize| {
        let rows = ["Ada", "Bea", "Cyd"].iter().enumerate();
        let rows = rows.map(|(at, name)| {
            let link = button(&format!("{name}-link"), &format!("{name}'s link"));
            row(name, at == active, [link])
        });
        container("page", [list(rows), button("after", "After")])
    };
    let mut shown = Shown::new(page(0), cx);
    shown.focus(&["page", "people"]);
    assert_eq!(shown.tab().as_deref(), Some("page/people/Ada/Ada-link"));
    assert_eq!(shown.tab().as_deref(), Some("page/after"));

    shown.focus(&["page", "people"]);
    shown.becomes(page(1));
    assert_eq!(shown.tab().as_deref(), Some("page/people/Bea/Bea-link"));
    assert_eq!(shown.tab().as_deref(), Some("page/after"));

    shown.focus(&["page", "people", "Ada", "Ada-link"]);
    let past = shown.tab();
    assert_eq!(past.as_deref(), Some("page/people/Bea/Bea-link"));
    assert_eq!(shown.tab().as_deref(), Some("page/after"));
}

#[gpui_kit::test]
fn the_ring_round_a_row_is_a_line_of_ink_and_one_of_the_page_whatever_the_row_shows(
    cx: &mut gpui_kit::TestAppContext,
) {
    let photo = div().size(px(80.)).bg(gpui_kit::black()).style().clone();
    let photo = container_with_style("photo", photo, []);
    let page = container("page", [list([row("Ada", true, [photo])])]);
    let mut shown = Shown::new(page, cx);
    shown.focus(&["page", "people"]);
    let over_the_photo = |shown: &mut Shown| ring_over(gpui_kit::black().into(), &mut shown.native);
    assert!(over_the_photo(&mut shown).is_empty(), "no key was pressed");
    shown.a_key("a");
    assert_eq!(over_the_photo(&mut shown), ink_beside_its_opposite(cx));
}
