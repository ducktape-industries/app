//! What draws of a pane as it is given another width: only what goes by that width. What moves in it
//! next sets out from where it stood, though nothing drew it since.
use super::motion::{Held, drawn_card, frames, goes, later, shown_card, slides};
use super::moves::{moving, over_a_card, over_a_card_in};
use super::redraw::{owners_drawn_since, renders};
use super::*;
use gpui_kit::VisualTestContext;

/// A tree in a pane 300 pixels wide.
struct Pane {
    held: Entity<Held>,
    tree: Entity<ViewTree>,
    native: VisualTestContext,
}

impl Pane {
    fn of(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(400.)), |_, cx| Held {
            tree: cx.new(|_| ViewTree::new(root)),
            left: 0.,
            right: 0.,
        });
        let held = window.root(cx).unwrap();
        let tree = held.read_with(cx, |held, _| held.tree.clone());
        let mut native = VisualTestContext::from_window(window.into(), cx);
        frames(&mut native, 2);
        Self { held, tree, native }
    }

    /// The owners it draws once it is this wide.
    fn drawn_at(&mut self, wide: f32) -> Vec<String> {
        let before = renders(&self.tree, &self.native);
        self.held.update(&mut self.native, |held, cx| {
            held.right = 300. - wide;
            cx.notify();
        });
        self.native.run_until_parked();
        owners_drawn_since(&before, &self.tree, &self.native)
    }

    fn turns(&mut self, root: wire::Node) {
        self.tree
            .update(&mut self.native, |tree, cx| tree.replace(root, &[], cx));
        self.native.run_until_parked();
    }

    fn card_is_at(&mut self) -> [f32; 2] {
        shown_card(&mut self.native).1
    }
}

fn card(motion: wire::Motion) -> wire::Node {
    let look = div().w(px(40.)).h(px(40.)).bg(gpui_kit::red());
    moving("card", look, motion, Vec::new())
}

fn over(tall: f32, card: wire::Node) -> wire::Node {
    let over = div().h(px(tall)).style().clone();
    container("root", [container_with_style("over", over, []), card])
}

/// A block of a page as Pages draws one: its words, and in it a block that stands in a place that can
/// slide, in a box as tall as what it holds.
fn block(at: usize) -> wire::Node {
    let held = moving(
        &format!("place-{at}"),
        div().pt(px(4.)),
        wire::Motion::default(),
        vec![text(&format!("within-{at}"), "words in it")],
    );
    let as_tall = wire::Motion {
        height: Some(wire::Timing::default()),
        ..Default::default()
    };
    let inside = moving(&format!("inside-{at}"), div(), as_tall, vec![held]);
    let words = text(&format!("words-{at}"), "some words");
    let style = div().w_full().flex_none().style().clone();
    container_with_style(&format!("block-{at}"), style, [words, inside])
}

#[gpui_kit::test]
fn a_page_as_wide_as_its_pane_is_dragged_draws_no_block_of_it(cx: &mut gpui_kit::TestAppContext) {
    let mut scroller = div().size_full().flex().flex_col();
    scroller.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let page = container_with_style("page", scroller.style().clone(), (0..6).map(block));
    let mut pane = Pane::of(page, cx);
    let owners = renders(&pane.tree, &pane.native);
    assert!(
        owners.keys().any(|owner| owner.contains("block-5")),
        "{owners:?}"
    );
    for wide in [290., 283., 210., 211., 300.] {
        let drawn = pane.drawn_at(wide);
        let blocks: Vec<_> = (drawn.iter()).filter(|owner| *owner != "page").collect();
        assert!(blocks.is_empty(), "{wide}: {drawn:?}");
        let unlike = (pane.native).update(|window, cx| window.unlike_drawn_whole(cx));
        assert_eq!(unlike, Vec::<String>::new(), "{wide}");
    }
}

#[gpui_kit::test]
fn what_is_told_to_slide_does_from_where_it_stood_whatever_width_it_was_drawn_at(
    cx: &mut gpui_kit::TestAppContext,
) {
    let slides = wire::Motion {
        moves: slides(None),
        ..Default::default()
    };
    let still = wire::Motion::default();
    for before in [still, slides.clone()] {
        let mut pane = Pane::of(over(0., card(before.clone())), cx);
        let began = pane.card_is_at();
        pane.drawn_at(250.);
        assert_eq!(pane.card_is_at(), began);
        pane.turns(over(100., card(slides.clone())));
        assert_eq!(pane.card_is_at(), began, "it jumped, from {before:?}");
        frames(&mut pane.native, 40);
        assert_eq!(pane.card_is_at(), [began[0], began[1] + 100.]);
    }
}

/// Two rows. The one at `held` has the card, which goes from place to place by its name.
fn rows(held: usize) -> wire::Node {
    let row = |at: usize| {
        let named = wire::Motion {
            moves: Some(goes(Some("face"))),
            ..Default::default()
        };
        let look = div().w_full().h(px(60.)).flex_none().style().clone();
        let card = (at == held).then(|| card(named));
        container_with_style(&format!("row-{at}"), look, card)
    };
    container("rows", (0..2).map(row))
}

#[gpui_kit::test]
fn a_name_goes_to_another_place_in_a_pane_that_is_as_wide_as_it_was_then(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut pane = Pane::of(rows(0), cx);
    let began = pane.card_is_at();
    pane.drawn_at(250.);
    pane.turns(rows(1));
    assert_eq!(pane.card_is_at(), began, "it jumped");
    frames(&mut pane.native, 40);
    assert_eq!(pane.card_is_at(), [began[0], began[1] + 60.]);
}

#[gpui_kit::test]
fn a_name_goes_to_another_place_in_a_sheet_that_is_as_wide_as_it_was_then(
    cx: &mut gpui_kit::TestAppContext,
) {
    for detents in [Vec::new(), vec![0.5]] {
        let sheet = |held: usize| {
            let sheet = wire::Node::Sheet {
                id: named_id("sheet"),
                label: Some("Rows".into()),
                style: crate::render::plain_style(),
                detents: detents.clone(),
                on_dismiss: None,
                docks_below: None,
                child: Box::new(rows(held)),
            };
            let page = container("page", [sheet]);
            sized("root", page, Some(fill()), Some(fill()))
        };
        let mut pane = Pane::of(sheet(0), cx);
        let drawn = pane.drawn_at(250.);
        let is_a_row = |owner: &String| owner.starts_with("row-");
        assert!(!drawn.iter().any(is_a_row), "{detents:?}: {drawn:?}");
        let began = pane.card_is_at();
        pane.turns(sheet(1));
        assert_eq!(pane.card_is_at(), began, "it jumped, {detents:?}");
        frames(&mut pane.native, 40);
        assert_eq!(pane.card_is_at(), [began[0], began[1] + 60.]);
    }
}

#[gpui_kit::test]
fn a_height_eases_from_the_one_it_had_in_a_pane_that_was_wider(cx: &mut gpui_kit::TestAppContext) {
    let at_once = over_a_card_in(Some(40.), false, wire::Timing::default());
    let mut pane = Pane::of(at_once, cx);
    pane.drawn_at(250.);
    pane.turns(over_a_card(Some(120.), false));
    let (_, [_, at]) = drawn_card(&mut pane.native);
    assert_eq!(at, 40., "it jumped");
    frames(&mut pane.native, 12);
    let (_, [_, at]) = drawn_card(&mut pane.native);
    assert!((60. ..110.).contains(&at), "{at}");
    later(&mut pane.native);
    assert_eq!(drawn_card(&mut pane.native).1[1], 120.);
}
