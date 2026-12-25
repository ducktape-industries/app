//! What a person takes hold of and carries, from the press that lifts it to where it is let go, and
//! what a press does that carries nothing.
use super::selection::paragraph;
use super::*;
use crate::render::pointer::{Hand, LetGo, Load, with_a_hand};

const SONG: &str = "duck://net-0a1b2c3d/music/song/7";
const ALBUM: &str = "duck://net-0a1b2c3d/music/album/2";
const WEB: &str = "https://example.com/song";
const LINE: f32 = 24.;
const PRESSED: u32 = 1;
const PLAYED: u32 = 2;

struct Desk {
    tree: Entity<ViewTree>,
    hand: Entity<Hand>,
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(with_a_hand(&self.hand))
            .child(
                self.tree
                    .clone()
                    .cached(gpui_kit::StyleRefinement::default().size_full()),
            )
    }
}

fn standing_for(
    mut node: wire::Node,
    address: Option<&str>,
    hears: impl FnOnce(&mut wire::Interactivity),
) -> wire::Node {
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        let own = interactivity.get_or_insert_default();
        own.resource = address.map(Into::into);
        hears(own);
    }
    node
}

fn row(key: &str, address: &str, children: Vec<wire::Node>) -> wire::Node {
    let style = div().w(px(200.)).h(px(LINE)).style().clone();
    let row = container_with_style(key, style, children);
    standing_for(row, Some(address), |own| own.on_click = Some(PRESSED))
}

fn list(rows: Vec<wire::Node>) -> wire::Node {
    let style = div().w(px(200.)).flex().flex_col().style().clone();
    container_with_style("rows", style, rows)
}

fn link(address: &str, range: std::ops::Range<usize>) -> Box<[wire::TextMark]> {
    Box::new([wire::TextMark {
        range: range.into(),
        mark: wire::Mark::Link(address.to_owned()),
    }])
}

struct Carrying {
    native: gpui_kit::VisualTestContext,
    hand: Entity<Hand>,
    let_go: Rc<RefCell<Vec<(Load, bool)>>>,
    events: Rc<RefCell<Vec<wire::Event>>>,
    _heard: [Subscription; 2],
}

fn on(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Carrying {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| Desk {
        tree: cx.new(|_| ViewTree::new(root)),
        hand: cx.new(|_| {
            Hand::new(|load, _| match load {
                Load::Address(address) => address.starts_with("duck://"),
                Load::Own(_) => true,
            })
        }),
    });
    let desk = window.root(cx).unwrap();
    let (tree, hand) = desk.read_with(cx, |desk, _| (desk.tree.clone(), desk.hand.clone()));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, heard) = emitted(&tree, &mut native);
    let let_go = Rc::new(RefCell::new(Vec::new()));
    let landed = let_go.clone();
    let lands = native.update(|_, cx| {
        cx.subscribe(&hand, move |_, LetGo(carried), _| {
            (landed.borrow_mut()).push((carried.load.clone(), carried.on_its_ground));
        })
    });
    native.update(crate::render::refresh_and_draw);
    Carrying {
        native,
        hand,
        let_go,
        events,
        _heard: [heard, lands],
    }
}

fn at(x: f32, line: usize) -> Point<Pixels> {
    point(px(x), px(line as f32 * LINE + LINE / 2.))
}

fn address(address: &str) -> Load {
    Load::Address(address.to_owned().into())
}

impl Carrying {
    fn press(&mut self, at: Point<Pixels>) {
        (self.native).simulate_mouse_move(at, None, Default::default());
        (self.native).simulate_mouse_down(at, MouseButton::Left, Default::default());
        self.native.update(crate::render::draw_frame);
    }

    fn drag(&mut self, to: Point<Pixels>) {
        (self.native).simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
        self.native.update(crate::render::draw_frame);
    }

    fn release(&mut self, at: Point<Pixels>) {
        (self.native).simulate_mouse_up(at, MouseButton::Left, Default::default());
        self.native.update(crate::render::draw_frame);
    }

    fn in_hand(&mut self) -> Option<Load> {
        let hand = self.hand.clone();
        (self.native).update(|_, cx| hand.read(cx).carried().map(|carried| carried.load.clone()))
    }

    fn on_its_ground(&mut self) -> Option<bool> {
        let hand = self.hand.clone();
        (self.native).update(|_, cx| hand.read(cx).carried().map(|carried| carried.on_its_ground))
    }

    fn pressed(&self) -> Vec<u32> {
        let events = self.events.borrow();
        let presses = events.iter().filter_map(|event| match event {
            wire::Event::Click { handler, .. } => Some(*handler),
            _ => None,
        });
        presses.collect()
    }
}

#[gpui_kit::test]
fn a_press_that_moves_away_carries_what_it_was_on_and_presses_nothing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut desk = on(row("song", SONG, Vec::new()), cx);
    desk.press(at(100., 0));
    desk.drag(at(102., 0));
    assert_eq!(desk.in_hand(), None, "a hand that shakes is still a press");
    desk.drag(at(150., 3));
    assert_eq!(desk.in_hand(), Some(address(SONG)));
    desk.release(at(150., 3));
    assert_eq!(desk.in_hand(), None);
    assert_eq!(*desk.let_go.borrow(), [(address(SONG), false)]);
    assert_eq!(desk.pressed(), Vec::<u32>::new());
}

#[gpui_kit::test]
fn a_press_that_stays_is_the_rows_own_and_so_is_one_on_a_button_in_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let style = div().w(px(40.)).h_full().style().clone();
    let play = container_with_style("play", style, []);
    let play = standing_for(play, None, |own| {
        own.on_click = Some(PLAYED);
        own.consumes_click = true;
    });
    let mut desk = on(row("song", SONG, vec![play]), cx);
    desk.press(at(100., 0));
    desk.release(at(100., 0));
    assert_eq!(desk.pressed(), [PRESSED]);
    desk.press(at(20., 0));
    desk.release(at(20., 0));
    assert_eq!(desk.pressed(), [PRESSED, PLAYED]);
    assert!(desk.let_go.borrow().is_empty());
}

#[gpui_kit::test]
fn the_innermost_of_two_is_carried_and_one_the_window_refuses_is_not(
    cx: &mut gpui_kit::TestAppContext,
) {
    let style = div().w(px(40.)).h_full().style().clone();
    let song = container_with_style("song", style, []);
    let song = standing_for(song, Some(SONG), |_| {});
    let rows = list(vec![
        row("album", ALBUM, vec![song]),
        row("web", WEB, Vec::new()),
    ]);
    let mut desk = on(rows, cx);
    for (x, line, carried) in [
        (20., 0, Some(SONG)),
        (100., 0, Some(ALBUM)),
        (100., 1, None),
    ] {
        desk.press(at(x, line));
        desk.drag(at(x, 4));
        assert_eq!(desk.in_hand(), carried.map(address));
        desk.release(at(x, 4));
    }
}

#[gpui_kit::test]
fn a_link_in_words_is_carried_by_its_own_words_and_the_words_beside_it_are_chosen(
    cx: &mut gpui_kit::TestAppContext,
) {
    let linked = |key: &str, range: std::ops::Range<usize>| {
        let mut words = paragraph(key, "a song");
        if let wire::Node::RichText { marks, .. } = &mut words {
            *marks = link(SONG, range);
        }
        container_with_style(key, div().h(px(LINE)).style().clone(), [words])
    };
    let mut desk = on(list(vec![linked("whole", 0..6), linked("end", 5..6)]), cx);
    desk.press(at(3., 0));
    desk.drag(at(3., 4));
    assert_eq!(desk.in_hand(), Some(address(SONG)));
    desk.release(at(3., 4));
    desk.press(at(3., 1));
    desk.drag(at(60., 1));
    assert_eq!(desk.in_hand(), None);
    desk.release(at(60., 1));
    assert_eq!(desk.let_go.borrow().len(), 1);
}

#[gpui_kit::test]
fn a_link_in_a_field_is_carried_and_leaves_the_fields_words_as_they_were_chosen(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut field = input("Notes", false, false);
    if let wire::Node::Field { marks, .. } = &mut field {
        *marks = link(SONG, 0..7);
    }
    let style = div().w(px(200.)).h(px(LINE)).style().clone();
    let mut desk = on(container_with_style("notes", style, [field]), cx);
    desk.press(at(8., 0));
    desk.drag(at(90., 0));
    assert_eq!(desk.in_hand(), Some(address(SONG)));
    desk.release(at(90., 4));
    assert_eq!(*desk.let_go.borrow(), [(address(SONG), false)]);
}

#[gpui_kit::test]
fn a_row_its_list_moves_by_itself_is_on_its_own_ground_until_it_leaves_the_list(
    cx: &mut gpui_kit::TestAppContext,
) {
    let rows = list(vec![
        row("first", SONG, Vec::new()),
        row("second", ALBUM, Vec::new()),
    ]);
    let rows = standing_for(rows, None, |own| {
        own.on_mouse_move = Some(5);
        own.on_mouse_up = Some(6);
    });
    let page = div().size_full().flex().flex_col().style().clone();
    let mut desk = on(container_with_style("page", page, [rows]), cx);
    desk.press(at(100., 0));
    desk.drag(at(100., 1));
    assert_eq!(desk.on_its_ground(), Some(true));
    desk.drag(at(250., 1));
    assert_eq!(desk.on_its_ground(), Some(false));
    desk.drag(at(100., 1));
    desk.release(at(100., 1));
    assert_eq!(*desk.let_go.borrow(), [(address(SONG), true)]);
}

#[gpui_kit::test]
fn what_is_put_back_or_whose_button_came_up_out_of_sight_lands_nowhere(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut desk = on(row("song", SONG, Vec::new()), cx);
    desk.press(at(100., 0));
    desk.drag(at(100., 3));
    let hand = desk.hand.clone();
    (desk.native).update(|_, cx| hand.update(cx, |hand, cx| hand.put_back(cx)));
    assert_eq!(desk.in_hand(), None);
    desk.drag(at(120., 3));
    assert_eq!(desk.in_hand(), None, "it is not taken up again");
    desk.release(at(120., 3));

    desk.press(at(100., 0));
    desk.drag(at(100., 3));
    assert_eq!(desk.in_hand(), Some(address(SONG)));
    (desk.native).simulate_mouse_move(at(120., 3), None, Default::default());
    assert_eq!(desk.in_hand(), None);
    assert!(desk.let_go.borrow().is_empty());
}

#[gpui_kit::test]
fn a_drag_of_the_bar_over_rows_scrolls_them_and_carries_none(cx: &mut gpui_kit::TestAppContext) {
    let song = |nth: usize| format!("duck://net-0a1b2c3d/music/song/{nth}");
    let rows = (0..20).map(|nth| row(&format!("song-{nth}"), &song(nth), Vec::new()));
    let mut style = div().w(px(200.)).h(px(LINE * 4.));
    style.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let songs = container_with_style("songs", style.style().clone(), rows.collect::<Vec<_>>());
    let mut desk = on(songs, cx);
    const THUMB: f32 = 188.;
    desk.press(at(THUMB, 0));
    desk.drag(at(THUMB, 1));
    desk.drag(at(THUMB, 2));
    assert_eq!(desk.in_hand(), None);
    desk.release(at(THUMB, 2));
    assert!(desk.let_go.borrow().is_empty());

    desk.press(at(100., 0));
    desk.drag(at(100., 2));
    let carried = desk.in_hand().expect("a row beside the bar is carried");
    assert_ne!(carried, address(&song(0)), "the bar did not scroll them");
}
