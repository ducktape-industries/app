//! What a node's motion does beyond its look: its height, what comes later than its holder, a look
//! that follows a scroller, the spread of a press, and dust.
use super::motion::{drawn_card, frames, later, painted};
use super::*;

fn red() -> gpui_kit::Hsla {
    gpui_kit::rgb(0xff0000).into()
}

fn green() -> gpui_kit::Hsla {
    gpui_kit::rgb(0x00ff00).into()
}

pub(super) fn timing() -> wire::Timing {
    wire::Timing {
        duration_ms: 200,
        ..Default::default()
    }
}

pub(super) fn moving(
    id: &str,
    look: gpui_kit::Div,
    motion: wire::Motion,
    children: Vec<wire::Node>,
) -> wire::Node {
    let mut look = look;
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(id)),
        style: crate::render::test_style(look.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children,
    })
}

fn still(id: &str, look: gpui_kit::Div) -> wire::Node {
    moving(id, look, Default::default(), Vec::new())
}

fn card() -> wire::Node {
    still("card", div().w(px(40.)).h(px(40.)).bg(red()))
}

pub(super) fn over_a_card(held: Option<f32>, enter: bool) -> wire::Node {
    over_a_card_in(held, enter, timing())
}

pub(super) fn over_a_card_in(held: Option<f32>, enter: bool, height: wire::Timing) -> wire::Node {
    let motion = wire::Motion {
        height: Some(height),
        enter: enter.then(wire::Enter::default),
        ..Default::default()
    };
    let held = held.map(|tall| still("held", div().w(px(80.)).h(px(tall)).bg(green())));
    let folds = moving("folds", div(), motion, held.into_iter().collect());
    container("root", [folds, card()])
}

struct Pane {
    window: gpui_kit::WindowHandle<ViewTree>,
    native: gpui_kit::VisualTestContext,
}

impl Pane {
    fn of(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(root));
        let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let mut pane = Self { window, native };
        frames(&mut pane.native, 2);
        pane
    }

    fn turns(&mut self, root: wire::Node, cx: &mut gpui_kit::TestAppContext) {
        let window = self.window;
        cx.update(|cx| window.update(cx, |tree, _, cx| tree.replace(root, &[], cx)))
            .unwrap();
    }

    fn turns_as_a_frame_comes(&mut self, root: wire::Node) {
        a_frame_later(&self.native);
        self.native.update(|window, cx| {
            window.simulate_next_frame(cx);
            let tree = window.root::<ViewTree>().flatten().expect("a tree");
            tree.update(cx, |tree, cx| tree.replace(root, &[], cx));
        });
        self.native.update(crate::render::draw_frame);
    }

    fn card_at(&mut self) -> f32 {
        let [_, y] = self.card_at_both();
        y
    }

    fn card_at_both(&mut self) -> [f32; 2] {
        let (_, at) = drawn_card(&mut self.native);
        at
    }

    fn quads(&mut self) -> usize {
        self.native.update(|window, cx| {
            crate::render::refresh_and_draw(window, cx);
            window.painted_quads().len()
        })
    }

    /// How many dots are seen above `top`.
    fn dots_over(&mut self, top: f32) -> usize {
        self.native.update(|window, cx| {
            crate::render::refresh_and_draw(window, cx);
            let scale = window.scale_factor();
            let quads = window.painted_quads().into_iter();
            let shown = quads.map(|quad| quad.bounds.intersect(&quad.content_mask.bounds));
            let is_a_dot = |tall: f32| 0. < tall && tall < 4.;
            shown
                .filter(|shown| is_a_dot(shown.size.height.0 / scale))
                .filter(|shown| shown.bottom().0 / scale <= top)
                .count()
        })
    }
}

#[gpui_kit::test]
fn a_height_eases_to_what_the_node_holds_now(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(over_a_card(Some(40.), false), cx);
    assert_eq!(pane.card_at(), 40.);
    pane.turns(over_a_card(Some(120.), false), cx);
    assert_eq!(pane.card_at(), 40., "it starts from the height it had");
    frames(&mut pane.native, 12);
    let on_its_way = pane.card_at();
    assert!((60.0..110.).contains(&on_its_way), "{on_its_way}");
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 120.);
}

fn over_what_slides(held: Option<f32>) -> wire::Node {
    over_what_slides_in(held, timing())
}

fn over_what_slides_in(held: Option<f32>, height: wire::Timing) -> wire::Node {
    let motion = wire::Motion {
        moves: Some(wire::Moves {
            timing: timing(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let wire::Node::Container(mut root) = over_a_card_in(held, false, height) else {
        unreachable!("a container")
    };
    let look = div().w(px(40.)).h(px(40.)).bg(red());
    root.children[1] = moving("card", look, motion, Vec::new());
    wire::Node::Container(root)
}

#[gpui_kit::test]
fn what_slides_goes_with_the_height_over_it_and_never_after_it(cx: &mut gpui_kit::TestAppContext) {
    let mut stood = |tree: fn(Option<f32>) -> wire::Node| {
        let mut pane = Pane::of(tree(Some(40.)), cx);
        let mut at = Vec::new();
        for (held, plays) in [
            (Some(300.), 7),
            (Some(300.), 24),
            (None, 7),
            (Some(200.), 24),
        ] {
            pane.turns(tree(held), cx);
            for _ in 0..plays {
                at.push(pane.card_at().round());
                frames(&mut pane.native, 1);
            }
        }
        at
    };
    let still = stood(|held| over_a_card(held, false));
    assert_eq!(stood(over_what_slides), still);
}

#[gpui_kit::test]
fn what_a_frame_moves_slides_again_once_a_height_drew_for_as_long_as_it_asked(
    cx: &mut gpui_kit::TestAppContext,
) {
    let comes_to_rest_slowly = wire::Timing {
        curve: wire::Curve {
            bezier: Some([0.2, 0., 0., 1.]),
            ..Default::default()
        },
        ..timing()
    };
    let tree = |held: f32| over_what_slides_in(Some(held), comes_to_rest_slowly.clone());
    let mut pane = Pane::of(tree(40.), cx);
    pane.turns(tree(300.), cx);
    pane.native.run_until_parked();
    let one_frame = std::time::Duration::ZERO;
    let asks_for_another = |_: &_| crate::frames::deliver(&mut pane.native, one_frame) > 0;
    let drawn = (0..100).take_while(asks_for_another).count();
    assert!((5..100).contains(&drawn), "{drawn}");
    later(&mut pane.native);
    let wire::Node::Container(mut root) = tree(300.) else {
        unreachable!("a container")
    };
    root.children.reverse();
    pane.turns(wire::Node::Container(root), cx);
    frames(&mut pane.native, 6);
    let on_its_way = pane.card_at();
    assert!((50.0..280.).contains(&on_its_way), "{on_its_way}");
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 0.);
}

#[gpui_kit::test]
fn a_node_that_was_shut_opens_from_nothing_however_wide_it_is_now(
    cx: &mut gpui_kit::TestAppContext,
) {
    let folds = |held: Option<f32>, wide: f32| {
        let wire::Node::Container(mut root) = over_a_card(held, false) else {
            unreachable!("a container")
        };
        let motion = wire::Motion {
            height: Some(timing()),
            ..Default::default()
        };
        let held = root.children[0].children().to_vec();
        root.children[0] = moving("folds", div().w(px(wide)), motion, held);
        wire::Node::Container(root)
    };
    let mut pane = Pane::of(folds(Some(120.), 80.), cx);
    pane.turns(folds(None, 80.), cx);
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 0.);
    pane.turns(folds(Some(120.), 160.), cx);
    frames(&mut pane.native, 6);
    let on_its_way = pane.card_at();
    assert!((20.0..100.).contains(&on_its_way), "{on_its_way}");
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 120.);
}

#[gpui_kit::test]
fn a_height_eased_over_no_time_is_there_at_once_and_is_where_the_next_begins(
    cx: &mut gpui_kit::TestAppContext,
) {
    let at_once = wire::Timing::default();
    let mut pane = Pane::of(over_a_card_in(Some(40.), false, at_once.clone()), cx);
    pane.turns(over_a_card_in(Some(120.), false, at_once), cx);
    assert_eq!(pane.card_at(), 120.);
    pane.turns(over_a_card(Some(0.), false), cx);
    assert_eq!(pane.card_at(), 120.);
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 0.);
}

#[gpui_kit::test]
fn a_node_that_empties_over_no_time_holds_nothing_at_once(cx: &mut gpui_kit::TestAppContext) {
    let at_once = wire::Timing::default();
    for before in [at_once.clone(), timing()] {
        let mut pane = Pane::of(over_a_card_in(Some(120.), false, before), cx);
        assert_eq!(pane.card_at(), 120.);
        pane.turns(over_a_card_in(None, false, at_once.clone()), cx);
        assert_eq!(pane.card_at(), 0.);
        assert!(!painted(&mut pane.native, green()));
    }
}

#[gpui_kit::test]
fn a_node_that_closes_is_shut_at_once_as_its_height_takes_no_time_any_more(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut pane = Pane::of(over_a_card(Some(120.), false), cx);
    pane.turns(over_a_card(None, false), cx);
    frames(&mut pane.native, 6);
    assert!(painted(&mut pane.native, green()), "it is on its way");
    pane.turns(over_a_card_in(None, false, wire::Timing::default()), cx);
    assert_eq!(pane.card_at(), 0.);
    assert!(!painted(&mut pane.native, green()));
}

#[gpui_kit::test]
fn a_node_that_enters_with_a_height_opens_from_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(container("root", [card()]), cx);
    pane.turns(over_a_card(Some(120.), true), cx);
    assert_eq!(pane.card_at(), 0.);
    frames(&mut pane.native, 12);
    let on_its_way = pane.card_at();
    assert!((20.0..100.).contains(&on_its_way), "{on_its_way}");
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 120.);
}

#[gpui_kit::test]
fn a_node_that_empties_shows_what_it_held_until_it_has_closed(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(over_a_card(Some(120.), false), cx);
    pane.turns(over_a_card(None, false), cx);
    assert_eq!(pane.card_at(), 120.);
    frames(&mut pane.native, 12);
    let on_its_way = pane.card_at();
    assert!((20.0..100.).contains(&on_its_way), "{on_its_way}");
    assert!(painted(&mut pane.native, green()), "it still shows it");
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 0.);
    assert!(!painted(&mut pane.native, green()), "and lets it go closed");
}

#[gpui_kit::test]
fn a_node_opens_from_nothing_though_one_it_holds_is_empty(cx: &mut gpui_kit::TestAppContext) {
    let over_an_empty_one = |held: Option<f32>| {
        let motion = wire::Motion {
            height: Some(timing()),
            ..Default::default()
        };
        let held = held.map(|held| {
            let tall = still("held", div().w(px(80.)).h(px(held)).bg(green()));
            [tall, moving("inner", div(), motion.clone(), Vec::new())]
        });
        let outer = held.into_iter().flatten().collect();
        let outer = moving("outer", div(), motion.clone(), outer);
        container("root", [outer, card()])
    };
    let mut pane = Pane::of(over_an_empty_one(None), cx);
    pane.turns(over_an_empty_one(Some(120.)), cx);
    assert_eq!(pane.card_at(), 0.);
    frames(&mut pane.native, 12);
    let on_its_way = pane.card_at();
    assert!((20.0..100.).contains(&on_its_way), "{on_its_way}");
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 120.);
}

fn within_another(held: Option<f32>) -> wire::Node {
    let motion = wire::Motion {
        height: Some(timing()),
        ..Default::default()
    };
    let inner = held.map(|held| {
        let tall = still("held", div().w(px(80.)).h(px(held)).bg(green()));
        moving("inner", div(), motion.clone(), vec![tall])
    });
    let outer = moving("outer", div(), motion, inner.into_iter().collect());
    container("root", [outer, card()])
}

#[gpui_kit::test]
fn a_node_that_empties_while_one_it_holds_is_on_its_way_closes_from_where_it_is(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut pane = Pane::of(within_another(Some(40.)), cx);
    pane.turns(within_another(Some(120.)), cx);
    frames(&mut pane.native, 8);
    let on_its_way = pane.card_at();
    assert!((45.0..115.).contains(&on_its_way), "{on_its_way}");
    pane.turns(within_another(None), cx);
    let turned = pane.card_at();
    assert!((turned - on_its_way).abs() < 2., "{on_its_way} {turned}");
    frames(&mut pane.native, 6);
    let closing = pane.card_at();
    assert!((1.0..on_its_way - 1.).contains(&closing), "{closing}");
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 0.);
}

#[gpui_kit::test]
fn a_node_goes_with_one_it_holds_whose_height_is_on_its_way(cx: &mut gpui_kit::TestAppContext) {
    let mut alone = Pane::of(over_a_card(Some(40.), false), cx);
    alone.turns(over_a_card(Some(120.), false), cx);
    frames(&mut alone.native, 12);
    let expected = alone.card_at();
    let mut held = Pane::of(within_another(Some(40.)), cx);
    held.turns(within_another(Some(120.)), cx);
    frames(&mut held.native, 12);
    let on_its_way = held.card_at();
    assert!(
        (on_its_way - expected).abs() < 2.,
        "{on_its_way} {expected}"
    );
    later(&mut held.native);
    assert_eq!(held.card_at(), 120.);
}

#[gpui_kit::test]
fn a_node_that_comes_later_enters_only_where_its_holder_was_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    let held = |id: &str| {
        let motion = wire::Motion {
            enter: Some(wire::Enter {
                pose: wire::Pose {
                    translate: Some([0., 50.]),
                    ..Default::default()
                },
                timing: timing(),
                joining: true,
            }),
            ..Default::default()
        };
        let card = moving(id, div().w(px(40.)).h(px(40.)).bg(red()), motion, vec![]);
        let holder = moving("holder", div(), Default::default(), vec![card]);
        container("root", [holder])
    };
    let mut pane = Pane::of(container("root", []), cx);
    pane.turns(held("one"), cx);
    assert_eq!(pane.card_at(), 0., "it came with its holder");
    pane.turns(held("two"), cx);
    assert_eq!(pane.card_at(), 50., "it joined it");
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 0.);
}

#[gpui_kit::test]
fn a_node_that_was_there_unseen_does_not_come_later(cx: &mut gpui_kit::TestAppContext) {
    let row = |at: usize| {
        let motion = wire::Motion {
            enter: Some(wire::Enter {
                pose: wire::Pose {
                    translate: Some([60., 0.]),
                    ..Default::default()
                },
                timing: timing(),
                joining: true,
            }),
            ..Default::default()
        };
        let look = match at {
            20 => div().w(px(40.)).h(px(40.)).bg(red()),
            _ => div().w(px(80.)).h(px(40.)),
        };
        let mark = moving(&format!("mark-{at}"), look, motion, Vec::new());
        moving(&format!("row-{at}"), div(), Default::default(), vec![mark])
    };
    let mut list = div().h(px(200.)).w(px(80.));
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let rows = (0..30).map(row).collect();
    let list = moving("rooms", list, Default::default(), rows);
    let mut pane = Pane::of(container("root", [list]), cx);
    scroll_by(&mut pane, 780., cx);
    let (_, [x, _]) = drawn_card(&mut pane.native);
    assert_eq!(x, 0., "the scroller only brought it into sight");
}

pub(super) fn talk_of(
    rows: Vec<wire::Node>,
    sizing: wire::ListSizingBehavior,
    look: gpui_kit::Div,
) -> wire::Node {
    let mut look = look;
    wire::Node::List {
        id: named_id("talk"),
        path: vec![named_id("root"), named_id("talk")],
        item_count: rows.len(),
        alignment: wire::ListAlignment::Top,
        overdraw: 0.,
        sizing,
        following_tail: false,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(look.style().clone()),
        interactivity: Default::default(),
        children: rows,
    }
}

#[gpui_kit::test]
fn a_row_that_closes_leaves_no_room_in_a_list_as_tall_as_its_rows(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |held: Option<f32>| {
        let motion = wire::Motion {
            height: Some(timing()),
            ..Default::default()
        };
        let held = held.map(|tall| still("held", div().w(px(80.)).h(px(tall)).bg(green())));
        let folds = moving("folds", div(), motion, held.into_iter().collect());
        let infer = wire::ListSizingBehavior::Infer;
        let list = talk_of(vec![folds], infer, div().w_full().flex_none());
        container("root", [list, card()])
    };
    let mut pane = Pane::of(talk(Some(120.)), cx);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 120.);
    pane.turns(talk(None), cx);
    frames(&mut pane.native, 2);
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 0.);
}

fn a_frame_later(native: &gpui_kit::VisualTestContext) {
    let a_frame = std::time::Duration::from_micros(8334);
    native.executor().advance_clock(a_frame);
}

pub(super) fn frames_it_asks_for(native: &mut gpui_kit::VisualTestContext, count: usize) {
    for _ in 0..count {
        a_frame_later(native);
        native.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        native.run_until_parked();
        native.update(crate::render::draw_frame);
    }
}

#[gpui_kit::test]
fn a_list_as_tall_as_its_rows_goes_with_one_that_opens_or_closes(
    cx: &mut gpui_kit::TestAppContext,
) {
    goes_with_a_row_that_waits(0, cx);
}

#[gpui_kit::test]
fn a_list_as_tall_as_its_rows_sets_out_with_one_that_waited(cx: &mut gpui_kit::TestAppContext) {
    goes_with_a_row_that_waits(100, cx);
}

fn stands_on(pane: &mut Pane, foot: &str, row: &str) -> f32 {
    pane.native.update(|window, _| {
        let of = |key: &str| window.find(crate::render::view_id(key)).bounds();
        let (row, foot) = (of(row), of(foot));
        let apart = f32::from(foot.top() - row.bottom());
        assert!(
            apart.abs() < 0.1,
            "{apart} between a list's last row and what stands under it"
        );
        f32::from(foot.top())
    })
}

fn boxed(id: &str, tall: f32, children: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    let mut look = div().w_full().h(px(tall)).flex_none();
    container_with_style(id, look.style().clone(), children)
}

fn list_over_a_foot(within: &[&str], held: Option<f32>) -> wire::Node {
    let rows = [row_that_opens(held)]
        .into_iter()
        .chain(rows_of_thirty(0..1));
    let look = div().w_full().flex_none();
    let mut list = talk_of(rows.collect(), wire::ListSizingBehavior::Infer, look);
    if let wire::Node::List { path, .. } = &mut list {
        path.splice(1..1, within.iter().map(|id| named_id(id)));
    }
    let foot = still("foot", div().w_full().h(px(10.)));
    boxed("box", 190., [list, foot])
}

#[gpui_kit::test]
fn a_list_as_tall_as_its_rows_goes_with_them_whatever_is_drawn_before_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    for at in 0..=6 {
        let talk = |held: Option<f32>| {
            let beside = |nth: usize| {
                let eases = folds_after(0, held.map(|_| 20.));
                boxed(&format!("beside-{nth}"), 20., [eases])
            };
            let mut boxes: Vec<_> = (0..6).map(beside).collect();
            boxes.insert(at, list_over_a_foot(&["box"], held));
            container("root", boxes)
        };
        let ends = |pane: &mut Pane| stands_on(pane, "foot", "row-0") - 20. * at as f32;
        let mut pane = Pane::of(talk(None), cx);
        assert_eq!(ends(&mut pane), 70.);
        for (held, to) in [(Some(60.), 130.), (None, 70.)] {
            pane.turns(talk(held), cx);
            pane.native.update(crate::render::draw_frame);
            for _ in 0..30 {
                frames_it_asks_for(&mut pane.native, 1);
                ends(&mut pane);
            }
            assert_eq!(ends(&mut pane), to);
        }
    }
}

#[gpui_kit::test]
fn a_list_as_tall_as_its_rows_put_away_as_one_eases_ends_with_them_when_it_is_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let page = |is_away: bool, held: Option<f32>| {
        let look = div().w_full().flex_none();
        let mut look = match is_away {
            true => look.hidden(),
            false => look,
        };
        let list = list_over_a_foot(&["page", "box"], held);
        let page = container_with_style("page", look.style().clone(), [list]);
        container("root", [page])
    };
    let ends = |pane: &mut Pane| stands_on(pane, "foot", "row-0");
    for away in [0, 6, 40] {
        let mut pane = Pane::of(page(false, None), cx);
        for (is_away, frames) in [(false, 6), (true, away), (false, 0)] {
            pane.turns_as_a_frame_comes(page(is_away, Some(80.)));
            frames_it_asks_for(&mut pane.native, frames);
        }
        ends(&mut pane);
        for _ in 0..30 {
            frames_it_asks_for(&mut pane.native, 1);
            ends(&mut pane);
        }
        assert_eq!(ends(&mut pane), 150.);
    }
}

fn goes_with_a_row_that_waits(delay_ms: u32, cx: &mut gpui_kit::TestAppContext) {
    let talk = |held: Option<f32>| {
        let rows = [row_that_opens_after(delay_ms, held)]
            .into_iter()
            .chain(rows_of_thirty(0..1));
        let look = div().w_full().flex_none();
        let list = talk_of(rows.collect(), wire::ListSizingBehavior::Infer, look);
        let foot = still("foot", div().w_full().h(px(10.)));
        container("root", [list, foot])
    };
    let mut pane = Pane::of(talk(None), cx);
    let ends = |pane: &mut Pane| stands_on(pane, "foot", "row-0");
    assert_eq!(ends(&mut pane), 70.);
    for (held, from, to) in [(Some(120.), 70., 190.), (None, 190., 70.)] {
        pane.turns(talk(held), cx);
        pane.native.update(crate::render::draw_frame);
        assert_eq!(ends(&mut pane), from, "it starts from where it stood");
        let next = |_| {
            frames_it_asks_for(&mut pane.native, 1);
            ends(&mut pane)
        };
        let stood: Vec<f32> = (0..40).map(next).collect();
        let is_on_its_way = |at: &&f32| (80.0..180.).contains(*at);
        let on_its_way = stood.iter().filter(is_on_its_way).count();
        assert!(on_its_way > 10, "{stood:?}");
        assert_eq!(ends(&mut pane), to);
    }
}

#[gpui_kit::test]
fn a_node_changed_out_of_sight_has_its_height_when_it_comes_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |held: Option<f32>| {
        let motion = wire::Motion {
            height: Some(timing()),
            ..Default::default()
        };
        let held = held.map(|tall| still("held", div().w(px(80.)).h(px(tall)).bg(green())));
        let folds = moving("folds", div(), motion, held.into_iter().collect());
        let first = container("first", [folds, card()]);
        let rest = (1..30).map(|at| still(&format!("row-{at}"), div().h(px(60.))));
        let rows: Vec<wire::Node> = std::iter::once(first).chain(rest).collect();
        let look = div().w_full().h(px(200.));
        container(
            "root",
            [talk_of(rows, wire::ListSizingBehavior::Auto, look)],
        )
    };
    let mut pane = Pane::of(talk(Some(40.)), cx);
    assert_eq!(pane.card_at(), 40.);
    for (held, stands) in [(Some(120.), 120.), (None, 0.)] {
        show_row(&mut pane, 20, cx);
        pane.turns(talk(held), cx);
        frames(&mut pane.native, 2);
        show_row(&mut pane, 0, cx);
        assert_eq!(pane.card_at(), stands);
    }
}

#[gpui_kit::test]
fn a_node_filled_again_while_it_closes_opens_from_where_it_is(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(over_a_card(Some(120.), false), cx);
    pane.turns(over_a_card(None, false), cx);
    frames(&mut pane.native, 12);
    let on_its_way = pane.card_at();
    pane.turns(over_a_card(Some(120.), false), cx);
    let turned = pane.card_at();
    assert!((turned - on_its_way).abs() < 2., "{on_its_way} {turned}");
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 120.);
}

#[gpui_kit::test]
fn under_reduce_motion_a_height_is_its_contents_at_once(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(over_a_card(Some(40.), false), cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    pane.turns(over_a_card(Some(120.), false), cx);
    assert_eq!(pane.card_at(), 120.);
    pane.turns(over_a_card(None, false), cx);
    assert_eq!(pane.card_at(), 0.);
}

fn a_head_over_a_list(over: Option<f32>) -> wire::Node {
    a_head_that_follows(over, false)
}

pub(super) fn following(scroller: &str, distance: Option<f32>, from_pose: bool) -> wire::Motion {
    let pose = wire::Pose {
        style: Some(crate::render::test_style(div().h(px(20.)).style().clone())),
        ..Default::default()
    };
    wire::Motion {
        follows: Some(wire::Follows {
            pose,
            scroll: Some(wire::Scroll {
                of: Some(named_id(scroller)),
                distance,
                from_pose,
            }),
            voice: None,
            plays: None,
        }),
        ..Default::default()
    }
}

fn a_head_that_follows(distance: Option<f32>, from_pose: bool) -> wire::Node {
    let follows = following("rooms", distance, from_pose);
    let head = moving("head", div().w(px(80.)).h(px(60.)), follows, Vec::new());
    let rooms = still("all", div().w(px(80.)).h(px(400.)));
    let mut list = div().h(px(200.)).w(px(80.));
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let list = moving("rooms", list, Default::default(), vec![rooms]);
    container("root", [head, card(), list])
}

fn scroll_by(pane: &mut Pane, down: f32, cx: &mut gpui_kit::TestAppContext) {
    let window = pane.window;
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            let list = (tree.scrolls.values()).next().expect("the list scrolls");
            list.handle.set_offset(gpui_kit::point(px(0.), px(-down)));
            cx.notify();
        })
    })
    .unwrap();
}

fn show_row(pane: &mut Pane, row: usize, cx: &mut gpui_kit::TestAppContext) {
    let window = pane.window;
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            let list = (tree.variable_lists.values()).next().expect("a list");
            list.state.scroll_to(gpui_kit::ListOffset {
                item_ix: row,
                offset_in_item: px(0.),
            });
            cx.notify();
        })
    })
    .unwrap();
    frames(&mut pane.native, 2);
}

#[gpui_kit::test]
fn a_look_follows_the_scroller_it_names(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(a_head_over_a_list(Some(50.)), cx);
    assert_eq!(pane.card_at(), 60.);
    scroll_by(&mut pane, 25., cx);
    assert_eq!(pane.card_at(), 40., "half the way, half the look");
    scroll_by(&mut pane, 90., cx);
    assert_eq!(pane.card_at(), 20., "past the way, all of it");
    scroll_by(&mut pane, 0., cx);
    assert_eq!(pane.card_at(), 60.);
}

#[gpui_kit::test]
fn a_look_that_leaves_its_pose_has_it_at_the_top(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(a_head_that_follows(Some(50.), true), cx);
    assert_eq!(pane.card_at(), 20.);
    scroll_by(&mut pane, 25., cx);
    assert_eq!(pane.card_at(), 40.);
    scroll_by(&mut pane, 90., cx);
    assert_eq!(pane.card_at(), 60., "its own look is the one it comes to");
}

#[gpui_kit::test]
fn a_look_follows_a_scroller_that_another_owner_draws(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(a_head_over_a_list(Some(50.)), cx);
    let over_the_list = gpui_kit::point(px(20.), px(150.));
    (pane.native).simulate_mouse_move(over_the_list, None, Default::default());
    pane.native.simulate_event(gpui_kit::ScrollEvent {
        position: over_the_list,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-25.))),
        ..Default::default()
    });
    pane.native.update(crate::render::draw_frame);
    let (_, [_, y]) = super::motion::shown_card(&mut pane.native);
    assert_eq!(y, 40., "in the frame the list moved in");
}

#[gpui_kit::test]
fn a_row_follows_the_list_that_draws_it(cx: &mut gpui_kit::TestAppContext) {
    let follows = following("talk", Some(50.), false);
    let picture = moving("picture", div().w(px(80.)).h(px(60.)), follows, Vec::new());
    let first = container("first", [picture, card()]);
    let rest = (1..30).map(|at| still(&format!("row-{at}"), div().h(px(60.))));
    let rows: Vec<wire::Node> = std::iter::once(first).chain(rest).collect();
    let look = div().w_full().h(px(200.));
    let talk = talk_of(rows, wire::ListSizingBehavior::Auto, look);
    let mut pane = Pane::of(container("root", [talk]), cx);
    assert_eq!(pane.card_at(), 60.);
    let over_the_list = gpui_kit::point(px(20.), px(150.));
    (pane.native).simulate_mouse_move(over_the_list, None, Default::default());
    pane.native.simulate_event(gpui_kit::ScrollEvent {
        position: over_the_list,
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-25.))),
        ..Default::default()
    });
    frames(&mut pane.native, 2);
    assert_eq!(
        pane.card_at(),
        15.,
        "40 tall at half the way, and 25 gone by"
    );
}

#[gpui_kit::test]
fn a_look_that_names_no_way_follows_to_the_scrollers_end(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(a_head_over_a_list(None), cx);
    scroll_by(&mut pane, 100., cx);
    assert_eq!(pane.card_at(), 40.);
    scroll_by(&mut pane, 200., cx);
    assert_eq!(pane.card_at(), 20.);
}

/// What a node's own style says of where it stands was done when it was laid out: drawn leaving, it
/// stands there and is as large, and does it not again.
#[gpui_kit::test]
fn a_node_leaves_from_where_its_own_style_put_it(cx: &mut gpui_kit::TestAppContext) {
    let holds = |look: Option<gpui_kit::Div>| {
        let exit = wire::Exit {
            timing: timing(),
            ..Default::default()
        };
        let motion = wire::Motion {
            exit: Some(exit),
            ..Default::default()
        };
        let node = look.map(|look| moving("leaves", look.h(px(20.)).bg(red()), motion, Vec::new()));
        let mut page = div().relative().flex().flex_col().size_full();
        container_with_style("root", page.style().clone(), node)
    };
    let looks = [
        || div().absolute().left(px(50.)).top(px(30.)).w(px(40.)),
        || div().absolute().right(px(10.)).bottom_0().w(px(40.)),
        || {
            div()
                .relative()
                .left(px(15.))
                .ml(px(20.))
                .mt(px(5.))
                .w(px(40.))
        },
        || div().w(px(10.)).min_w(px(40.)),
        || div().w_full().max_w(px(40.)),
    ];
    for (nth, look) in looks.into_iter().enumerate() {
        let mut pane = Pane::of(holds(Some(look())), cx);
        let stood = pane.card_at_both();
        pane.turns(holds(None), cx);
        assert_eq!(pane.card_at_both(), stood, "look {nth}");
    }
}

#[gpui_kit::test]
fn a_node_that_leaves_as_dust_is_gone_once_its_dots_are(cx: &mut gpui_kit::TestAppContext) {
    let motion = wire::Motion {
        exit: Some(wire::Exit {
            timing: timing(),
            dust: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let words = vec![text("words", "this was posted by mistake")];
    let said = moving("said", div().w(px(200.)).h(px(20.)), motion, words);
    let mut pane = Pane::of(container("root", [said]), cx);
    let at_rest = pane.quads();
    pane.turns(container("root", []), cx);
    frames(&mut pane.native, 12);
    assert!(pane.quads() > at_rest + 50, "dots rise as the wipe passes");
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(pane.quads(), at_rest);
}

#[gpui_kit::test]
fn dust_rises_past_the_place_that_closes_behind_it_and_goes_where_that_goes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let page = |above: f32, held: wire::Node| {
        let closes = wire::Motion {
            height: Some(wire::Timing {
                delay_ms: 1000,
                ..timing()
            }),
            ..Default::default()
        };
        let place = moving("place", div().w(px(200.)), closes, vec![held]);
        container("root", [still("above", div().h(px(above))), place])
    };
    let motion = wire::Motion {
        exit: Some(wire::Exit {
            timing: timing(),
            dust: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let words = vec![text("words", "this was posted by mistake")];
    let said = moving("said", div().w(px(200.)).h(px(20.)), motion, words);
    let mut pane = Pane::of(page(100., said), cx);
    assert_eq!(pane.dots_over(100.), 0);
    pane.turns(page(100., container("gone", [])), cx);
    frames(&mut pane.native, 18);
    let risen = pane.dots_over(100.);
    assert!(risen > 20, "{risen} rose past it");
    pane.turns(page(200., container("gone", [])), cx);
    assert_eq!(pane.dots_over(200.), risen);
    assert_eq!(pane.dots_over(120.), 0, "none stays where it was");
}

#[gpui_kit::test]
fn dust_is_for_what_leaves_its_holder_and_not_for_what_leaves_with_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let motion = wire::Motion {
        exit: Some(wire::Exit {
            timing: timing(),
            dust: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let words = vec![text("words", "scrolled out of the list")];
    let said = moving("said", div().w(px(200.)).h(px(20.)), motion, words);
    let mut pane = Pane::of(container("root", [container("place", [said])]), cx);
    let at_rest = pane.quads();
    pane.turns(container("root", []), cx);
    frames(&mut pane.native, 12);
    assert_eq!(pane.quads(), at_rest);
}

fn pressable(
    id: &str,
    look: gpui_kit::Div,
    click: Option<u32>,
    held: Vec<wire::Node>,
) -> wire::Node {
    let motion = wire::Motion {
        press: Some(wire::Press {
            ripple: Some(wire::Ripple {
                style: Some(crate::render::test_style(div().bg(green()).style().clone())),
                timing: timing(),
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    clicked(moving(id, look, motion, held), click)
}

fn clicked(mut node: wire::Node, click: Option<u32>) -> wire::Node {
    if let wire::Node::Container(node) = &mut node {
        node.interactivity.get_or_insert_default().on_click = click;
    }
    node
}

fn a_row(click: Option<u32>, held: Vec<wire::Node>) -> wire::Node {
    let look = div().flex().justify_end().w(px(200.)).h(px(40.));
    container("root", [pressable("row", look, click, held)])
}

fn press_at(pane: &mut Pane, x: f32) {
    let at = gpui_kit::point(px(x), px(20.));
    (pane.native).simulate_mouse_down(at, gpui_kit::MouseButton::Left, Default::default());
    frames(&mut pane.native, 2);
}

fn spreading(pane: &Pane, cx: &mut gpui_kit::TestAppContext) -> Vec<f32> {
    cx.update(|cx| {
        let owners = pane.window.read(cx).unwrap().holds();
        let ripples = (owners.iter()).flat_map(|owned| owned.borrow().played.ripples.spreading());
        ripples.map(|from| f32::from(from.x)).collect()
    })
}

#[gpui_kit::test]
fn a_press_spreads_from_where_it_was_made_and_goes(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(a_row(None, Vec::new()), cx);
    press_at(&mut pane, 20.);
    let nowhere: [f32; 0] = [];
    assert_eq!(
        spreading(&pane, cx),
        nowhere,
        "nothing answers a press here"
    );
    pane.turns(a_row(Some(1), Vec::new()), cx);
    press_at(&mut pane, 20.);
    assert_eq!(spreading(&pane, cx), [20.]);
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(spreading(&pane, cx), nowhere);
}

#[gpui_kit::test]
fn a_press_on_a_button_in_a_row_spreads_on_the_button_alone(cx: &mut gpui_kit::TestAppContext) {
    let button = pressable("button", div().w(px(60.)).h(px(40.)), Some(2), Vec::new());
    let mut pane = Pane::of(a_row(Some(1), vec![button]), cx);
    press_at(&mut pane, 150.);
    assert_eq!(spreading(&pane, cx), [10.]);
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    press_at(&mut pane, 20.);
    assert_eq!(spreading(&pane, cx), [20.]);
}

fn leaves_the_row_alone(mut pane: Pane, cx: &mut gpui_kit::TestAppContext) {
    frames(&mut pane.native, 2);
    press_at(&mut pane, 142.);
    let nowhere: [f32; 0] = [];
    assert_eq!(spreading(&pane, cx), nowhere, "what was pressed has it");
    press_at(&mut pane, 20.);
    assert_eq!(spreading(&pane, cx), [20.], "beside it the row answers");
}

#[gpui_kit::test]
fn a_press_on_a_button_with_no_ripple_leaves_its_row_alone(cx: &mut gpui_kit::TestAppContext) {
    let button = still("button", div().w(px(60.)).h(px(40.)));
    let button = clicked(button, Some(2));
    leaves_the_row_alone(Pane::of(a_row(Some(1), vec![button]), cx), cx);
}

#[gpui_kit::test]
fn a_press_on_a_link_leaves_its_row_alone(cx: &mut gpui_kit::TestAppContext) {
    let mut look = div().w(px(60.)).h(px(40.)).line_height(px(40.));
    let link = wire::Node::RichText {
        id: Some(named_id("link")),
        style: crate::render::test_style(look.style().clone()),
        text: "Open link".into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: std::iter::once(0..9).collect(),
        on_click: Some(2),
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    };
    leaves_the_row_alone(Pane::of(a_row(Some(1), vec![link]), cx), cx);
}

#[gpui_kit::test]
fn a_press_on_an_embedded_view_leaves_the_row_around_it_alone(cx: &mut gpui_kit::TestAppContext) {
    let mut look = div().w(px(60.)).h(px(40.));
    let frame = wire::Node::Embed {
        id: named_id("frame"),
        link: "test:row-frame".into(),
        style: crate::render::test_style(look.style().clone()),
        shares_layer: false,
        given: Vec::new(),
        on_ask: None,
        on_stopped: None,
        flows: false,
        body: false,
        retired_lend: false,
        fits: false,
    };
    let pane = Pane::of(a_row(Some(1), vec![frame]), cx);
    let network = crate::runtime::Network::new();
    let seat = cx.new(|cx| crate::runtime::Seat::on(network, "row-frame", 1 << 41, cx));
    let seated = crate::runtime::Framed::Seated(seat);
    let path = ["root", "row", "frame"].map(named_id).to_vec();
    let window = pane.window;
    cx.update(|cx| {
        window.update(cx, |tree, _, cx| {
            tree.set_frames(HashMap::from([(path, seated)]), cx)
        })
    })
    .unwrap();
    leaves_the_row_alone(pane, cx);
}

#[gpui_kit::test]
fn a_row_that_comes_back_does_not_spread_the_press_it_left_with(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(a_row(Some(1), Vec::new()), cx);
    press_at(&mut pane, 20.);
    assert_eq!(spreading(&pane, cx), [20.]);
    pane.turns(container("root", [card()]), cx);
    frames(&mut pane.native, 2);
    pane.turns(a_row(Some(1), Vec::new()), cx);
    frames(&mut pane.native, 2);
    let nowhere: [f32; 0] = [];
    assert_eq!(spreading(&pane, cx), nowhere);
}

fn row_that_opens(held: Option<f32>) -> wire::Node {
    row_that_opens_after(0, held)
}

fn row_that_opens_after(delay_ms: u32, held: Option<f32>) -> wire::Node {
    container("opens", [card(), folds_after(delay_ms, held)])
}

fn folds_after(delay_ms: u32, held: Option<f32>) -> wire::Node {
    let height = wire::Timing {
        delay_ms,
        ..timing()
    };
    let motion = wire::Motion {
        height: Some(height),
        ..Default::default()
    };
    let held = held.map(|tall| still("held", div().w(px(80.)).h(px(tall)).bg(green())));
    moving("folds", div(), motion, held.into_iter().collect())
}

fn rows_of_thirty(named: std::ops::Range<usize>) -> impl Iterator<Item = wire::Node> {
    named.map(|at| still(&format!("row-{at}"), div().h(px(30.))))
}

type Fit = (wire::ListSizingBehavior, gpui_kit::Div);

fn stands(tall: f32) -> Fit {
    let look = div().w_full().h(px(tall));
    (wire::ListSizingBehavior::Auto, look)
}

fn stands_at_most(tall: f32) -> Fit {
    let look = div().w_full().max_h(px(tall));
    (wire::ListSizingBehavior::Infer, look)
}

fn resting_at_its_end(
    rows: Vec<wire::Node>,
    (sizing, look): Fit,
    sent_at: u64,
    told: Vec<wire::ListCommand>,
) -> wire::Node {
    let mut list = talk_of(rows, sizing, look);
    if let wire::Node::List {
        alignment,
        following_tail,
        revision,
        commands,
        ..
    } = &mut list
    {
        *alignment = wire::ListAlignment::Bottom;
        *following_tail = true;
        *revision = sent_at;
        *commands = told;
    }
    container("root", [list])
}

fn follows_its_tail(pane: &mut Pane) -> bool {
    pane.window
        .read_with(&pane.native, |tree, _| {
            let list = tree.variable_lists.values().next().expect("the list");
            list.state.is_following_tail()
        })
        .unwrap()
}

#[gpui_kit::test]
fn what_opens_in_a_list_paused_at_its_end_stands_still_and_grows_down(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |held: Option<f32>, sent_at: u64, told: Vec<wire::ListCommand>| {
        let rows = rows_of_thirty(0..6)
            .chain([row_that_opens(held)])
            .chain(rows_of_thirty(6..9));
        resting_at_its_end(rows.collect(), stands(200.), sent_at, told)
    };
    let mut pane = Pane::of(talk(None, 0, Vec::new()), cx);
    assert_eq!(pane.card_at(), 70.);
    assert!(follows_its_tail(&mut pane));

    let pause = vec![wire::ListCommand::PauseFollowingTail];
    pane.turns(talk(Some(50.), 1, pause.clone()), cx);
    for _ in 0..20 {
        frames(&mut pane.native, 1);
        assert_eq!(pane.card_at(), 70., "it stands where it was pressed");
    }
    later(&mut pane.native);
    assert_eq!(pane.card_at(), 70.);
    assert!(
        !follows_its_tail(&mut pane),
        "what stood under it is under the view"
    );

    pane.turns(talk(None, 1, pause.clone()), cx);
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 70.);
    assert!(
        follows_its_tail(&mut pane),
        "shut, it is at its end and follows it again"
    );

    pane.turns(talk(Some(50.), 1, pause), cx);
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(
        pane.card_at(),
        20.,
        "not told to pause again, it keeps its end"
    );
}

#[gpui_kit::test]
fn a_short_list_paused_at_its_end_fills_its_view_and_no_more(cx: &mut gpui_kit::TestAppContext) {
    let talk = |held: Option<f32>, sent_at: u64, told: Vec<wire::ListCommand>| {
        let rows = [row_that_opens(held)]
            .into_iter()
            .chain(rows_of_thirty(0..3));
        resting_at_its_end(rows.collect(), stands(200.), sent_at, told)
    };
    let mut pane = Pane::of(talk(None, 0, Vec::new()), cx);
    assert_eq!(pane.card_at(), 70.);
    let pause = vec![wire::ListCommand::PauseFollowingTail];
    pane.turns(talk(Some(100.), 1, pause), cx);
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 0.);
}

#[gpui_kit::test]
fn a_list_as_tall_as_its_rows_paused_at_its_end_grows_down_past_its_cap(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |held: Option<f32>, sent_at: u64, told: Vec<wire::ListCommand>| {
        let rows = [row_that_opens(held)]
            .into_iter()
            .chain(rows_of_thirty(0..3));
        resting_at_its_end(rows.collect(), stands_at_most(200.), sent_at, told)
    };
    let mut pane = Pane::of(talk(None, 0, Vec::new()), cx);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 0.);
    let pause = vec![wire::ListCommand::PauseFollowingTail];
    pane.turns(talk(Some(100.), 1, pause), cx);
    for _ in 0..20 {
        frames(&mut pane.native, 1);
        assert_eq!(pane.card_at(), 0., "its title never leaves by the top");
    }
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 0.);
    assert!(!follows_its_tail(&mut pane), "the last row is past the cap");
}

#[gpui_kit::test]
fn a_short_list_paused_at_its_end_keeps_it_as_its_view_gets_shorter(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |(held, count): (Option<f32>, usize),
                tall: f32,
                sent_at: u64,
                told: Vec<wire::ListCommand>| {
        let rows = [row_that_opens(held)]
            .into_iter()
            .chain(rows_of_thirty(0..count));
        resting_at_its_end(rows.collect(), stands(tall), sent_at, told)
    };
    let mut pane = Pane::of(talk((None, 3), 200., 0, Vec::new()), cx);
    let pause = vec![wire::ListCommand::PauseFollowingTail];
    pane.turns(talk((Some(40.), 3), 200., 1, pause.clone()), cx);
    later(&mut pane.native);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 30.);

    pane.turns(talk((Some(40.), 3), 165., 1, pause), cx);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), -5., "the last row is in sight");
    assert!(follows_its_tail(&mut pane));

    let comes = wire::ListCommand::Splice {
        start: 4,
        end: 4,
        count: 1,
    };
    pane.turns(talk((Some(40.), 4), 165., 2, vec![comes]), cx);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), -35., "and so is the one that came");
}

#[gpui_kit::test]
fn a_list_paused_with_what_makes_its_view_shorter_stays_on_what_was_read(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |tall: f32, sent_at: u64, told: Vec<wire::ListCommand>| {
        let rows = (rows_of_thirty(0..5))
            .chain([row_that_opens(None)])
            .chain(rows_of_thirty(5..9));
        resting_at_its_end(rows.collect(), stands(tall), sent_at, told)
    };
    let mut pane = Pane::of(talk(200., 0, Vec::new()), cx);
    assert_eq!(pane.card_at(), 40.);
    let pause = vec![wire::ListCommand::PauseFollowingTail];
    pane.turns(talk(150., 1, pause), cx);
    assert_eq!(pane.card_at(), 40., "as the field comes");
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 40., "and after it");
    assert!(!follows_its_tail(&mut pane));
}

#[gpui_kit::test]
fn a_list_paused_at_its_end_goes_on_to_a_row_that_comes(cx: &mut gpui_kit::TestAppContext) {
    let talk = |count: usize, sent_at: u64, told: Vec<wire::ListCommand>| {
        let rows = rows_of_thirty(0..count).chain([row_that_opens(None)]);
        resting_at_its_end(rows.collect(), stands(200.), sent_at, told)
    };
    let mut pane = Pane::of(talk(9, 0, Vec::new()), cx);
    assert_eq!(pane.card_at(), 160.);
    let pause = vec![wire::ListCommand::PauseFollowingTail];
    pane.turns(talk(9, 1, pause), cx);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 160.);
    assert!(follows_its_tail(&mut pane), "nothing in it grew");
    let comes = wire::ListCommand::Splice {
        start: 10,
        end: 10,
        count: 1,
    };
    let wire::Node::Container(mut root) = talk(9, 2, vec![comes]) else {
        unreachable!("a container")
    };
    if let wire::Node::List {
        children,
        item_count,
        ..
    } = &mut root.children[0]
    {
        children.extend(rows_of_thirty(9..10));
        *item_count += 1;
    }
    pane.turns(wire::Node::Container(root), cx);
    frames(&mut pane.native, 2);
    assert_eq!(pane.card_at(), 130., "the row that came is in sight");
}
