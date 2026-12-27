//! What a person opens in place comes into sight, and moves nothing else. The control is 40 tall and
//! red, what it opens is green, and each frame is one the window asked for.
use super::keys::acts;
use super::motion::near;
use super::moves::{frames_it_asks_for, moving, talk_of, timing};
use super::*;
use gpui_kit::Role;

const IN_FRAMES: usize = 40;

fn red() -> gpui_kit::Hsla {
    gpui_kit::rgb(0xff0000).into()
}

fn green() -> gpui_kit::Hsla {
    gpui_kit::rgb(0x00ff00).into()
}

fn boxed(key: &str, tall: f32) -> wire::Node {
    let mut look = div().w_full().h(px(tall)).flex_none();
    container_with_style(key, look.style().clone(), [])
}

fn control(is_open: Option<bool>) -> wire::Node {
    let mut node = button("control", "Open");
    if let wire::Node::Container(view_wire::ContainerNode {
        style,
        interactivity,
        ..
    }) = &mut node
    {
        let mut look = div().w(px(40.)).h(px(40.)).flex_none().bg(red());
        *style = crate::render::test_style(look.style().clone());
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_click = Some(7);
        interactivity.aria.expanded = is_open;
    }
    node
}

fn body(key: &str, tall: f32) -> wire::Node {
    let mut look = div().w(px(80.)).h(px(tall)).flex_none().bg(green());
    container_with_style(key, look.style().clone(), [])
}

/// A height that comes to rest slowly, by less than a pixel a frame.
fn folds() -> wire::Motion {
    let curve = wire::Curve {
        bezier: Some([0.2, 0., 0., 1.]),
        ..Default::default()
    };
    wire::Motion {
        height: Some(wire::Timing { curve, ..timing() }),
        ..Default::default()
    }
}

/// The control over what it opened, whose height eases.
fn entry(opened: Option<f32>) -> wire::Node {
    let held = opened.map(|tall| body("body", tall));
    let held = moving("folds", div(), folds(), held.into_iter().collect());
    let children = [control(Some(opened.is_some())), held];
    container_with_style("entry", div().flex_none().style().clone(), children)
}

fn page(children: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    let mut look = div().size_full().flex().flex_col();
    look.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    container_with_style("page", look.style().clone(), children)
}

fn rows(named: std::ops::Range<usize>) -> impl Iterator<Item = wire::Node> {
    named.map(|at| boxed(&format!("row-{at}"), 30.))
}

/// A list 200 tall, which ends at its own foot.
fn list(rows: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    list_as_tall_as(200., rows)
}

fn list_as_tall_as(tall: f32, rows: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    let look = div().w_full().h(px(tall));
    talk_of(
        rows.into_iter().collect(),
        wire::ListSizingBehavior::Auto,
        look,
    )
}

fn as_root(list: wire::Node) -> wire::Node {
    container("root", [list])
}

fn following_its_end(mut list: wire::Node) -> wire::Node {
    if let wire::Node::List {
        alignment,
        following_tail,
        ..
    } = &mut list
    {
        *alignment = wire::ListAlignment::Bottom;
        *following_tail = true;
    }
    list
}

fn told(mut list: wire::Node, command: wire::ListCommand) -> wire::Node {
    if let wire::Node::List {
        revision, commands, ..
    } = &mut list
    {
        *revision += 1;
        *commands = vec![command];
    }
    list
}

struct Pane {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
}

impl Pane {
    fn of(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(400.)), |_, _| {
            ViewTree::new(root).with_keys_grant(true)
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.activate_window());
        native.update(crate::render::draw_frame);
        frames_it_asks_for(&mut native, 3);
        Self { tree, native }
    }

    /// The top and the foot of what is drawn in `colour`, also where a scroller cuts it.
    fn drawn(&mut self, colour: gpui_kit::Hsla) -> Option<[f32; 2]> {
        drawn(&mut self.native, colour)
    }

    #[track_caller]
    fn control_at(&mut self) -> f32 {
        let [top, _] = self.drawn(red()).expect("the control is in sight");
        top
    }

    fn presses(&mut self) {
        let middle = self.control_at() + 20.;
        let at = point(px(20.), px(middle));
        self.native.simulate_click(at, gpui_kit::Modifiers::none());
    }

    fn enters(&mut self) {
        self.native.simulate_keystrokes("enter");
        let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
        self.native
            .simulate_event(gpui_kit::KeyUpEvent { keystroke });
    }

    fn scrolls_by(&mut self, down: f32) {
        self.native.simulate_event(gpui_kit::ScrollEvent {
            position: point(px(5.), px(5.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-down))),
            ..Default::default()
        });
    }

    fn turns(&mut self, root: wire::Node) {
        self.tree
            .update(&mut self.native, |tree, cx| tree.replace(root, &[], cx));
        self.native.run_until_parked();
        self.native.update(crate::render::draw_frame);
    }

    /// Where the control stands in each frame until everything rests.
    #[track_caller]
    fn control_as_it_opens(&mut self) -> Vec<f32> {
        let mut stood = vec![self.control_at()];
        for _ in 0..IN_FRAMES {
            frames_it_asks_for(&mut self.native, 1);
            stood.push(self.control_at());
        }
        stood
    }

    /// The control goes back up to `at` by all that comes under it, `left` being how much more the
    /// scroller could go down.
    #[track_caller]
    fn comes_back_to(&mut self, at: f32, left: impl Fn(&ViewTree) -> gpui_kit::Pixels) {
        let mut stood = Vec::new();
        for frame in 0..IN_FRAMES {
            let stands = self.control_at();
            let left = self.tree.read_with(&self.native, |tree, _| left(tree));
            let is_as_far = stands == at || left <= px(0.5);
            assert!(
                is_as_far,
                "frame {frame} leaves {left:?}: {stood:?} {stands}"
            );
            stood.push(stands);
            frames_it_asks_for(&mut self.native, 1);
        }
        goes_one_way_to(&stood, at);
    }

    fn follows_its_end(&mut self) -> bool {
        self.tree.read_with(&self.native, |tree, _| {
            let list = tree.variable_lists.values().next().expect("the list");
            list.state.is_following_tail()
        })
    }
}

fn drawn(native: &mut gpui_kit::VisualTestContext, colour: gpui_kit::Hsla) -> Option<[f32; 2]> {
    native.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads().into_iter();
        let of_it = quads.filter(|quad| near(quad.background.as_solid(), colour));
        let places =
            of_it.map(|quad| [quad.bounds.top().0 / scale, quad.bounds.bottom().0 / scale]);
        places.reduce(|[top, foot], [above, below]| [top.min(above), foot.max(below)])
    })
}

#[track_caller]
fn goes_one_way_to(stood: &[f32], rests: f32) {
    let turns_back = stood.windows(2).any(|two| two[1] > two[0]);
    assert!(!turns_back, "it goes up alone: {stood:?}");
    assert_eq!(stood.last(), Some(&rests), "{stood:?}");
}

#[track_caller]
fn stays_at(stood: &[f32], at: f32) {
    assert!(stood.iter().all(|it| *it == at), "{stood:?}");
}

/// Nine rows of 40 over the entry, which ends where the page does.
fn page_ending_in(entry: wire::Node) -> wire::Node {
    page([boxed("above", 360.), entry])
}

#[gpui_kit::test]
fn the_last_entry_of_a_page_opens_into_sight(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(page_ending_in(entry(None)), cx);
    assert_eq!(pane.control_at(), 360.);
    pane.presses();
    pane.turns(page_ending_in(entry(Some(120.))));
    goes_one_way_to(&pane.control_as_it_opens(), 240.);
    assert_eq!(pane.drawn(green()), Some([280., 400.]));
}

#[gpui_kit::test]
fn an_entry_taller_than_the_page_opens_from_its_head(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(page_ending_in(entry(None)), cx);
    pane.presses();
    pane.turns(page_ending_in(entry(Some(900.))));
    goes_one_way_to(&pane.control_as_it_opens(), 0.);
}

#[gpui_kit::test]
fn an_entry_pressed_in_the_upper_half_stays_under_the_press(cx: &mut gpui_kit::TestAppContext) {
    let entries = |opened| page([boxed("above", 120.), entry(opened), boxed("below", 600.)]);
    let mut pane = Pane::of(entries(None), cx);
    pane.presses();
    pane.turns(entries(Some(900.)));
    stays_at(&pane.control_as_it_opens(), 120.);
}

#[gpui_kit::test]
fn an_entry_a_key_opens_comes_into_sight(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(page_ending_in(entry(None)), cx);
    let target = ["page", "entry", "control"].map(named_id).to_vec();
    pane.native.update(|window, cx| {
        pane.tree.update(cx, |tree, cx| {
            let command = wire::WidgetCommand::Focus { target };
            tree.execute_widget_command(command, window, cx).unwrap();
        });
    });
    frames_it_asks_for(&mut pane.native, 2);
    pane.enters();
    pane.turns(page_ending_in(entry(Some(120.))));
    goes_one_way_to(&pane.control_as_it_opens(), 240.);
}

#[gpui_kit::test]
fn what_takes_the_place_of_what_loads_is_followed_too(cx: &mut gpui_kit::TestAppContext) {
    let opened = |held: Vec<wire::Node>| {
        let head = control(Some(!held.is_empty()));
        page_ending_in(container_with_style(
            "entry",
            div().flex_none().style().clone(),
            [head].into_iter().chain(held),
        ))
    };
    let mut pane = Pane::of(opened(Vec::new()), cx);
    pane.presses();
    pane.turns(opened(vec![body("loads", 20.)]));
    goes_one_way_to(&pane.control_as_it_opens(), 340.);
    pane.turns(opened(vec![body("first", 60.), body("second", 60.)]));
    goes_one_way_to(&pane.control_as_it_opens(), 240.);
}

#[gpui_kit::test]
fn what_opens_beside_its_control_moves_nothing(cx: &mut gpui_kit::TestAppContext) {
    let beside = |opened: Option<f32>| {
        let mut look = div().flex().flex_row().items_start().flex_none();
        let held = opened.map(|tall| body("body", tall));
        page_ending_in(container_with_style(
            "entry",
            look.style().clone(),
            [control(Some(opened.is_some()))].into_iter().chain(held),
        ))
    };
    let mut pane = Pane::of(beside(None), cx);
    pane.presses();
    pane.turns(beside(Some(120.)));
    stays_at(&pane.control_as_it_opens(), 360.);
}

#[gpui_kit::test]
fn what_nobody_opened_moves_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(page_ending_in(entry(None)), cx);
    pane.turns(page_ending_in(entry(Some(120.))));
    stays_at(&pane.control_as_it_opens(), 360.);
}

#[gpui_kit::test]
fn what_a_press_that_opens_nothing_brings_moves_nothing(cx: &mut gpui_kit::TestAppContext) {
    let tabs = |tall: f32| page([boxed("above", 360.), control(None), body("body", tall)]);
    let mut pane = Pane::of(tabs(10.), cx);
    pane.presses();
    pane.turns(tabs(300.));
    stays_at(&pane.control_as_it_opens(), 360.);
}

#[gpui_kit::test]
fn a_person_who_scrolls_is_not_taken_along(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(page_ending_in(entry(None)), cx);
    pane.presses();
    pane.turns(page_ending_in(entry(Some(300.))));
    frames_it_asks_for(&mut pane.native, 6);
    pane.scrolls_by(-1.);
    frames_it_asks_for(&mut pane.native, 1);
    let stands = pane.control_at();
    assert!(stands > 60., "it is on its way: {stands}");
    stays_at(&pane.control_as_it_opens(), stands);
}

#[gpui_kit::test]
fn a_page_at_its_end_keeps_it_down_to_the_head_of_what_opens(cx: &mut gpui_kit::TestAppContext) {
    let opened = |tall: Option<f32>| page([boxed("above", 960.), entry(tall)]);
    for (tall, rests) in [(120., 240.), (900., 0.)] {
        let mut pane = Pane::of(opened(None), cx);
        pane.tree.update(&mut pane.native, |tree, cx| {
            tree.reveal_around(&[named_id("page")], 0, crate::runtime::Reveal::End, cx);
        });
        frames_it_asks_for(&mut pane.native, 2);
        assert_eq!(pane.control_at(), 360.);
        pane.presses();
        pane.turns(opened(Some(tall)));
        goes_one_way_to(&pane.control_as_it_opens(), rests);
    }
}

fn a_talk(opened: Option<f32>) -> wire::Node {
    let entries = rows(0..9).chain([entry(opened)]);
    as_root(following_its_end(list(entries)))
}

#[gpui_kit::test]
fn a_list_at_its_end_keeps_it_as_its_last_entry_opens(cx: &mut gpui_kit::TestAppContext) {
    let mut pane = Pane::of(a_talk(None), cx);
    assert_eq!(pane.control_at(), 160.);
    pane.presses();
    pane.turns(a_talk(Some(50.)));
    goes_one_way_to(&pane.control_as_it_opens(), 110.);
    assert!(pane.follows_its_end());
}

#[gpui_kit::test]
fn a_list_at_its_end_never_takes_the_head_of_what_opens_out_of_sight(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut pane = Pane::of(a_talk(None), cx);
    pane.presses();
    pane.turns(a_talk(Some(700.)));
    goes_one_way_to(&pane.control_as_it_opens(), 0.);
    assert!(!pane.follows_its_end());
}

#[gpui_kit::test]
fn an_entry_pressed_in_the_upper_half_of_a_list_at_its_end_grows_down(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |opened| {
        let entries = rows(0..6).chain([entry(opened)]).chain(rows(6..10));
        as_root(following_its_end(list(entries)))
    };
    let mut pane = Pane::of(talk(None), cx);
    assert_eq!(pane.control_at(), 40.);
    pane.presses();
    pane.turns(talk(Some(300.)));
    stays_at(&pane.control_as_it_opens(), 40.);
}

#[gpui_kit::test]
fn an_entry_low_in_a_list_opens_into_sight(cx: &mut gpui_kit::TestAppContext) {
    let entries = |opened| as_root(list(rows(0..4).chain([entry(opened)]).chain(rows(4..9))));
    for (tall, rests) in [(100., 60.), (700., 0.)] {
        let mut pane = Pane::of(entries(None), cx);
        assert_eq!(pane.control_at(), 120.);
        pane.presses();
        pane.turns(entries(Some(tall)));
        goes_one_way_to(&pane.control_as_it_opens(), rests);
    }
}

fn a_folder(opened: usize) -> wire::Node {
    let head = control(Some(opened > 0));
    let entries = rows(0..4).chain([container("folder", [head])]);
    let entries = entries.chain(rows(100..100 + opened)).chain(rows(4..9));
    list(entries)
}

fn rows_come(count: usize) -> wire::ListCommand {
    wire::ListCommand::Splice {
        start: 5,
        end: 5,
        count,
    }
}

#[gpui_kit::test]
fn a_folder_low_in_a_list_opens_its_rows_into_sight(cx: &mut gpui_kit::TestAppContext) {
    for (count, rests) in [(3, 70.), (30, 0.)] {
        let mut pane = Pane::of(as_root(a_folder(0)), cx);
        assert_eq!(pane.control_at(), 120.);
        pane.presses();
        pane.turns(as_root(told(a_folder(count), rows_come(count))));
        stays_at(&pane.control_as_it_opens(), rests);
    }
}

#[gpui_kit::test]
fn a_folder_opened_in_a_list_at_its_end_keeps_its_head_in_sight(cx: &mut gpui_kit::TestAppContext) {
    let entries = |opened: usize| {
        let folder = container("folder", [control(Some(opened > 0))]);
        let entries = rows(0..5).chain([folder]).chain(rows(100..100 + opened));
        following_its_end(list(entries))
    };
    for (count, rests) in [(2, 100.), (30, 0.)] {
        let mut pane = Pane::of(as_root(entries(0)), cx);
        assert_eq!(pane.control_at(), 160.);
        pane.presses();
        let comes = wire::ListCommand::Splice {
            start: 6,
            end: 6,
            count,
        };
        pane.turns(as_root(told(entries(count), comes)));
        stays_at(&pane.control_as_it_opens(), rests);
    }
}

#[gpui_kit::test]
fn an_entry_of_a_list_as_tall_as_its_rows_goes_with_the_page_it_stands_in(
    cx: &mut gpui_kit::TestAppContext,
) {
    let entries = |opened| {
        let mut list = talk_of(
            vec![entry(opened)],
            wire::ListSizingBehavior::Infer,
            div().w_full().flex_none(),
        );
        if let wire::Node::List { path, .. } = &mut list {
            *path = ["page", "talk"].map(named_id).to_vec();
        }
        page([boxed("above", 360.), list])
    };
    let mut pane = Pane::of(entries(None), cx);
    assert_eq!(pane.control_at(), 360.);
    pane.presses();
    pane.turns(entries(Some(120.)));
    goes_one_way_to(&pane.control_as_it_opens(), 240.);
}

#[gpui_kit::test]
fn an_entry_low_in_a_flowing_frame_opens_into_sight(cx: &mut gpui_kit::TestAppContext) {
    let talk = |opened| {
        let mut look = div().w_full().flex().flex_col();
        let children = [boxed("above", 100.), entry(opened)];
        container_with_style("talk", look.style().clone(), children)
    };
    let field_reveal::Talking {
        mut native,
        page,
        talk: tree,
        ..
    } = field_reveal::Talking::of(talk(None), cx);
    assert_eq!(drawn(&mut native, red()), Some([400., 440.]));
    native.simulate_click(point(px(20.), px(420.)), gpui_kit::Modifiers::none());
    tree.update(&mut native, |tree, cx| {
        tree.replace(talk(Some(200.)), &[], cx)
    });
    frames_it_asks_for(&mut native, IN_FRAMES);
    assert_eq!(drawn(&mut native, green()), Some([300., 500.]));
    assert_eq!(page.offset().y, px(-140.));
}

fn blue() -> gpui_kit::Hsla {
    gpui_kit::rgb(0x0000ff).into()
}

/// What stands over the control closes as that opens.
#[derive(Clone, Copy, PartialEq)]
enum Closes {
    AtOnce,
    Easing,
}

/// 100 tall while it is open.
fn another(is_open: bool, closes: Closes) -> wire::Node {
    let held = || boxed("told", 100.);
    if closes == Closes::AtOnce {
        let held = is_open.then(held);
        return container_with_style("another", div().flex_none().style().clone(), held);
    }
    let held = is_open.then(held).into_iter().collect();
    moving("another", div().w_full().flex_none(), folds(), held)
}

impl Pane {
    fn scrolls_page_to(&mut self, down: f32) {
        self.tree.update(&mut self.native, |tree, cx| {
            let scroller = tree.scrolls.values().next().expect("the page");
            scroller.handle.set_offset(point(px(0.), px(-down)));
            cx.notify();
        });
        frames_it_asks_for(&mut self.native, 2);
    }

    fn page_stands_at(&mut self) -> f32 {
        self.tree.read_with(&self.native, |tree, _| {
            let scroller = tree.scrolls.values().next().expect("the page");
            f32::from(-scroller.handle.offset().y)
        })
    }

    /// Where the top of what is drawn in `colour` stands in each frame until everything rests.
    fn top_as_it_opens(&mut self, colour: gpui_kit::Hsla) -> Vec<f32> {
        let mut top = || self.drawn(colour).expect("it is in sight")[0];
        let mut stood = vec![top()];
        for _ in 0..IN_FRAMES {
            frames_it_asks_for(&mut self.native, 1);
            stood.push(self.drawn(colour).expect("it is in sight")[0]);
        }
        stood
    }
}

#[gpui_kit::test]
fn a_control_stays_under_the_press_as_what_was_open_above_it_closes(
    cx: &mut gpui_kit::TestAppContext,
) {
    for closes in [Closes::AtOnce, Closes::Easing] {
        let entries = |opened: Option<f32>| {
            let another = another(opened.is_none(), closes);
            page([
                boxed("above", 340.),
                another,
                entry(opened),
                boxed("below", 900.),
            ])
        };
        let mut pane = Pane::of(entries(None), cx);
        pane.scrolls_page_to(300.2);
        assert_eq!(pane.control_at(), 140., "to the nearest pixel");
        pane.presses();
        pane.turns(entries(Some(300.)));
        stays_at(&pane.control_as_it_opens(), 140.);
        assert!((pane.page_stands_at() - 200.).abs() < 0.01);
    }
}

#[gpui_kit::test]
fn a_control_pressed_low_goes_up_by_what_it_opened_alone(cx: &mut gpui_kit::TestAppContext) {
    for closes in [Closes::AtOnce, Closes::Easing] {
        let entries = |opened: Option<f32>| {
            let another = another(opened.is_none(), closes);
            page([
                boxed("above", 540.),
                another,
                entry(opened),
                boxed("below", 900.),
            ])
        };
        let mut pane = Pane::of(entries(None), cx);
        pane.scrolls_page_to(300.);
        assert_eq!(pane.control_at(), 340.);
        pane.presses();
        pane.turns(entries(Some(120.)));
        goes_one_way_to(&pane.control_as_it_opens(), 240.);
    }
}

#[gpui_kit::test]
fn a_control_in_a_list_stays_under_the_press_as_what_was_open_above_it_closes(
    cx: &mut gpui_kit::TestAppContext,
) {
    for closes in [Closes::AtOnce, Closes::Easing] {
        let entries = |opened: Option<f32>| {
            let another = another(opened.is_none(), closes);
            let above = rows(0..6).chain([another, entry(opened)]);
            as_root(list(above.chain(rows(6..20))))
        };
        for (down, stands, opens, rests) in [(230.2, 50., 300., 50.), (160.2, 120., 100., 60.)] {
            let mut pane = Pane::of(entries(None), cx);
            pane.scrolls_by(down);
            frames_it_asks_for(&mut pane.native, 2);
            assert_eq!(pane.control_at(), stands, "to the nearest pixel");
            pane.presses();
            pane.turns(entries(Some(opens)));
            goes_one_way_to(&pane.control_as_it_opens(), rests);
        }
    }
}

#[gpui_kit::test]
fn a_control_in_a_list_whose_end_comes_to_it_is_held_as_what_it_opened_grows(
    cx: &mut gpui_kit::TestAppContext,
) {
    for closes in [Closes::AtOnce, Closes::Easing] {
        let entries = |opened: Option<f32>| {
            let another = another(opened.is_none(), closes);
            let above = rows(0..6).chain([entry(opened), another]);
            as_root(following_its_end(list(above.chain(rows(6..7)))))
        };
        for (up, stands) in [(0., 30.), (20., 50.)] {
            let mut pane = Pane::of(entries(None), cx);
            pane.scrolls_by(-up);
            frames_it_asks_for(&mut pane.native, 2);
            assert_eq!(pane.control_at(), stands);
            pane.presses();
            pane.turns(entries(Some(300.)));
            pane.comes_back_to(stands, |tree| {
                let list = tree.variable_lists.values().next().expect("the list");
                let gone = list.state.scroll_px_offset_for_scrollbar().y;
                list.state.max_offset_for_scrollbar().y + gone
            });
        }
    }
}

#[gpui_kit::test]
fn a_control_in_a_page_whose_end_comes_to_it_is_held_as_what_it_opened_grows(
    cx: &mut gpui_kit::TestAppContext,
) {
    for closes in [Closes::AtOnce, Closes::Easing] {
        let entries = |opened: Option<f32>| {
            let another = another(opened.is_none(), closes);
            let below = boxed("below", 200.);
            page([boxed("above", 500.), entry(opened), another, below])
        };
        let mut pane = Pane::of(entries(None), cx);
        pane.scrolls_page_to(430.);
        assert_eq!(pane.control_at(), 70.);
        pane.presses();
        pane.turns(entries(Some(300.)));
        pane.comes_back_to(70., |tree| {
            let page = &tree.scrolls.values().next().expect("the page").handle;
            page.max_offset().y + page.offset().y
        });
    }
}

#[gpui_kit::test]
fn a_control_in_a_flowing_frame_is_held_as_the_end_of_the_page_comes_to_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |opened: Option<f32>| {
        let mut look = div().w_full().flex().flex_col();
        let another = another(opened.is_none(), Closes::AtOnce);
        let below = boxed("below", 200.);
        let children = [boxed("above", 100.), entry(opened), another, below];
        container_with_style("talk", look.style().clone(), children)
    };
    let field_reveal::Talking {
        mut native,
        page,
        talk: tree,
        ..
    } = field_reveal::Talking::of(talk(None), cx);
    native.simulate_event(gpui_kit::ScrollEvent {
        position: point(px(5.), px(5.)),
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-239.))),
        ..Default::default()
    });
    frames_it_asks_for(&mut native, 2);
    assert_eq!(drawn(&mut native, red()), Some([161., 201.]));
    native.simulate_click(point(px(20.), px(181.)), gpui_kit::Modifiers::none());
    tree.update(&mut native, |tree, cx| {
        tree.replace(talk(Some(300.)), &[], cx)
    });
    let mut stood = Vec::new();
    for _ in 0..IN_FRAMES {
        frames_it_asks_for(&mut native, 1);
        stood.push(drawn(&mut native, red()).expect("the control is in sight")[0]);
    }
    goes_one_way_to(&stood, 161.);
    assert_eq!(page.offset().y, px(-239.));
}

#[gpui_kit::test]
fn a_folder_pressed_high_in_a_list_stays_there_as_what_was_open_above_it_closes(
    cx: &mut gpui_kit::TestAppContext,
) {
    for closes in [Closes::AtOnce, Closes::Easing] {
        let entries = |opened: usize| {
            let another = another(opened == 0, closes);
            let folder = container("folder", [control(Some(opened > 0))]);
            let above = rows(0..6).chain([another, folder]);
            let opened = rows(100..100 + opened);
            list(above.chain(opened).chain(rows(6..20)))
        };
        let mut pane = Pane::of(as_root(entries(0)), cx);
        pane.scrolls_by(230.);
        frames_it_asks_for(&mut pane.native, 2);
        assert_eq!(pane.control_at(), 50.);
        pane.presses();
        let comes = wire::ListCommand::Splice {
            start: 8,
            end: 8,
            count: 3,
        };
        pane.turns(as_root(told(entries(3), comes)));
        stays_at(&pane.control_as_it_opens(), 50.);
    }
}

#[gpui_kit::test]
fn a_list_set_anew_stands_at_its_first_row_whatever_it_held(cx: &mut gpui_kit::TestAppContext) {
    let entries = |opened: Option<f32>| {
        let another = another(opened.is_none(), Closes::AtOnce);
        list(rows(0..8).chain([entry(opened), another]))
    };
    let mut pane = Pane::of(as_root(entries(None)), cx);
    pane.scrolls_by(180.);
    frames_it_asks_for(&mut pane.native, 2);
    assert_eq!(pane.control_at(), 60.);
    pane.presses();
    pane.turns(as_root(entries(Some(20.))));
    frames_it_asks_for(&mut pane.native, IN_FRAMES);
    assert_eq!(pane.control_at(), 140.);
    let anew = wire::ListCommand::Reset { count: 10 };
    pane.turns(as_root(told(entries(Some(20.)), anew)));
    frames_it_asks_for(&mut pane.native, 2);
    pane.tree.read_with(&pane.native, |tree, _| {
        let list = tree.variable_lists.values().next().expect("the list");
        assert_eq!(list.state.scroll_px_offset_for_scrollbar().y, px(0.));
    });
}

#[gpui_kit::test]
fn a_list_at_its_end_follows_a_new_last_row_whatever_it_holds(cx: &mut gpui_kit::TestAppContext) {
    let entries = |opened: Option<f32>, last: usize| {
        let another = another(opened.is_none(), Closes::AtOnce);
        let above = rows(0..6).chain([entry(opened), another]);
        following_its_end(list(above.chain(rows(6..last))))
    };
    let mut pane = Pane::of(as_root(entries(None, 7)), cx);
    assert_eq!(pane.control_at(), 30.);
    pane.presses();
    pane.turns(as_root(entries(Some(100.), 7)));
    goes_one_way_to(&pane.control_as_it_opens(), 30.);
    assert!(pane.follows_its_end());
    let comes = wire::ListCommand::Splice {
        start: 9,
        end: 9,
        count: 1,
    };
    pane.turns(as_root(told(entries(Some(100.), 8), comes)));
    goes_one_way_to(&pane.control_as_it_opens(), 0.);
}

#[gpui_kit::test]
fn rows_of_what_was_opened_that_come_later_leave_the_control_where_it_is(
    cx: &mut gpui_kit::TestAppContext,
) {
    let entries = |opened: usize| {
        let folder = container("folder", [control(Some(opened > 0))]);
        let entries = rows(0..2).chain([folder]);
        let mut list = following_its_end(list(entries.chain(rows(100..100 + opened))));
        if let wire::Node::List { alignment, .. } = &mut list {
            *alignment = wire::ListAlignment::Top;
        }
        list
    };
    let come = |start, count| wire::ListCommand::Splice {
        start,
        end: start,
        count,
    };
    let mut pane = Pane::of(as_root(entries(0)), cx);
    assert_eq!(pane.control_at(), 60.);
    pane.presses();
    let first = told(entries(1), come(3, 1));
    pane.turns(as_root(first));
    stays_at(&pane.control_as_it_opens(), 60.);
    assert!(pane.follows_its_end());
    let rest = told(told(entries(30), come(4, 29)), come(4, 29));
    pane.turns(as_root(rest));
    stays_at(&pane.control_as_it_opens(), 60.);
}

#[gpui_kit::test]
fn a_control_in_a_list_that_gets_shorter_goes_up_with_what_it_opened(
    cx: &mut gpui_kit::TestAppContext,
) {
    let entries = |tall: f32, opened| {
        let entries = rows(0..4).chain([entry(opened)]).chain(rows(4..9));
        as_root(list_as_tall_as(tall, entries))
    };
    let mut pane = Pane::of(entries(200., None), cx);
    pane.presses();
    pane.turns(entries(200., Some(40.)));
    stays_at(&pane.control_as_it_opens(), 120.);
    pane.turns(entries(150., Some(40.)));
    stays_at(&pane.control_as_it_opens(), 70.);
}

#[gpui_kit::test]
fn a_view_that_says_where_its_list_stands_has_its_way_over_what_is_held(
    cx: &mut gpui_kit::TestAppContext,
) {
    let entries = |opened| list(rows(0..6).chain([entry(opened)]).chain(rows(6..20)));
    let mut pane = Pane::of(as_root(entries(None)), cx);
    pane.scrolls_by(130.);
    frames_it_asks_for(&mut pane.native, 2);
    pane.presses();
    pane.turns(as_root(entries(Some(300.))));
    stays_at(&pane.control_as_it_opens(), 50.);
    let moves = wire::ListCommand::ScrollTo(wire::ListOffset {
        item_ix: 6,
        offset_in_item: 20.,
    });
    pane.turns(as_root(told(entries(Some(300.)), moves)));
    stays_at(&pane.control_as_it_opens(), -20.);
}

#[gpui_kit::test]
fn what_else_moves_a_page_has_its_way_over_what_is_held(cx: &mut gpui_kit::TestAppContext) {
    let entries = |opened| page([boxed("above", 120.), entry(opened), boxed("below", 600.)]);
    let opened = |cx: &mut gpui_kit::TestAppContext| {
        let mut pane = Pane::of(entries(None), cx);
        pane.presses();
        pane.turns(entries(Some(300.)));
        stays_at(&pane.control_as_it_opens(), 120.);
        pane
    };
    let mut pane = opened(cx);
    pane.tree.update(&mut pane.native, |tree, cx| {
        let row = crate::runtime::Reveal::Row {
            top: 460.,
            bottom: 500.,
        };
        tree.reveal_around(&["page", "below"].map(named_id), 0, row, cx);
    });
    frames_it_asks_for(&mut pane.native, 1);
    stays_at(&pane.control_as_it_opens(), 20.);

    let mut pane = opened(cx);
    pane.tree.update(&mut pane.native, |tree, cx| {
        let to = crate::render::commands::ScrollRequest::Absolute(0., 50.);
        tree.scroll_command(&[named_id("page")], to, cx).unwrap();
    });
    frames_it_asks_for(&mut pane.native, 1);
    stays_at(&pane.control_as_it_opens(), 70.);
}

#[gpui_kit::test]
fn a_field_the_keys_come_to_leaves_the_control_where_it_is(cx: &mut gpui_kit::TestAppContext) {
    let entries = |opened| {
        let field = input("Name", false, false);
        page([
            boxed("above", 80.),
            entry(opened),
            field,
            boxed("below", 900.),
        ])
    };
    let (tree, native) = super::typed::seated(entries(None), cx);
    let mut pane = Pane { tree, native };
    pane.presses();
    pane.turns(entries(Some(60.)));
    super::typed::focused(&pane.tree, &mut pane.native);
    stays_at(&pane.control_as_it_opens(), 80.);
}

/// Rows that slide to where they are laid, one of which is open at a time, as in Stats.
fn one_open_at_a_time(above: f32, opened: Option<f32>) -> wire::Node {
    let motion = || wire::Motion {
        moves: Some(wire::Moves {
            timing: timing(),
            slides: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let row = |key: &str, held| moving(key, div().w_full().flex_none(), motion(), held);
    let mut head = div().w(px(40.)).h(px(40.)).flex_none().bg(blue());
    let head = container_with_style("head", head.style().clone(), []);
    let told = opened.is_none().then(|| boxed("told", 100.));
    let first = [head].into_iter().chain(told).collect();
    page([
        boxed("above", above),
        row("first", first),
        row("second", vec![entry(opened)]),
        row("third", vec![boxed("last", 40.)]),
        boxed("below", 900.),
    ])
}

#[gpui_kit::test]
fn a_row_that_slides_stays_under_the_press_and_those_above_it_slide_to_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut pane = Pane::of(one_open_at_a_time(300., None), cx);
    pane.scrolls_page_to(300.);
    assert_eq!(pane.control_at(), 140.);
    pane.presses();
    pane.turns(one_open_at_a_time(300., Some(300.)));
    stays_at(&pane.control_as_it_opens(), 140.);
    assert_eq!(pane.drawn(blue()), Some([100., 140.]));

    let mut pane = Pane::of(one_open_at_a_time(300., None), cx);
    pane.scrolls_page_to(300.);
    pane.presses();
    pane.turns(one_open_at_a_time(300., Some(300.)));
    let above = pane.top_as_it_opens(blue());
    let jumps = above
        .windows(2)
        .any(|two| two[1] < two[0] || two[1] - two[0] > 60.);
    assert!(above[0] < 60. && !jumps, "{above:?}");
}

#[gpui_kit::test]
fn a_row_that_slides_pressed_low_goes_up_by_what_it_opened_alone(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut pane = Pane::of(one_open_at_a_time(500., None), cx);
    pane.scrolls_page_to(300.);
    assert_eq!(pane.control_at(), 340.);
    pane.presses();
    pane.turns(one_open_at_a_time(500., Some(120.)));
    goes_one_way_to(&pane.control_as_it_opens(), 240.);
}

#[gpui_kit::test]
fn a_menu_button_moves_nothing_as_its_menu_opens(cx: &mut gpui_kit::TestAppContext) {
    let entries = |opened: Option<f32>| {
        let mut button = control(Some(opened.is_some()));
        acts(&mut button).aria.has_popup = Some(wire::HasPopup::Menu);
        let held = opened.map(|tall| body("body", tall));
        let look = div().flex_none().style().clone();
        page_ending_in(container_with_style(
            "entry",
            look,
            [button].into_iter().chain(held),
        ))
    };
    let mut pane = Pane::of(entries(None), cx);
    pane.presses();
    pane.turns(entries(Some(120.)));
    stays_at(&pane.control_as_it_opens(), 360.);
}

#[gpui_kit::test]
fn a_key_that_opens_a_row_of_a_menu_moves_nothing_under_the_menu(
    cx: &mut gpui_kit::TestAppContext,
) {
    let menu_over_a_page = |opened: Option<f32>| {
        let mut row = control(Some(opened.is_some()));
        let option = acts(&mut row);
        option.role = Some(Role::ListBoxOption);
        option.aria.active_descendant = true;
        let held = opened.map(|tall| body("body", tall));
        let mut menu = container("menu", [row].into_iter().chain(held));
        let list = acts(&mut menu);
        list.role = Some(Role::ListBox);
        list.focusable = true;
        list.tab_stop = Some(true);
        let menu = wire::Node::Deferred {
            priority: 1,
            content: Box::new(wire::Node::Anchored {
                anchor: wire::Anchor::TopLeft,
                fit: wire::AnchoredFitMode::SnapToWindow,
                position: Some([0., 100.]),
                position_mode: wire::AnchoredPositionMode::Local,
                offset: None,
                children: vec![menu],
            }),
        };
        let mut look = div().w_full().h(px(200.)).flex().flex_col();
        look.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
        let children = [menu, boxed("above", 900.)];
        as_root(container_with_style("page", look.style().clone(), children))
    };
    let mut pane = Pane::of(menu_over_a_page(None), cx);
    assert_eq!(pane.control_at(), 100.);
    let target = ["root", "page", "menu"].map(named_id).to_vec();
    pane.native.update(|window, cx| {
        pane.tree.update(cx, |tree, cx| {
            let command = wire::WidgetCommand::Focus { target };
            tree.execute_widget_command(command, window, cx).unwrap();
        });
    });
    frames_it_asks_for(&mut pane.native, 2);
    pane.tree.read_with(&pane.native, |tree, _| {
        let mut picked = tree.revealed.values();
        assert!(picked.any(|row| row.layer > 0), "a row of the menu");
    });
    pane.enters();
    pane.turns(menu_over_a_page(Some(150.)));
    stays_at(&pane.control_as_it_opens(), 100.);
    assert_eq!(pane.page_stands_at(), 0.);
}

/// The first of what is told, 60 tall, over a control that shows the rest.
fn cut(tall: Option<f32>) -> wire::Node {
    let children = [
        body("told", tall.unwrap_or(60.)),
        control(Some(tall.is_some())),
    ];
    container_with_style("cut", div().flex_none().style().clone(), children)
}

#[gpui_kit::test]
fn what_opens_over_its_control_begins_where_that_stood(cx: &mut gpui_kit::TestAppContext) {
    let cut_low = |tall| page([boxed("above", 300.), cut(tall)]);
    for (tall, begins, stands) in [(900., -60., 360.), (200., 160., 140.)] {
        let mut pane = Pane::of(cut_low(None), cx);
        assert_eq!(pane.control_at(), 360.);
        pane.presses();
        pane.turns(cut_low(Some(tall)));
        frames_it_asks_for(&mut pane.native, IN_FRAMES);
        assert_eq!(pane.drawn(green()).map(|[top, _]| top), Some(begins));
        assert_eq!(pane.page_stands_at(), stands);
    }
}

#[gpui_kit::test]
fn what_opens_over_a_control_pressed_high_grows_down(cx: &mut gpui_kit::TestAppContext) {
    let cut_high = |tall| page([cut(tall), boxed("below", 900.)]);
    let mut pane = Pane::of(cut_high(None), cx);
    pane.presses();
    pane.turns(cut_high(Some(500.)));
    frames_it_asks_for(&mut pane.native, IN_FRAMES);
    assert_eq!(pane.drawn(green()).map(|[top, _]| top), Some(0.));
}

#[gpui_kit::test]
fn what_opens_over_its_control_in_a_list_at_its_end_begins_where_that_stood(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |tall| as_root(following_its_end(list(rows(0..9).chain([cut(tall)]))));
    for (tall, begins, follows) in [(700., -60., false), (90., 70., true)] {
        let mut pane = Pane::of(talk(None), cx);
        assert_eq!(pane.control_at(), 160.);
        pane.presses();
        pane.turns(talk(Some(tall)));
        frames_it_asks_for(&mut pane.native, IN_FRAMES);
        assert_eq!(pane.drawn(green()).map(|[top, _]| top), Some(begins));
        assert_eq!(pane.follows_its_end(), follows);
    }
}

#[gpui_kit::test]
fn what_opens_over_its_control_in_a_flowing_frame_begins_where_that_stood(
    cx: &mut gpui_kit::TestAppContext,
) {
    let talk = |tall| {
        let mut look = div().w_full().flex().flex_col();
        let children = [boxed("above", 100.), cut(tall)];
        container_with_style("talk", look.style().clone(), children)
    };
    let field_reveal::Talking {
        mut native,
        page,
        talk: tree,
        ..
    } = field_reveal::Talking::of(talk(None), cx);
    assert_eq!(drawn(&mut native, red()), Some([460., 500.]));
    native.simulate_click(point(px(20.), px(480.)), gpui_kit::Modifiers::none());
    tree.update(&mut native, |tree, cx| {
        tree.replace(talk(Some(400.)), &[], cx)
    });
    frames_it_asks_for(&mut native, IN_FRAMES);
    assert_eq!(drawn(&mut native, green()), Some([60., 460.]));
    assert_eq!(page.offset().y, px(-340.));
}
