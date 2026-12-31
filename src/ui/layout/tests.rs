//! The desk's model, moved by hand: what opening, dropping, the keys and closing do to the panes
//! and to the places they share.

use super::*;

const DESK: (f32, f32) = (1401., 861.);
/// Something new carried over the desk, whose view asks for no more than any pane has.
const NEW: Moving = Moving::New(MIN_WIDTH);
const NO_TABS: TabAt = &|_, _| None;
const EMPTY: &str = Content::Empty.word();
const HELP: &str = Content::Help.word();

fn frame(x: f32, y: f32, w: f32, h: f32) -> Frame {
    Frame { x, y, w, h }
}

const WHOLE: Frame = Frame {
    x: 0.,
    y: 0.,
    w: DESK.0,
    h: DESK.1,
};

/// A desk with a pane of each, the last one opened in front.
fn desk(words: &[&str]) -> Layout {
    let mut layout = Layout {
        desk: Some(DESK),
        ..Layout::default()
    };
    for word in words {
        layout.another(Content::read(word).unwrap());
    }
    layout
}

fn index(layout: &Layout, program: &str) -> usize {
    let mut panes = layout.panes.iter();
    panes
        .position(|pane| pane.content.word() == program)
        .unwrap()
}

fn side_of(layout: &Layout, program: &str, side: Option<Side>) -> Landing {
    Landing {
        at: Some(layout.panes[index(layout, program)].instance),
        side,
        ..Landing::default()
    }
}

/// `program` let go on that side of `at`.
fn dropped(layout: &mut Layout, program: &str, at: &str, side: Side) {
    let landing = side_of(layout, at, Some(side));
    layout.open_at(Content::read(program).unwrap(), None, landing);
}

/// chat on the left, files on the right with the keys.
fn pair() -> Layout {
    let mut layout = desk(&["chat"]);
    dropped(&mut layout, "files", "chat", Side::Right);
    layout
}

fn seen(layout: &Layout) -> Vec<(&'static str, Frame)> {
    let frames = layout.frames().into_iter();
    frames
        .map(|(index, frame)| (layout.panes[index].content.word(), frame))
        .collect()
}

fn programs(layout: &Layout) -> Vec<&'static str> {
    seen(layout)
        .into_iter()
        .map(|(program, _)| program)
        .collect()
}

fn front(layout: &Layout) -> &'static str {
    layout.front_pane().unwrap().content.word()
}

/// What shows shares the desk with no gap and no overlap, a line between each two.
fn shares_the_desk(layout: &Layout) {
    let area = |frame: Frame| frame.w * frame.h;
    let frames: Vec<Frame> = seen(layout).into_iter().map(|(_, frame)| frame).collect();
    let lines = layout.lines().into_iter().map(|line| area(line.at));
    let taken: f32 = frames.iter().copied().map(area).chain(lines).sum();
    assert_eq!(taken, area(WHOLE), "{frames:?}");
    for (nth, one) in frames.iter().enumerate() {
        for other in &frames[nth + 1..] {
            let apart = one.x + one.w <= other.x
                || other.x + other.w <= one.x
                || one.y + one.h <= other.y
                || other.y + other.h <= one.y;
            assert!(apart, "{one:?} over {other:?}");
        }
    }
}

#[test]
fn rail_selection_focuses_existing_or_replaces_only_focused() {
    let mut layout = desk(&[]);
    assert!(layout.select("chat"));
    let chat = layout.panes[0].instance;
    layout.another("files");
    assert!(layout.select("chat"));
    assert_eq!(layout.focused, 0);
    assert_eq!(layout.panes[0].instance, chat);
    assert!(!layout.select("chat"));
    assert!(layout.select("calendar"));
    assert_eq!(layout.panes.len(), 2);
    assert_eq!(seen(&layout), [("calendar", WHOLE)]);
    assert_ne!(layout.panes[0].instance, chat);
    layout.close(0);
    assert_eq!(programs(&layout), ["files"], "chat was replaced");
}

#[test]
fn what_opens_fills_the_desk_and_closing_it_shows_what_was_there() {
    let mut layout = desk(&["chat", "files"]);
    assert!(layout.focus(0));
    layout.another("chat");
    assert_eq!(layout.focused, 1);
    assert_ne!(layout.panes[0].instance, layout.panes[1].instance);
    layout.another("calendar");
    assert_eq!(seen(&layout), [("calendar", WHOLE)]);
    for under in ["chat", "chat", "files"] {
        layout.close(layout.focused);
        assert_eq!(seen(&layout), [(under, WHOLE)]);
    }
    layout.close(layout.focused);
    assert!(layout.panes.is_empty());
    assert!(seen(&layout).is_empty());
    assert!(layout.close(0).is_none());
    assert!(!layout.focus(0));
}

/// Where what is let go at `point` opens, and the room it is shown to take.
fn room_shown(layout: &Layout, point: (f32, f32), moving: Moving) -> Option<(Landing, Frame)> {
    let landing = layout.offer(point, moving, NO_TABS)?.landing;
    landing.map(|spot| (spot.landing, spot.over))
}

/// The tabs of the pane with the keys.
fn tabs(layout: &Layout) -> Vec<&'static str> {
    let tabs = layout.tabs(layout.focused).into_iter();
    tabs.map(|index| layout.panes[index].content.word())
        .collect()
}

#[test]
fn a_drop_on_a_side_halves_that_pane_into_the_place_it_was_shown() {
    let near = [
        (Side::Left, (10., 430.)),
        (Side::Right, (1390., 430.)),
        (Side::Top, (700., 60.)),
        (Side::Bottom, (700., 850.)),
    ];
    for (side, point) in near {
        let mut layout = desk(&["chat"]);
        let landing = layout.landing(point, NEW, NO_TABS).unwrap();
        assert_eq!(landing, side_of(&layout, "chat", Some(side)));
        let room = room_shown(&layout, point, NEW);
        layout.open_at("files", None, landing);
        shares_the_desk(&layout);
        assert_eq!((layout.shown().len(), front(&layout)), (2, "files"));
        let took = layout.frame(layout.focused).unwrap();
        assert_eq!(room, Some((landing, took)));
        assert!(
            (took.w * took.h - WHOLE.w * WHOLE.h / 2.).abs() < 1401.,
            "{side:?}"
        );
    }
}

#[test]
fn a_drop_in_the_middle_opens_over_that_pane_which_comes_back() {
    let mut layout = pair();
    let landing = layout.landing((350., 430.), NEW, NO_TABS).unwrap();
    assert_eq!(landing, side_of(&layout, "chat", None));
    let room = room_shown(&layout, (350., 430.), NEW);
    assert_eq!(room, Some((landing, frame(0., 0., 700., 861.))));
    layout.open_at("task", None, landing);
    assert_eq!(programs(&layout), ["task", "files"]);
    layout.close(layout.focused);
    assert_eq!(programs(&layout), ["chat", "files"]);
    assert_eq!(front(&layout), "chat");
}

#[test]
fn a_drop_over_an_empty_pane_takes_its_place() {
    let mut layout = desk(&[EMPTY]);
    let landing = layout.landing((700., 430.), NEW, NO_TABS).unwrap();
    layout.open_at("task", None, landing);
    assert_eq!(layout.panes.len(), 1);
    assert_eq!(seen(&layout), [("task", WHOLE)]);
}

#[test]
fn a_drop_on_a_bare_desk_takes_all_of_it() {
    let mut layout = desk(&[]);
    let landing = layout.landing((10., 10.), NEW, NO_TABS).unwrap();
    let room = room_shown(&layout, (10., 10.), NEW);
    assert_eq!(room, Some((landing, WHOLE)));
    layout.open_at("task", None, landing);
    assert_eq!(seen(&layout), [("task", WHOLE)]);
}

#[test]
fn panes_split_and_split_again_share_the_desk_with_no_gap() {
    let mut layout = pair();
    dropped(&mut layout, "task", "files", Side::Bottom);
    dropped(&mut layout, "pages", "chat", Side::Left);
    shares_the_desk(&layout);
    assert_eq!(
        seen(&layout),
        [
            ("pages", frame(0., 0., 350., 861.)),
            ("chat", frame(351., 0., 350., 861.)),
            ("files", frame(702., 0., 699., 430.)),
            ("task", frame(702., 431., 699., 430.)),
        ]
    );
    layout.move_line(1, 640.);
    shares_the_desk(&layout);
    layout.put(
        index(&layout, "task"),
        side_of(&layout, "pages", Some(Side::Top)),
    );
    shares_the_desk(&layout);
    assert_eq!(programs(&layout), ["task", "pages", "chat", "files"]);
    layout.close(index(&layout, "chat"));
    shares_the_desk(&layout);
    assert_eq!(layout.panes.len(), 3);
}

#[test]
fn a_side_with_no_room_for_a_pane_is_not_offered() {
    let mut layout = desk(&["chat"]);
    layout.desk = Some((700., 500.));
    dropped(&mut layout, "files", "chat", Side::Left);
    let side_at = |point| layout.landing(point, NEW, NO_TABS).unwrap().side;
    assert_eq!(side_at((5., 250.)), None, "a quarter is too narrow");
    assert_eq!(
        side_at((5., 60.)),
        Some(Side::Top),
        "half its height is not"
    );
    let offer = layout.offer((-50., 250.), NEW, NO_TABS).unwrap();
    let sides: Vec<_> = offer.others.iter().map(|spot| spot.landing.side).collect();
    let [up, down] = [Some(Side::Top), Some(Side::Bottom)];
    assert_eq!(sides, [up, down, up, down, None], "the strip beside it too");
    layout.desk = Some((600., 400.));
    assert_eq!(layout.landing((5., 60.), NEW, NO_TABS).unwrap().side, None);
}

/// `needs` for each pane of a program, as its view says it when it comes.
fn needing(layout: &mut Layout, needs: &[(&str, f32)]) {
    for &(program, least) in needs {
        let its = |pane: &&mut Pane| pane.program() == Some(program);
        layout
            .panes
            .iter_mut()
            .filter(its)
            .for_each(|pane| pane.least = least);
    }
}

fn widths(layout: &Layout) -> Vec<f32> {
    seen(layout).iter().map(|(_, frame)| frame.w).collect()
}

#[test]
fn a_pane_is_never_narrower_than_its_view_says_it_must_be() {
    let mut layout = pair();
    needing(&mut layout, &[("files", 900.)]);
    assert_eq!(widths(&layout), [500., 900.]);
    shares_the_desk(&layout);
    dropped(&mut layout, "task", "chat", Side::Bottom);
    assert_eq!(widths(&layout), [500., 500., 900.]);
    for (to, at) in [(900., 500.), (10., MIN_WIDTH), (450., 450.)] {
        layout.move_line(0, to);
        assert_eq!(layout.lines()[0].at.x, at);
        shares_the_desk(&layout);
    }
    layout.even_out(0);
    assert_eq!(widths(&layout), [500., 500., 900.], "as even as it can be");
    layout.desk = Some((1220., 861.));
    assert_eq!(programs(&layout), ["task"], "no room for them all");
    layout.desk = Some((1221., 861.));
    assert_eq!(widths(&layout), [320., 320., 900.]);
    layout.desk = Some((2001., 861.));
    assert_eq!(widths(&layout), [1000., 1000., 1000.], "the share it had");
}

#[test]
fn the_others_make_room_for_the_ones_that_need_more_than_their_share() {
    let mut layout = pair();
    dropped(&mut layout, "task", "files", Side::Right);
    needing(&mut layout, &[("files", 600.), ("task", 400.)]);
    assert_eq!(widths(&layout), [399., 600., 400.]);
    shares_the_desk(&layout);
}

#[test]
fn a_side_is_offered_where_both_views_have_the_room_they_need() {
    let mut layout = desk(&["chat"]);
    needing(&mut layout, &[("chat", 560.)]);
    let side = |layout: &Layout, least| {
        let landing = layout.landing((5., 430.), Moving::New(least), NO_TABS);
        landing.unwrap().side
    };
    layout.desk = Some((921., 861.));
    assert_eq!(side(&layout, 360.), Some(Side::Left));
    assert_eq!(side(&layout, 361.), None);
    let (landing, room) = room_shown(&layout, (5., 430.), Moving::New(360.)).unwrap();
    layout.open_at("pages", None, landing);
    needing(&mut layout, &[("pages", 360.)]);
    assert_eq!(layout.frame(layout.focused), Some(room));
    assert_eq!(widths(&layout), [360., 560.]);
}

#[test]
fn what_is_in_sight_stays_there_and_opens_again_in_the_room_shown() {
    let mut layout = pair();
    dropped(&mut layout, "task", "files", Side::Right);
    let point = (5., 430.);
    let (landing, room) = room_shown(&layout, point, NEW).unwrap();
    layout.open_at("task", None, landing);
    assert_eq!(programs(&layout), ["task", "chat", "files", "task"]);
    assert_eq!(layout.frame(layout.focused), Some(room));
    let before = layout.clone();
    let onto_itself = side_of(&layout, "files", None);
    let files = layout.open_at("files", None, onto_itself);
    assert_eq!(Some(files), onto_itself.at);
    assert_eq!((seen(&layout), front(&layout)), (seen(&before), "files"));
    assert_eq!(layout.panes.len(), before.panes.len());
}

#[test]
fn what_lies_under_another_pane_is_brought_out_into_the_room_shown() {
    let mut layout = pair();
    layout.open("task", Seat::Root);
    let files = side_of(&layout, "files", None).at;
    assert_eq!(programs(&layout), ["chat", "task"]);
    let (landing, room) = room_shown(&layout, (5., 430.), NEW).unwrap();
    assert_eq!(Some(layout.open_at("files", None, landing)), files);
    assert_eq!(programs(&layout), ["files", "chat", "task"]);
    assert_eq!(layout.frame(layout.focused), Some(room));
    assert_eq!(layout.panes.len(), 3);
    layout.close(index(&layout, "task"));
    assert_eq!(programs(&layout), ["files", "chat"], "nothing under it now");
}

#[test]
fn what_is_carried_is_shown_the_nearest_place_and_every_other() {
    let layout = pair();
    let left = side_of(&layout, "chat", Some(Side::Left));
    let away = layout.offer((-200., 430.), NEW, NO_TABS).unwrap();
    let chat = Spot {
        landing: left,
        over: frame(0., STRIP, 700., 861. - STRIP),
        becomes: Becomes::Place,
    };
    assert_eq!((away.landing, away.nearest), (None, Some(chat)));
    let strips: Vec<Frame> = (away.others.iter())
        .filter(|spot| spot.becomes == Becomes::Tab { on_the_strip: true })
        .map(|spot| spot.over)
        .collect();
    let its_strip = |x| frame(x, 0., 700., STRIP);
    assert_eq!(strips, [its_strip(0.), its_strip(701.)]);
    assert_eq!(away.others.len(), 7 + strips.len());
    let over = layout.offer((5., 430.), NEW, NO_TABS).unwrap();
    let half_of_it = frame(0., 0., 350., 861.);
    let taken = Spot {
        over: half_of_it,
        ..chat
    };
    assert_eq!(over.landing, Some(taken));
    assert_eq!(over.nearest, Some(chat));
    let files = layout.panes[layout.focused].instance;
    let own = layout
        .offer((-200., 430.), Moving::Pane(files), NO_TABS)
        .unwrap();
    let elsewhere = (own.others.iter()).all(|spot| spot.landing.at == left.at);
    assert!(elsewhere, "a pane has no place beside itself");
    assert_eq!(own.others.len(), 4);
}

#[test]
fn what_is_let_go_anywhere_on_a_strip_is_a_tab_of_that_pane() {
    for x in [703., 1050., 1399.] {
        let mut layout = pair();
        let chat = layout.panes[index(&layout, "chat")].instance;
        let its_strip = Spot {
            landing: side_of(&layout, "files", None),
            over: frame(701., 0., 700., STRIP),
            becomes: Becomes::Tab { on_the_strip: true },
        };
        for moving in [NEW, Moving::Pane(chat)] {
            let offer = layout.offer((x, 10.), moving, NO_TABS).unwrap();
            assert_eq!(offer.landing, Some(its_strip), "{x} {moving:?}");
        }
        layout.open_at("task", None, its_strip.landing);
        assert_eq!(programs(&layout), ["chat", "task"]);
        assert_eq!(tabs(&layout), ["files", "task"]);
        let onto = side_of(&layout, "task", None);
        layout.put(index(&layout, "chat"), onto);
        assert_eq!(tabs(&layout), ["files", "task", "chat"]);
        assert_eq!(seen(&layout), [("chat", WHOLE)]);
    }
}

#[test]
fn a_tab_carried_along_its_own_strip_goes_nowhere() {
    let layout = pair();
    let files = layout.panes[layout.focused].instance;
    let along = layout
        .offer((1050., 10.), Moving::Pane(files), NO_TABS)
        .unwrap();
    assert_eq!((along.landing, along.nearest), (None, None));
}

#[test]
fn a_tab_let_go_where_it_is_one_already_is_turned_to() {
    let mut layout = pair();
    let files = layout.panes[index(&layout, "files")].instance;
    layout.open_at("task", None, side_of(&layout, "files", None));
    let on_the_strip = layout
        .landing((1050., 10.), Moving::Pane(files), NO_TABS)
        .unwrap();
    assert!(layout.is_a_tab_at(files, on_the_strip));
    let to_a_side = layout
        .landing((1390., 430.), Moving::Pane(files), NO_TABS)
        .unwrap();
    assert!(!layout.is_a_tab_at(files, to_a_side));
    layout.put(index(&layout, "files"), on_the_strip);
    assert_eq!(programs(&layout), ["chat", "files"]);
    assert_eq!(tabs(&layout), ["files", "task"]);
}

/// chat, files, task and pages as the tabs of one pane, pages shown, and the tab at each hundredth of the desk.
fn row_of_four() -> (Layout, impl Fn(u64, f32) -> Option<(u64, Frame)>) {
    let mut layout = desk(&["chat"]);
    for program in ["files", "task", "pages"] {
        layout.open_at(program, None, side_of(&layout, "chat", None));
    }
    let row = layout.row(layout.panes[0].instance);
    let tab_at = move |_, x: f32| {
        let nth = ((x / 100.) as usize).min(row.len() - 1);
        Some((row[nth], frame(nth as f32 * 100., 0., 100., STRIP)))
    };
    (layout, tab_at)
}

#[test]
fn a_tab_let_go_over_another_of_its_row_takes_its_place() {
    let cases = [
        ("chat", 250., ["files", "task", "chat", "pages"]),
        ("chat", 1390., ["files", "task", "pages", "chat"]),
        ("pages", 5., ["pages", "chat", "files", "task"]),
        ("task", 150., ["chat", "task", "files", "pages"]),
    ];
    for (carried, x, row) in cases {
        let (mut layout, tab_at) = row_of_four();
        assert_eq!(tabs(&layout), ["chat", "files", "task", "pages"]);
        let moving = Moving::Pane(layout.panes[index(&layout, carried)].instance);
        let offer = layout.offer((x, 10.), moving, &tab_at).unwrap();
        let shown = offer.landing.unwrap();
        assert_eq!(shown.becomes, Becomes::OneOfItsRow);
        layout.put(index(&layout, carried), shown.landing);
        assert_eq!(tabs(&layout), row, "{carried} at {x}");
        assert_eq!(programs(&layout), [carried], "what is carried is shown");
        let nth = row.iter().position(|program| *program == carried).unwrap();
        assert_eq!(shown.over, frame(nth as f32 * 100., 0., 100., STRIP));
    }
}

#[test]
fn a_tab_over_its_own_place_in_the_row_stays_there() {
    let (mut layout, tab_at) = row_of_four();
    let strip_marked = |offer: &Offer| offer.others.iter().any(|spot| spot.landing.side.is_none());
    let pane =
        |layout: &Layout, program| Moving::Pane(layout.panes[index(layout, program)].instance);
    let shown = layout.offer((350., 10.), pane(&layout, "pages"), &tab_at);
    let shown = shown.unwrap();
    assert_eq!((shown.landing, shown.nearest), (None, None));
    assert!(strip_marked(&shown), "its strip is where it can go");
    let hidden = layout.offer((150., 10.), pane(&layout, "files"), &tab_at);
    let landing = hidden.unwrap().landing.unwrap();
    assert_eq!(landing.over, frame(100., 0., 100., STRIP));
    layout.put(index(&layout, "files"), landing.landing);
    assert_eq!(tabs(&layout), ["chat", "files", "task", "pages"]);
    assert_eq!(programs(&layout), ["files"], "it is turned to");
}

#[test]
fn a_tab_goes_along_the_row_of_a_split_shown_one_place_at_a_time() {
    let mut layout = pair();
    layout.toggle_alone(index(&layout, "files"));
    assert_eq!(tabs(&layout), ["chat", "files"]);
    let chat = layout.panes[index(&layout, "chat")].instance;
    let its_place = Landing {
        in_place_of: Some(chat),
        ..side_of(&layout, "files", None)
    };
    layout.put(index(&layout, "files"), its_place);
    assert_eq!(tabs(&layout), ["files", "chat"]);
    assert_eq!(seen(&layout), [("files", WHOLE)]);
}

#[test]
fn a_strip_of_an_empty_pane_is_that_pane() {
    let mut layout = desk(&[EMPTY]);
    let over = layout
        .offer((700., 10.), NEW, NO_TABS)
        .unwrap()
        .landing
        .unwrap();
    assert_eq!((over.over, over.becomes), (WHOLE, Becomes::Place));
    layout.open_at("task", None, over.landing);
    assert_eq!((layout.panes.len(), programs(&layout)), (1, vec!["task"]));
}

#[test]
fn closing_the_tabs_of_a_strip_closes_them_all_and_nothing_beside_it() {
    let mut layout = pair();
    let files = side_of(&layout, "files", None);
    for program in ["task", "pages"] {
        layout.open_at(program, None, files);
    }
    let (chat, pages) = (index(&layout, "chat"), index(&layout, "pages"));
    assert_eq!(layout.tabs(chat), [chat]);
    layout.close_tabs(pages);
    assert_eq!(layout.panes.len(), 1);
    assert_eq!(
        (seen(&layout), front(&layout)),
        (vec![("chat", WHOLE)], "chat")
    );
    layout.close_tabs(0);
    assert!(layout.panes.is_empty());
}

#[test]
fn a_pane_carried_by_its_strip_goes_where_it_is_let_go() {
    let mut layout = pair();
    let files = layout.panes[layout.focused].instance;
    assert_eq!(
        layout.landing((1390., 430.), Moving::Pane(files), NO_TABS),
        None,
        "its own"
    );
    let landing = layout
        .landing((10., 430.), Moving::Pane(files), NO_TABS)
        .unwrap();
    let room = room_shown(&layout, (10., 430.), Moving::Pane(files));
    layout.put(index(&layout, "files"), landing);
    assert_eq!(programs(&layout), ["files", "chat"]);
    let took = layout.frame(layout.focused).unwrap();
    assert_eq!(room, Some((landing, took)), "with the room it leaves");
    assert_eq!((layout.panes.len(), front(&layout)), (2, "files"));
    layout.put(index(&layout, "files"), side_of(&layout, "chat", None));
    assert_eq!(seen(&layout), [("files", WHOLE)]);
    let landing = layout
        .landing((1390., 430.), Moving::Pane(files), NO_TABS)
        .unwrap();
    layout.put(index(&layout, "files"), landing);
    assert_eq!(
        programs(&layout),
        ["chat", "files"],
        "what stood under it shows beside it"
    );
}

#[test]
fn a_pane_changes_sides_on_a_desk_with_room_for_only_two() {
    let mut layout = pair();
    layout.desk = Some((700., 500.));
    let files = layout.panes[layout.focused].instance;
    let landing = layout
        .landing((5., 250.), Moving::Pane(files), NO_TABS)
        .unwrap();
    assert_eq!(landing.side, Some(Side::Left));
    layout.put(index(&layout, "files"), landing);
    assert_eq!(programs(&layout), ["files", "chat"]);
}

/// The pane with the keys carried to that side as the desk does it, onto the first pane that stands there.
fn carried(layout: &mut Layout, side: Side) {
    let onto = layout.beside_the_front(side).first().copied();
    layout.carry(side, onto);
}

#[test]
fn a_pane_is_carried_across_the_desk_a_step_at_a_time_and_back() {
    let mut layout = desk(&["pages", "chat", "files"]);
    carried(&mut layout, Side::Right);
    assert_eq!(programs(&layout), ["chat", "files"], "out of its tabs");
    let apart = seen(&layout);
    carried(&mut layout, Side::Left);
    assert_eq!(programs(&layout), ["files"]);
    assert_eq!(
        tabs(&layout),
        ["pages", "chat", "files"],
        "a tab of the one it met"
    );
    carried(&mut layout, Side::Right);
    assert_eq!(seen(&layout), apart, "back as it was");
    carried(&mut layout, Side::Left);
    carried(&mut layout, Side::Left);
    assert_eq!(programs(&layout), ["files", "chat"], "out on the far side");
    assert_eq!((layout.panes.len(), front(&layout)), (3, "files"));
    shares_the_desk(&layout);
}

#[test]
fn a_pane_with_nothing_on_that_side_goes_to_the_desks_own() {
    let mut layout = pair();
    layout.size(Side::Left, 100.);
    let stands = layout.clone();
    carried(&mut layout, Side::Right);
    assert_eq!(
        layout, stands,
        "it is there already, as wide as it was made"
    );
    carried(&mut layout, Side::Bottom);
    assert_eq!(
        seen(&layout),
        [
            ("chat", frame(0., 0., 1401., 430.)),
            ("files", frame(0., 431., 1401., 430.)),
        ]
    );
    layout.close(index(&layout, "chat"));
    assert_eq!(seen(&layout), [("files", WHOLE)]);
}

#[test]
fn one_pane_is_carried_beside_an_empty_one_to_fill() {
    let mut layout = desk(&["chat"]);
    carried(&mut layout, Side::Left);
    assert_eq!(programs(&layout), ["chat", EMPTY]);
    assert_eq!(front(&layout), EMPTY);
    let mut bare = desk(&[EMPTY]);
    let before = bare.clone();
    carried(&mut bare, Side::Left);
    assert_eq!(bare, before, "an empty pane beside an empty one");
    let mut small = desk(&["chat", "files"]);
    small.desk = Some((600., 400.));
    let before = small.clone();
    carried(&mut small, Side::Left);
    assert_eq!(small, before, "no room");
}

/// chat on the left; files over pages on the right, with a line between calendar and pages under it.
fn nested() -> Layout {
    let mut layout = pair();
    dropped(&mut layout, "pages", "files", Side::Bottom);
    dropped(&mut layout, "calendar", "pages", Side::Left);
    assert_eq!(programs(&layout), ["chat", "files", "calendar", "pages"]);
    layout
}

#[test]
fn the_panes_beside_one_are_those_its_edge_meets() {
    let mut layout = nested();
    let cases: [(&str, Side, &[&str]); 9] = [
        ("chat", Side::Right, &["files", "calendar"]),
        ("chat", Side::Left, &[]),
        ("chat", Side::Bottom, &[]),
        ("files", Side::Left, &["chat"]),
        ("files", Side::Bottom, &["calendar", "pages"]),
        ("calendar", Side::Left, &["chat"]),
        ("calendar", Side::Right, &["pages"]),
        ("pages", Side::Left, &["calendar"]),
        ("pages", Side::Top, &["files"]),
    ];
    for (at, side, there) in cases {
        layout.focus(index(&layout, at));
        let beside = layout.beside_the_front(side);
        let beside = beside.into_iter().map(|instance| {
            let index = layout.index_of(instance).unwrap();
            layout.panes[index].content.word()
        });
        assert_eq!(beside.collect::<Vec<_>>(), there, "{side:?} of {at}");
    }
}

#[test]
fn the_keys_move_the_line_beside_their_pane() {
    let mut layout = nested();
    let stood = seen(&layout);
    let moved = |layout: &Layout| {
        let now = seen(layout).into_iter().zip(&stood);
        let moved = now.filter(|(now, before)| now != *before);
        moved.map(|((program, _), _)| program).collect::<Vec<_>>()
    };
    let cases: [(&str, Side, Side, &[&str]); 6] = [
        (
            "chat",
            Side::Right,
            Side::Left,
            &["chat", "files", "calendar", "pages"],
        ),
        (
            "files",
            Side::Bottom,
            Side::Top,
            &["files", "calendar", "pages"],
        ),
        (
            "pages",
            Side::Top,
            Side::Bottom,
            &["files", "calendar", "pages"],
        ),
        ("calendar", Side::Left, Side::Right, &["calendar", "pages"]),
        ("pages", Side::Left, Side::Right, &["calendar", "pages"]),
        ("chat", Side::Bottom, Side::Top, &[]),
    ];
    for (at, side, back, those) in cases {
        layout.focus(index(&layout, at));
        let before = layout.lines();
        layout.size(side, 8.);
        assert_eq!(moved(&layout), those, "{side:?} from {at}");
        let lines = before
            .iter()
            .zip(layout.lines())
            .filter(|(before, now)| **before != *now);
        for (before, now) in lines.take(1) {
            let axis = side.axis();
            let by = now.at.start(axis) - before.at.start(axis);
            let went = match side.leads() {
                true => -by,
                false => by,
            };
            assert!((went - 8.).abs() < 1.5, "{side:?} from {at}: {by}");
        }
        layout.size(back, 8.);
        assert_eq!(moved(&layout), Vec::<&str>::new(), "{back:?} from {at}");
    }
    layout.alone = true;
    let alone = layout.clone();
    layout.size(Side::Left, 8.);
    assert_eq!(layout, alone, "no line is seen");
}

#[test]
fn a_place_is_gone_to_by_its_number_from_one_with_tabs() {
    let mut layout = nested();
    layout.another("task");
    for (nth, program) in ["chat", "files", "task", "pages"].into_iter().enumerate() {
        assert!(layout.go_to_nth(nth));
        assert_eq!(front(&layout), program);
    }
    assert!(!layout.go_to_nth(4));
    assert_eq!(front(&layout), "pages");
}

#[test]
fn a_line_moves_as_far_as_its_panes_go_and_is_made_even() {
    let mut layout = pair();
    let line = Line {
        axis: Axis::Across,
        at: frame(700., 0., 1., 861.),
    };
    assert_eq!(layout.lines(), [line]);
    for (to, at) in [(900., 900.), (10., MIN_WIDTH), (1390., 1080.)] {
        layout.move_line(0, to);
        assert_eq!(layout.lines()[0].at.x, at);
        shares_the_desk(&layout);
    }
    layout.even_out(0);
    assert_eq!(layout.lines(), [line]);
}

#[test]
fn closing_a_pane_gives_its_room_to_its_neighbour() {
    let mut layout = pair();
    dropped(&mut layout, "task", "files", Side::Right);
    layout.close(index(&layout, "files"));
    assert_eq!(
        seen(&layout),
        [
            ("chat", frame(0., 0., 1050., 861.)),
            ("task", frame(1051., 0., 350., 861.)),
        ]
    );
    assert_eq!(front(&layout), "task", "the keys stay");
    layout.close(index(&layout, "task"));
    assert_eq!(seen(&layout), [("chat", WHOLE)]);
    assert_eq!(front(&layout), "chat");
}

#[test]
fn a_pane_shown_alone_leaves_the_split_as_it_was() {
    let mut layout = pair();
    assert_eq!(layout.stands_alone(), Some(false));
    layout.toggle_alone(1);
    assert_eq!(seen(&layout), [("files", WHOLE)]);
    assert_eq!(
        (layout.stands_alone(), layout.lines()),
        (Some(true), vec![])
    );
    assert_eq!(layout.tabs(1), [0, 1], "of every place");
    assert!(layout.focus(0));
    assert_eq!(seen(&layout), [("chat", WHOLE)], "the keys take it along");
    layout.toggle_alone(0);
    assert_eq!(seen(&layout), seen(&pair()));
    let mut one = desk(&["chat", "files"]);
    one.toggle_alone(1);
    assert_eq!((one.alone(), one.stands_alone()), (false, None));
}

#[test]
fn a_drop_on_a_pane_that_stands_alone_splits_what_is_seen() {
    let mut layout = pair();
    layout.toggle_alone(1);
    let landing = layout.landing((1390., 430.), NEW, NO_TABS).unwrap();
    layout.open_at("task", None, landing);
    assert_eq!(programs(&layout), ["files", "task"]);
    layout.close(index(&layout, "files"));
    assert_eq!(programs(&layout), ["chat", "task"], "chat is not lost");
}

#[test]
fn what_goes_round_the_keys_takes_the_lines_shared_and_ends_with_the_desk() {
    let mut layout = desk(&["chat"]);
    assert_eq!(layout.round_the_keys(), None, "nothing else shows");
    dropped(&mut layout, "files", "chat", Side::Right);
    dropped(&mut layout, "task", "files", Side::Bottom);
    let round = |layout: &Layout| (front(layout), layout.round_the_keys());
    let lines = layout.lines();
    let [across, down] = [lines[0].at, lines[1].at];
    let below = frame(across.x, down.y, DESK.0 - across.x, DESK.1 - down.y);
    assert_eq!(round(&layout), ("task", Some(below)));
    assert!(layout.focus(index(&layout, "files")));
    let above = frame(across.x, 0., DESK.0 - across.x, down.y + LINE);
    assert_eq!(round(&layout), ("files", Some(above)));
    assert!(layout.focus(index(&layout, "chat")));
    let left = frame(0., 0., across.x + LINE, DESK.1);
    assert_eq!(round(&layout), ("chat", Some(left)));
    layout.over = 60.;
    let under_a_notice = frame(0., 0., across.x + LINE, DESK.1 - 60.);
    assert_eq!(round(&layout), ("chat", Some(under_a_notice)));
    layout.toggle_alone(index(&layout, "chat"));
    assert_eq!(round(&layout), ("chat", None), "it stands alone");
    layout.toggle_alone(index(&layout, "chat"));
    layout.desk = Some((500., DESK.1));
    assert_eq!(round(&layout), ("chat", None), "the others have no room");
}

#[test]
fn a_desk_too_small_for_its_split_shows_the_pane_with_the_keys() {
    let mut layout = pair();
    assert_eq!(layout.tabs(1), [1]);
    layout.desk = Some((500., 861.));
    assert_eq!(seen(&layout), [("files", frame(0., 0., 500., 861.))]);
    assert_eq!((layout.stands_alone(), layout.lines()), (None, vec![]));
    assert_eq!(layout.tabs(1), [0, 1]);
    layout.desk = Some(DESK);
    assert_eq!(seen(&layout), seen(&pair()));
}

#[test]
fn a_notice_over_the_desk_moves_no_panes_foot_and_undoes_no_split() {
    let mut layout = desk(&["chat"]);
    dropped(&mut layout, "files", "chat", Side::Bottom);
    dropped(&mut layout, "task", "files", Side::Right);
    layout.desk = Some((DESK.0, 2. * MIN_HEIGHT + LINE));
    let line = |layout: &Layout| layout.lines()[0].at.y;
    let (stood, between) = (seen(&layout), line(&layout));
    assert_eq!(stood.len(), 3, "it only just fits");
    layout.over = 60.;
    let under = seen(&layout);
    assert_eq!(under[0], ("chat", frame(0., 0., DESK.0, MIN_HEIGHT - 60.)));
    for ((program, was), (still, now)) in stood.iter().zip(&under).skip(1) {
        assert_eq!((program, was.x, was.w, was.h), (still, now.x, now.w, now.h));
        assert_eq!(was.y - 60., now.y);
    }
    assert_eq!(line(&layout), between - 60.);
}

#[test]
fn a_line_held_while_a_notice_stands_over_the_desk_goes_where_the_pointer_does() {
    let mut layout = desk(&["chat"]);
    dropped(&mut layout, "files", "chat", Side::Bottom);
    layout.over = 60.;
    layout.move_line(0, 300.);
    assert_eq!(layout.lines()[0].at.y, 300.);
    layout.over = 0.;
    assert_eq!(layout.lines()[0].at.y, 360.);
}

#[test]
fn opening_what_is_open_shows_it_where_it_stands_and_anything_else_opens_where_the_keys_are() {
    let mut layout = pair();
    assert!(layout.open("chat", Seat::Root));
    assert_eq!((programs(&layout).len(), front(&layout)), (2, "chat"));
    layout.open("task", Seat::Root);
    assert_eq!(programs(&layout), ["task", "files"]);
    layout.focus(index(&layout, "files"));
    layout.open("chat", Seat::Root);
    assert_eq!(programs(&layout), ["chat", "files"], "in task's place");
    assert_eq!(front(&layout), "chat");
    layout.close(layout.focused);
    assert_eq!(programs(&layout), ["task", "files"]);
}

#[test]
fn a_new_tab_stands_after_the_one_shown_and_one_opened_behind_after_them_all() {
    let mut layout = desk(&["chat", "files", "calendar"]);
    layout.focus(index(&layout, "chat"));
    layout.open("task", Seat::Root);
    assert_eq!(tabs(&layout), ["chat", "task", "files", "calendar"]);
    let asking = layout.panes[layout.focused].instance;
    layout.open_new("pages", None, Some(asking), false);
    assert_eq!(
        tabs(&layout),
        ["chat", "task", "files", "calendar", "pages"]
    );
    assert_eq!(front(&layout), "task");
    for to in ["pages", "files", "task"] {
        layout.focus(index(&layout, to));
        assert_eq!(seen(&layout), [(to, WHOLE)]);
        assert_eq!(
            tabs(&layout),
            ["chat", "task", "files", "calendar", "pages"],
            "none moves as another is shown"
        );
    }
}

#[test]
fn closing_a_window_shows_the_tab_before_it() {
    let mut layout = desk(&["chat", "files", "calendar"]);
    layout.focus(index(&layout, "files"));
    layout.open("task", Seat::Root);
    for next in ["files", "chat", "calendar"] {
        layout.close(layout.focused);
        assert_eq!(front(&layout), next);
    }
    let mut layout = desk(&["chat", "files", "calendar"]);
    layout.close(index(&layout, "chat"));
    assert_eq!(front(&layout), "calendar", "one behind takes no keys");
    assert_eq!(tabs(&layout), ["files", "calendar"]);
}

#[test]
fn the_keys_turn_the_tabs_of_a_place_and_go_from_place_to_place_where_it_has_one() {
    let mut layout = pair();
    layout.open("task", Seat::Root);
    assert_eq!(tabs(&layout), ["files", "task"]);
    for next in ["files", "task"] {
        assert!(layout.turn(true));
        assert_eq!(programs(&layout), ["chat", next]);
    }
    assert!(layout.turn_to_nth(0));
    assert_eq!(front(&layout), "files");
    assert!(!layout.turn_to_nth(2));
    assert_eq!(layout.nth(index(&layout, "task")), Some(1));
    assert_eq!(layout.nth(index(&layout, "chat")), None);
    assert!(layout.cycle(true));
    assert_eq!(front(&layout), "chat");
    assert_eq!(layout.nth(index(&layout, "files")), Some(1));
    assert!(layout.turn(true));
    assert_eq!(front(&layout), "files", "chat stands alone in its place");
}

#[test]
fn a_tab_let_go_over_its_own_pane_is_shown_there_and_at_a_side_of_it_stands_beside() {
    let mut layout = desk(&["chat", "files", "task"]);
    layout.put(index(&layout, "chat"), side_of(&layout, "task", None));
    assert_eq!(seen(&layout), [("chat", WHOLE)]);
    assert_eq!(tabs(&layout), ["chat", "files", "task"]);
    let beside = side_of(&layout, "chat", Some(Side::Right));
    layout.put(index(&layout, "task"), beside);
    assert_eq!(programs(&layout), ["chat", "task"]);
    layout.focus(index(&layout, "chat"));
    assert_eq!(tabs(&layout), ["chat", "files"]);
}

#[test]
fn opening_in_the_background_shows_nothing_new() {
    let mut layout = pair();
    let asking = layout.panes[0].instance;
    layout.open_new("task", None, Some(asking), false);
    assert_eq!(seen(&layout), seen(&pair()));
    assert_eq!(front(&layout), "files");
    layout.close(index(&layout, "chat"));
    assert_eq!(programs(&layout), ["task", "files"]);
}

/// `program` opened aside as the desk does it, onto the first pane that stands to the right.
fn aside(layout: &mut Layout, program: &'static str, item: &str) -> u64 {
    let there = layout.beside_the_front(Side::Right).first().copied();
    let onto = there.filter(|_| layout.shows_every_place());
    layout.open_aside(program, Some(item.into()), onto, MIN_WIDTH)
}

#[test]
fn what_opens_aside_stands_to_the_right_and_what_is_read_keeps_its_place_and_the_keys() {
    let mut layout = desk(&["pages", "chat"]);
    let files = aside(&mut layout, "files", "a-file");
    assert_eq!(seen(&layout), seen(&pair()));
    assert_eq!(front(&layout), "chat");
    assert_eq!(tabs(&layout), ["pages", "chat"]);
    let task = aside(&mut layout, "task", "a-task");
    assert_eq!(programs(&layout), ["chat", "task"], "no third place");
    assert_eq!((layout.panes.len(), front(&layout)), (4, "chat"));
    for (program, item, opened) in [("files", "a-file", files), ("task", "a-task", task)] {
        assert_eq!(
            aside(&mut layout, program, item),
            opened,
            "its tab is there"
        );
        assert_eq!(programs(&layout), ["chat", program]);
        assert_eq!((layout.panes.len(), front(&layout)), (4, "chat"));
    }
    aside(&mut layout, "files", "another-file");
    assert_eq!(layout.panes.len(), 5, "another thing of the same program");
    shares_the_desk(&layout);
}

#[test]
fn what_opens_aside_with_no_room_for_two_is_one_tab_behind_what_is_read() {
    let mut layout = desk(&["chat"]);
    layout.desk = Some((600., 861.));
    let opened = aside(&mut layout, "files", "a-file");
    assert_eq!(
        aside(&mut layout, "files", "a-file"),
        opened,
        "a double click"
    );
    assert_eq!((programs(&layout), front(&layout)), (vec!["chat"], "chat"));
    assert_eq!(tabs(&layout), ["chat", "files"]);
    aside(&mut layout, "task", "a-task");
    assert_eq!(tabs(&layout), ["chat", "files", "task"]);
}

#[test]
fn what_opens_aside_fills_a_desk_or_a_pane_that_shows_nothing() {
    let mut bare = desk(&[]);
    aside(&mut bare, "files", "a-file");
    assert_eq!(seen(&bare), [("files", WHOLE)]);
    let mut empty = desk(&[EMPTY]);
    aside(&mut empty, "files", "a-file");
    assert_eq!(
        (seen(&empty), empty.panes.len()),
        (vec![("files", WHOLE)], 1)
    );
    let mut beside = pair();
    beside.load(Content::Empty);
    beside.focus(index(&beside, "chat"));
    aside(&mut beside, "task", "a-task");
    assert_eq!(programs(&beside), ["chat", "task"]);
    assert_eq!(
        beside.panes.len(),
        2,
        "an empty pane on the right is filled"
    );
}

#[test]
fn what_opens_aside_of_a_pane_shown_alone_stands_where_both_are_seen() {
    let mut layout = pair();
    let chat = index(&layout, "chat");
    layout.focus(chat);
    layout.toggle_alone(chat);
    aside(&mut layout, "task", "a-task");
    assert_eq!(programs(&layout), ["chat", "task"]);
    assert_eq!(front(&layout), "chat");
}

#[test]
fn a_file_naming_panes_wrongly_still_holds_each_once() {
    let panes: Vec<Pane> = ["chat", "files", "task"].map(Pane::new).into();
    let ids: Vec<u64> = panes.iter().map(|pane| pane.instance).collect();
    let place = |held: &[u64]| Split::Place(held.to_vec().into());
    let parts = vec![
        (-1., place(&[ids[0], ids[0]])),
        (0., place(&[9_000_000])),
        (3., place(&[ids[1], ids[0]])),
    ];
    let split = Split::Shared(Axis::Across, parts);
    let layout = Layout::restored(panes, split, 2, false, Some(DESK));
    let places = layout.split().places().into_iter();
    let mut held: Vec<u64> = places.flat_map(Place::held).copied().collect();
    held.sort_unstable();
    assert_eq!(held, ids);
    shares_the_desk(&layout);
    assert_eq!(front(&layout), "task");
    assert!(programs(&layout).contains(&"task"));
}

#[test]
fn popout_and_popin_transfer_instance_and_add_a_window() {
    let mut source = Layout::default();
    source.another("chat");
    let original = source.panes[0].instance;
    let pane = source.close(0).unwrap();
    assert!(source.panes.is_empty());
    let mut destination = Layout::default();
    destination.popin(pane);
    assert_eq!(destination.panes[0].instance, original);
    for _ in 0..16 {
        destination.another("files");
    }
    destination.focus(1);
    let pane = Pane::new("chat");
    let incoming = pane.instance;
    destination.popin(pane);
    assert_eq!(destination.panes.len(), 18);
    assert_eq!(destination.panes[17].instance, incoming);
    assert_eq!(destination.focused, 17);
    assert!(destination.close(18).is_none());
}

#[test]
fn the_bar_fills_an_empty_window_focuses_an_open_one_else_opens_another() {
    let mut layout = Layout::default();
    layout.another(Content::Empty);
    let empty = layout.panes[0].instance;
    assert!(layout.open("chat", Seat::Root));
    assert_eq!(
        (layout.panes.len(), layout.panes[0].program()),
        (1, Some("chat"))
    );
    assert_ne!(layout.panes[0].instance, empty);
    assert!(layout.open("files", Seat::Root), "a window of its own");
    assert_eq!((layout.panes.len(), layout.focused), (2, 1), "and the keys");
    assert!(layout.open("chat", Seat::Root));
    assert_eq!((layout.panes.len(), layout.focused), (2, 0));
}

/// What a person opens by its name or its row fills the empty tab they are in. What a program asks for leaves
/// theirs alone.
#[test]
fn an_empty_pane_with_the_keys_takes_what_the_person_opens_and_nothing_else() {
    let with_an_empty_tab = || {
        let mut layout = Layout::default();
        layout.another("chat");
        let asking = layout.panes[0].instance;
        layout.another(Content::Empty);
        (layout, asking)
    };
    let (mut layout, _) = with_an_empty_tab();
    let opened = layout.open_new("task", Some("a-task".into()), None, true);
    assert_eq!((layout.panes.len(), layout.focused), (2, 1));
    assert_eq!(layout.panes[1].instance, opened);
    assert_eq!(layout.panes[1].opened_for.as_deref(), Some("a-task"));
    layout.open_new("task", None, None, true);
    assert_eq!(layout.panes.len(), 3, "an open window is not taken");

    for in_front in [true, false] {
        let (mut layout, asking) = with_an_empty_tab();
        layout.open_new("task", None, Some(asking), in_front);
        assert_eq!(layout.panes.len(), 3);
        assert!(layout.panes.iter().any(Pane::is_empty));
    }
    let (mut layout, _) = with_an_empty_tab();
    layout.open_new("task", None, None, false);
    assert_eq!(layout.panes.len(), 3, "behind");
}

#[test]
fn a_programs_root_takes_only_a_pane_showing_its_root_and_a_route_takes_any_of_its_panes() {
    for program in ["chat", "pages"] {
        let mut layout = Layout::default();
        layout.another(program);
        layout.panes[0].item = Some("an-item".into());
        layout.open(program, Seat::Root);
        assert_eq!(
            (layout.panes.len(), layout.focused),
            (2, 1),
            "{program}'s root opens beside its open item"
        );
        assert_eq!(layout.panes[1].item, None);
        layout.open(program, Seat::Root);
        assert_eq!(
            (layout.panes.len(), layout.focused),
            (2, 1),
            "{program}'s root shown already is focused, not opened twice"
        );
        layout.open(program, Seat::Any);
        assert_eq!(
            (layout.panes.len(), layout.focused),
            (2, 0),
            "a route still goes to {program}'s first pane"
        );
    }
}

#[test]
fn cycling_visits_every_window_and_back_returns() {
    let mut layout = desk(&["chat", "files", "calendar"]);
    let mut seen = vec![];
    for _ in 0..3 {
        assert!(layout.cycle(true));
        assert_eq!(layout.shown(), [layout.focused]);
        seen.push(layout.focused);
    }
    assert_eq!(seen, vec![0, 1, 2]);
    assert!(layout.cycle(false));
    assert_eq!(layout.focused, 1);
    assert!(layout.cycle(true));
    assert_eq!(layout.focused, 2);
    layout.close(layout.focused);
    assert_eq!(layout.panes.len(), 2);
    assert_eq!(layout.focused, 1, "the one beneath takes focus");
    layout.close(0);
    assert!(!layout.cycle(true), "one window has nowhere to go");
}

#[test]
fn cycling_a_split_goes_from_place_to_place() {
    let mut layout = pair();
    dropped(&mut layout, "task", "files", Side::Bottom);
    for (forward, next) in [
        (true, "chat"),
        (true, "files"),
        (false, "chat"),
        (false, "task"),
    ] {
        assert!(layout.cycle(forward));
        assert_eq!(front(&layout), next);
        assert_eq!(layout.shown().len(), 3);
    }
}

#[test]
fn a_pane_off_the_desk_covers_nothing_and_has_no_keys_and_is_back_in_front() {
    let mut layout = desk(&[HELP, "chat"]);
    assert!(layout.covered(0));
    layout.set_unread(true);
    assert!(!layout.covered(0));
    assert!(layout.covered(1));
    assert_eq!(layout.front(), Some(0), "what a key acts on");
    assert!(!layout.cycle(true), "one window is on the desk");
    layout.another(Content::Empty);
    assert_eq!(layout.panes.len(), 2, "nothing to find a program in");
    layout.set_unread(false);
    assert_eq!(layout.front(), Some(1), "chat is where it was");
    assert!(layout.covered(0));
}

#[test]
fn a_split_whose_programs_are_unread_is_there_once_they_are_read() {
    let mut layout = desk(&["chat"]);
    dropped(&mut layout, HELP, "chat", Side::Right);
    let split = seen(&layout);
    layout.set_unread(true);
    assert_eq!(seen(&layout), [(HELP, WHOLE)]);
    assert!(layout.lines().is_empty());
    layout.set_unread(false);
    assert_eq!(seen(&layout), split);
}

#[test]
fn a_window_raised_over_a_pane_off_the_desk_stays_raised() {
    let mut layout = desk(&[HELP, "chat"]);
    layout.set_unread(true);
    assert!(
        layout.focus(0),
        "the press counts, though Help was in front"
    );
    layout.set_unread(false);
    assert_eq!((layout.front(), layout.shown()), (Some(0), vec![0]));
    layout.close(0);
    layout.set_unread(true);
    assert_eq!(layout.front(), None, "a key acts on no window");
}

#[test]
fn a_title_is_set_once_and_empty_is_none() {
    let mut layout = pair();
    let instance = layout.panes[1].instance;
    assert!(layout.set_title(instance, Some("#general".into())));
    assert_eq!(layout.panes[1].title.as_deref(), Some("#general"));
    assert_eq!(layout.panes[0].title, None, "the other pane's own");
    assert!(
        !layout.set_title(instance, Some("#general".into())),
        "the same"
    );
    assert!(layout.set_title(instance, Some(String::new())));
    assert_eq!(layout.panes[1].title, None, "empty is none");
    assert!(!layout.set_title(instance, None));
    assert!(
        !layout.set_title(u64::MAX, Some("gone".into())),
        "no such pane"
    );
}

/// A layout with a pane just opened in it, handed a route or not.
fn just_opened(is_handed_a_route: bool) -> (Layout, u64) {
    let mut layout = Layout::default();
    let instance = layout.open_new("chat", None, None, true);
    if is_handed_a_route {
        layout.handed_a_route(instance);
    }
    (layout, instance)
}

fn name_is_out(layout: &Layout, instance: u64) -> bool {
    let pane = layout.panes.iter().find(|pane| pane.instance == instance);
    pane.expect("its pane").name_is_out()
}

#[test]
fn a_pane_sent_to_a_thing_goes_by_its_programs_name_only_once_no_other_is_coming() {
    let general = || Some("general".to_owned());
    for names_first in [true, false] {
        let (mut layout, pane) = just_opened(true);
        assert!(name_is_out(&layout, pane), "it is on its way");
        if names_first {
            layout.say_title(pane, String::new());
            layout.set_showing(pane, general());
        } else {
            layout.set_showing(pane, general());
            layout.say_title(pane, String::new());
        }
        layout.turned(pane);
        assert!(name_is_out(&layout, pane), "its item is asked for");
        layout.set_item(pane, general());
        layout.turned(pane);
        assert!(
            name_is_out(&layout, pane),
            "its view names things, and not this one yet"
        );
        layout.say_title(pane, "#general".into());
        layout.turned(pane);
        assert!(!name_is_out(&layout, pane), "it has its name");
        layout.say_title(pane, String::new());
        layout.set_showing(pane, Some("random".into()));
        layout.set_item(pane, Some("random".into()));
        layout.turned(pane);
        assert!(name_is_out(&layout, pane), "gone to another");
        layout.say_title(pane, "#random".into());
        layout.turned(pane);
        layout.say_title(pane, String::new());
        layout.set_showing(pane, Some(String::new()));
        layout.set_item(pane, Some(String::new()));
        layout.turned(pane);
        assert!(!name_is_out(&layout, pane), "gone home");
    }
}

#[test]
fn a_pane_whose_view_begins_anew_at_the_same_thing_goes_on_by_its_name() {
    let (mut layout, pane) = just_opened(true);
    let shown = |layout: &Layout| {
        let shown = layout.panes.iter().find(|shown| shown.instance == pane);
        shown.expect("its pane").title().map(str::to_owned)
    };
    let goes_to = |layout: &mut Layout, page: &str| {
        layout.set_showing(pane, Some(page.into()));
        layout.set_item(pane, Some(page.into()));
        layout.turned(pane);
    };
    layout.say_title(pane, "Untitled".into());
    for page in ["plans", "notes"] {
        goes_to(&mut layout, page);
        assert_eq!(shown(&layout).as_deref(), Some("Untitled"), "{page}");
    }
    layout.say_title(pane, String::new());
    for its_view in ["begins anew", "reads on"] {
        goes_to(&mut layout, "notes");
        assert_eq!(shown(&layout).as_deref(), Some("Untitled"), "{its_view}");
        assert!(!name_is_out(&layout, pane));
    }
    goes_to(&mut layout, "letters");
    assert_eq!(shown(&layout), None, "another thing's name isn't its own");
    assert!(name_is_out(&layout, pane));
}

#[test]
fn a_pane_at_no_thing_waits_for_no_name() {
    let (mut layout, home) = just_opened(false);
    assert!(!name_is_out(&layout, home), "its home has no other name");
    layout.say_title(home, String::new());
    layout.set_showing(home, Some(String::new()));
    layout.turned(home);
    assert!(!name_is_out(&layout, home));
    layout.handed_a_route(home);
    assert!(
        !name_is_out(&layout, home),
        "what stands there keeps its name until its view leaves it"
    );

    let (mut layout, unread) = just_opened(true);
    layout.say_title(unread, String::new());
    layout.set_showing(unread, Some("general".into()));
    layout.set_showing(unread, Some(String::new()));
    assert!(
        !name_is_out(&layout, unread),
        "gone home before it was named"
    );

    let (mut layout, list) = just_opened(true);
    layout.say_title(list, String::new());
    layout.set_showing(list, Some("drafts".into()));
    layout.set_item(list, Some(String::new()));
    layout.turned(list);
    assert!(
        !name_is_out(&layout, list),
        "a place of its view that is no item"
    );
}

#[test]
fn a_view_that_stands_whole_and_named_nothing_is_not_waited_for() {
    let (mut layout, silent) = just_opened(true);
    layout.came(silent);
    assert!(!name_is_out(&layout, silent));

    let (mut layout, names) = just_opened(true);
    layout.say_title(names, String::new());
    layout.came(names);
    assert!(
        name_is_out(&layout, names),
        "its view names things, and not this one yet"
    );
}

#[test]
fn a_pane_whose_view_stopped_goes_by_its_programs_name() {
    let (mut layout, never_came) = just_opened(true);
    layout.stopped(never_came);
    assert!(!name_is_out(&layout, never_came));

    let (mut layout, names) = just_opened(true);
    layout.say_title(names, String::new());
    assert!(name_is_out(&layout, names), "its name may still come");
    layout.stopped(names);
    assert!(!name_is_out(&layout, names), "none is there to say it");

    let (mut layout, stood) = just_opened(true);
    layout.say_title(stood, String::new());
    layout.set_showing(stood, Some("general".into()));
    layout.set_item(stood, Some("general".into()));
    layout.say_title(stood, "#general".into());
    layout.turned(stood);
    layout.say_title(stood, String::new());
    layout.set_showing(stood, Some("random".into()));
    layout.set_item(stood, Some("random".into()));
    layout.turned(stood);
    assert!(name_is_out(&layout, stood), "gone to another");
    layout.stopped(stood);
    assert!(!name_is_out(&layout, stood), "stopped on its way there");

    let (mut layout, empty) = just_opened(false);
    layout.stopped(empty);
    layout.handed_a_route(empty);
    assert!(
        !name_is_out(&layout, empty),
        "a link into it leaves its words, and their name"
    );
}

#[test]
fn a_name_waits_unsaid_for_the_item_it_is_of_and_a_view_that_names_nothing_is_not_waited_for() {
    let (mut layout, names) = just_opened(true);
    layout.set_showing(names, Some("7".into()));
    layout.say_title(names, "Seven".into());
    layout.turned(names);
    assert!(
        name_is_out(&layout, names),
        "said, and its item is still asked for"
    );
    layout.set_item(names, Some("7".into()));
    layout.turned(names);
    assert!(!name_is_out(&layout, names));

    let (mut layout, silent) = just_opened(true);
    layout.set_showing(silent, Some("7".into()));
    layout.turned(silent);
    assert!(
        !name_is_out(&layout, silent),
        "it is there and says no name"
    );
}

#[test]
fn a_window_keeps_its_text_size_as_another_view_loads_into_it() {
    let mut layout = Layout::default();
    layout.load("chat");
    let instance = layout.panes[0].instance;
    let size = Some(TextSize::of_points(Some(21)));
    assert!(layout.set_text_size(instance, size));
    assert!(!layout.set_text_size(instance, size), "unchanged");
    layout.load("files");
    assert_eq!(layout.panes[0].program(), Some("files"));
    assert_eq!(layout.panes[0].text_size, size);
    layout.another("chat");
    assert_eq!(
        layout.panes[1].text_size, None,
        "a new window starts at every window's size"
    );
}

#[test]
fn a_pane_holds_what_it_was_opened_for_until_its_view_goes_elsewhere() {
    let mut layout = Layout::default();
    let instance = layout.open_new("chat", Some("general".into()), None, true);
    let holds = |layout: &Layout, item: &str| layout.panes.iter().any(|p| p.holds("chat", item));
    assert!(holds(&layout, "general"), "its view has said nothing yet");
    assert!(!holds(&layout, "random"));
    assert!(!layout.panes[0].holds("files", "general"));
    assert!(!Seat::Root.takes(&layout.panes[0], "chat".into()));
    layout.set_showing(instance, Some("general/1".into()));
    assert!(holds(&layout, "general"), "its place's item is still asked");
    layout.set_item(instance, Some("general".into()));
    assert!(holds(&layout, "general"));
    layout.set_showing(instance, Some("random".into()));
    assert!(!holds(&layout, "general"), "the view went elsewhere");
    layout.set_item(instance, Some("random".into()));
    assert!(holds(&layout, "random"));
    layout.set_showing(instance, None);
    assert!(Seat::Root.takes(&layout.panes[0], "chat".into()));
}

#[test]
fn a_new_item_leaves_a_root_in_another_place_alone_even_with_a_single_strip() {
    let mut layout = pair();
    let root = layout.panes[0].instance;
    dropped(&mut layout, "pages", "files", Side::Bottom);
    let pages = layout.front_pane().unwrap().instance;
    layout.toggle_alone(index(&layout, "pages"));
    assert!(layout.alone());
    layout.open("chat", Seat::Item("general"));
    let opened = layout.front_pane().unwrap();
    assert!(opened.holds("chat", "general"));
    assert!(layout.split.place(pages).unwrap().holds(opened.instance));
    layout.open("chat", Seat::Root);
    assert_eq!(layout.front_pane().unwrap().instance, root);
    assert_eq!(layout.front_pane().unwrap().item(), None);
}

#[test]
fn an_item_opens_where_the_keys_are_taking_a_local_root_or_empty_tab() {
    let mut layout = desk(&["list"]);
    let list = layout.front_pane().unwrap().instance;
    let first = aside(&mut layout, "documents", "first");
    layout.open("documents", Seat::Item("second"));
    assert_eq!(programs(&layout), ["documents", "documents"]);
    assert_eq!(tabs(&layout), ["list", "documents"]);
    assert_eq!(layout.front_pane().unwrap().item(), Some("second"));
    assert_eq!(
        layout.panes[layout.index_of(first).unwrap()].item(),
        Some("first")
    );
    layout.open("documents", Seat::Root);
    let root = layout.front_pane().unwrap().instance;
    layout.focus(layout.index_of(list).unwrap());
    layout.open("documents", Seat::Item("third"));
    assert_eq!(layout.front_pane().unwrap().instance, root);
    assert_eq!(layout.front_pane().unwrap().item(), Some("third"));
    layout.open("documents", Seat::Item("fourth"));
    assert_ne!(layout.front_pane().unwrap().instance, root);
    layout.another(Content::Empty);
    let count = layout.panes.len();
    layout.open("documents", Seat::Item("fifth"));
    assert_eq!(layout.panes.len(), count);
    let fifth = layout.front_pane().unwrap();
    assert_eq!(fifth.item(), Some("fifth"));
    layout.set_item(fifth.instance, Some(String::new()));
    assert_eq!(layout.front_pane().unwrap().item(), None);
}
