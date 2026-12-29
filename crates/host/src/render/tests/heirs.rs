//! What held the keys goes from the view: they go on beside where it stood (AX-127).
use super::*;

struct Shown {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
    _fallback: Subscription,
}

impl Shown {
    fn new(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(400.)), |_, _| {
            ViewTree::new(root).with_keys_grant(true)
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        let fallback = native.update(|window, cx| {
            let bare = cx.focus_handle();
            tree.update(cx, |_, cx| {
                cx.on_focus_lost(window, move |_, window, cx| window.focus(&bare, cx))
            })
        });
        Self {
            tree,
            native,
            _fallback: fallback,
        }
    }

    fn focus(&mut self, path: &[&str]) {
        let target = path.iter().map(|key| named_id(key)).collect();
        let command = wire::WidgetCommand::Focus { target };
        self.native.update(|window, cx| {
            let moved = |tree: &mut ViewTree, cx: &mut Context<ViewTree>| {
                tree.execute_widget_command(command, window, cx).unwrap();
            };
            self.tree.update(cx, moved);
        });
        self.native.update(crate::render::draw_frame);
    }

    fn becomes(&mut self, root: wire::Node) -> Option<String> {
        (self.tree).update(&mut self.native, |tree, cx| tree.replace(root, &[], cx));
        self.drawn()
    }

    fn drawn(&mut self) -> Option<String> {
        self.native.update(crate::render::draw_frame);
        self.native.run_until_parked();
        self.native.update(|window, cx| {
            let tree = self.tree.read(cx);
            let fields = tree.fields.iter();
            let field = fields
                .filter(|(_, field)| field.is_focused(window))
                .map(|(path, _)| crate::render::inspect::address(path))
                .next();
            keys_at(tree, window).or(field)
        })
    }
}

fn rows(keys: &[&str]) -> wire::Node {
    let rows: Vec<_> = keys.iter().map(|key| button(key, key)).collect();
    axis_container("root", Axis::Column, rows)
}

#[gpui_kit::test]
fn the_keys_of_a_row_that_goes_are_the_next_ones(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(rows(&["a", "b", "c"]), cx);
    shown.focus(&["root", "b"]);
    let after = shown.becomes(rows(&["a", "c"]));
    assert_eq!(after.as_deref(), Some("root/c"));
    let after = shown.becomes(rows(&["a"]));
    assert_eq!(after.as_deref(), Some("root/a"), "the last one's go back");
    assert_eq!(shown.becomes(rows(&[])), None);
}

fn beside_a_list(asks: bool) -> wire::Node {
    let mut line = button("line", "Resize the list");
    line.interactivity_mut().unwrap().role = Some(gpui_kit::Role::Splitter);
    let title = asks.then(|| button("title", "Create"));
    let panes = [button("list", "Tasks"), line].into_iter().chain(title);
    axis_container("root", Axis::Row, panes)
}

#[gpui_kit::test]
fn the_keys_pass_a_line_between_panes_by(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(beside_a_list(true), cx);
    shown.focus(&["root", "title"]);
    let after = shown.becomes(beside_a_list(false));
    assert_eq!(after.as_deref(), Some("root/list"));
}

#[gpui_kit::test]
fn the_keys_pass_on_through_every_frame_before_a_draw(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(rows(&["a", "b", "c", "d"]), cx);
    shown.focus(&["root", "b"]);
    (shown.tree).update(&mut shown.native, |tree, cx| {
        tree.replace(rows(&["a", "c", "d"]), &[], cx)
    });
    let after = shown.becomes(rows(&["a", "d"]));
    assert_eq!(after.as_deref(), Some("root/d"));
}

#[gpui_kit::test]
fn the_view_that_moved_the_keys_itself_is_not_overruled(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(rows(&["a", "b", "c"]), cx);
    shown.focus(&["root", "b"]);
    (shown.tree).update(&mut shown.native, |tree, cx| {
        tree.replace(rows(&["a", "c"]), &[], cx)
    });
    shown.focus(&["root", "a"]);
    assert_eq!(shown.drawn().as_deref(), Some("root/a"));
}

fn asked(opener: bool, sure: Option<&[&str]>) -> wire::Node {
    let opener = opener.then(|| button("open", "Remove"));
    let rest = ["b", "c"].map(|key| button(key, key));
    let base = axis_container("base", Axis::Column, opener.into_iter().chain(rest));
    let sheet = sure.map(|keys| {
        let keys: Vec<_> = keys.iter().map(|key| button(key, key)).collect();
        axis_container("sheet", Axis::Column, keys)
    });
    let overlay = wire::Node::Overlay {
        id: named_id("sure"),
        label: Some("Remove it?".into()),
        on_dismiss: None,
        children: std::iter::once(base).chain(sheet).collect(),
        style: crate::render::test_style(div().size_full().style().clone()),
    };
    sized("root", overlay, Some(fill()), Some(fill()))
}

#[gpui_kit::test]
fn what_goes_in_a_dialog_leaves_the_keys_in_it(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(asked(true, None), cx);
    shown.focus(&["root", "sure", "base", "open"]);
    let inside = shown.becomes(asked(true, Some(&["yes", "no"])));
    assert_eq!(inside.as_deref(), Some("root/sure/sheet/yes"));
    let inside = shown.becomes(asked(true, Some(&["no"])));
    assert_eq!(inside.as_deref(), Some("root/sure/sheet/no"));
    let bare = shown.becomes(asked(true, Some(&[])));
    assert_eq!(bare, None, "no control of the dialog's is left");
    let in_it = shown.native.update(|window, cx| {
        let tree = shown.tree.read(cx);
        let entry = tree
            .dialogs
            .values()
            .next()
            .map(|dialog| dialog.entry.clone());
        entry.is_some_and(|entry| entry.is_focused(window))
    });
    assert!(in_it, "the dialog itself has them, not what is under it");
}

#[gpui_kit::test]
fn a_dialog_whose_opener_went_gives_the_keys_back_beside_it(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(asked(true, None), cx);
    shown.focus(&["root", "sure", "base", "open"]);
    shown.becomes(asked(true, Some(&["yes"])));
    let inside = shown.becomes(asked(false, Some(&["yes"])));
    assert_eq!(inside.as_deref(), Some("root/sure/sheet/yes"));
    let closed = shown.becomes(asked(false, None));
    assert_eq!(closed.as_deref(), Some("root/sure/base/b"));
}

#[gpui_kit::test]
fn a_dialog_that_closes_as_its_opener_goes_gives_the_keys_back_beside_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut shown = Shown::new(asked(true, None), cx);
    shown.focus(&["root", "sure", "base", "open"]);
    shown.becomes(asked(true, Some(&["yes"])));
    let closed = shown.becomes(asked(false, None));
    assert_eq!(closed.as_deref(), Some("root/sure/base/b"));
}

fn beside_a_field(chip: bool) -> wire::Node {
    let chip = chip.then(|| button("chip", "Remove"));
    let field = input("Name", false, false);
    axis_container("root", Axis::Column, chip.into_iter().chain([field]))
}

#[gpui_kit::test]
fn a_field_takes_the_keys_of_what_went_from_a_key_and_not_from_a_pointer(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut shown = Shown::new(beside_a_field(true), cx);
    shown
        .native
        .simulate_click(point(px(10.), px(10.)), gpui_kit::Modifiers::none());
    assert_eq!(shown.drawn().as_deref(), Some("root/chip"));
    assert_eq!(shown.becomes(beside_a_field(false)), None);
    shown.becomes(beside_a_field(true));
    shown.focus(&["root", "chip"]);
    shown.native.simulate_keystrokes("enter");
    let after = shown.becomes(beside_a_field(false));
    assert!(after.is_some(), "the field has them");
}

#[gpui_kit::test]
fn the_keys_of_a_link_that_goes_are_the_next_stops(cx: &mut gpui_kit::TestAppContext) {
    let screen = |said: bool| {
        let said = said.then(|| container("said", [rich()]));
        let next = button("next", "Next");
        axis_container("root", Axis::Column, said.into_iter().chain([next]))
    };
    let mut shown = Shown::new(screen(true), cx);
    shown.native.update(|window, cx| window.focus_next(cx));
    let on_the_link = shown.native.update(|window, cx| {
        let mut links = shown.tree.read(cx).links.values();
        links.any(|links| links.focus.is_focused(window))
    });
    assert!(on_the_link);
    let after = shown.becomes(screen(false));
    assert_eq!(after.as_deref(), Some("root/next"));
}
