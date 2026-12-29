//! Two views of one window that both move the keys, as a room and the conversation framed in it, or
//! the sidebar and the page its menu opens a dialog in: the later has them, whether it answers before
//! the window drew the earlier one's frame or some frames after.
use super::keyboard::{button, focus_on, line, page, two_frames};
use super::*;
use gpui_kit::InteractiveElement as _;

/// The frames of the window between the answers of the two. The app draws once more as an answer
/// lands, so with none the two land in one update, ahead of any draw.
const FRAMES_BETWEEN: [Option<usize>; 4] = [None, Some(0), Some(1), Some(4)];

struct Beside {
    seats: [Entity<Seat>; 2],
    homes: [gpui_kit::FocusHandle; 2],
}

impl Render for Beside {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let half = |(seat, home): (&Entity<Seat>, &gpui_kit::FocusHandle)| {
            (div().flex_1().h_full().track_focus(home)).children(seat.read(cx).tree())
        };
        let halves: Vec<_> = self.seats.iter().zip(&self.homes).map(half).collect();
        div().size_full().flex().children(halves)
    }
}

/// Two seats side by side, the keys free in both, each view answering its two frames in order.
fn beside(
    cx: &mut TestAppContext,
    programs: [&'static str; 2],
    frames: [[wire::Frame; 2]; 2],
) -> (Entity<Beside>, [Entity<Seat>; 2], VisualTestContext) {
    let network = crate::runtime::Network::new();
    for (program, frames) in programs.into_iter().zip(&frames) {
        answers_in_order(&network, program, frames);
    }
    let window = cx.open_window(size(px(400.), px(300.)), |window, cx| {
        let seats = programs.map(|program| {
            let seat = cx.new(|cx| Seat::on(network.clone(), program, instance(), cx));
            seat.update(cx, |seat, cx| {
                seat.set_keys_free(true, cx);
                seat.place(window.window_handle(), Some((200., 300.)), true, cx);
            });
            cx.observe(&seat, |_, _, cx| cx.notify()).detach();
            seat
        });
        let homes = [cx.focus_handle(), cx.focus_handle()];
        Beside { seats, homes }
    });
    let root = window.root(cx).unwrap();
    let seats = root.read_with(cx, |beside, _| beside.seats.clone());
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    native.update(|window, _| window.activate_window());
    two_frames(&mut native);
    (root, seats, native)
}

/// The next frame of the view in `seat` lands, with what it asks of the keys, as a seat that was
/// woken takes it in: outside its window.
fn answers(
    seat: &Entity<Seat>,
    asks: Option<wire::WidgetCommand>,
    native: &VisualTestContext,
) -> impl FnOnce(&mut gpui_kit::App) + use<> {
    let (seat, mounted) = (seat.clone(), mounted_of(seat, native));
    move |cx| {
        pressed(&mounted);
        if let Slot::Ready(view) = &mut lock(&mounted).slot {
            view.widget_commands.extend(asks.map(|asks| (7, asks)));
        }
        seat.update(cx, |seat, cx| seat.turn(cx));
    }
}

fn has_the_keys(seat: &Entity<Seat>, field: &str, native: &mut VisualTestContext) -> bool {
    native.update(|window, cx| {
        let tree = seat.read(cx).tree().expect("the view is drawn");
        let line = tree.read(cx).line_for_test(field);
        line.is_some_and(|line| {
            gpui_kit::Focusable::focus_handle(line.read(cx), cx).is_focused(window)
        })
    })
}

/// The first view gives the keys to a container of its own, then the second brings `opens`.
fn the_later_has_the_keys(
    cx: &mut TestAppContext,
    programs: [&'static str; 2],
    opens: wire::Frame,
    asks: Option<wire::WidgetCommand>,
) {
    cx.update(gpui_kit::init);
    for between in FRAMES_BETWEEN {
        let own = || page(vec![line("own", "", 11), button()]);
        let before = page(vec![button()]);
        let frames = [[own(), own()], [before, opens.clone()]];
        let (_, [earlier, later], mut native) = beside(cx, programs, frames);
        let frames = |native: &mut VisualTestContext, count| {
            for _ in 0..count {
                next_frame(native);
                draw_now(native);
            }
        };
        let first = answers(&earlier, Some(focus_on("opens")), &native);
        let second = answers(&later, asks.clone(), &native);
        match between {
            None => native.cx.update(|cx| {
                first(cx);
                second(cx);
            }),
            Some(count) => {
                native.cx.update(first);
                native.run_until_parked();
                frames(&mut native, count);
                native.cx.update(second);
            }
        }
        native.run_until_parked();
        frames(&mut native, 4);
        assert!(
            has_the_keys(&later, "new", &mut native),
            "the earlier view took the keys back, with {between:?} frames between the two"
        );
    }
}

/// Reply in thread: the room gives the keys to the pane it opens, and the conversation framed in
/// that pane to its field.
#[gpui_kit::test]
fn a_field_a_later_view_asks_the_keys_for_keeps_them(cx: &mut TestAppContext) {
    let programs = ["keys-room", "keys-thread"];
    let opens = page(vec![line("new", "", 12)]);
    the_later_has_the_keys(cx, programs, opens, Some(focus_on("new")));
}

/// New chat: the sidebar gives the keys to its list as its menu closes, and chat opens a dialog,
/// which takes them itself.
#[gpui_kit::test]
fn a_dialog_a_later_view_opens_keeps_the_keys(cx: &mut TestAppContext) {
    let dialog = wire::Node::Overlay {
        id: wire::ElementIdWire::Name("create".into()),
        label: Some("Create a channel".into()),
        on_dismiss: None,
        children: vec![button(), line("new", "", 12)],
        style: crate::render::test_style(div().size_full().style().clone()),
    };
    let programs = ["keys-sidebar", "keys-chat"];
    the_later_has_the_keys(cx, programs, page(vec![dialog]), None);
}

/// The sidebar's view may move the keys while they are in it, and its layer says so as the window is
/// drawn: a press that brings them there may be answered before that, and so may one that takes them
/// to a pane.
#[gpui_kit::test]
fn a_view_that_moves_the_keys_from_its_home_alone_is_judged_by_where_they_are(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let programs = ["keys-home", "keys-abroad"];
    let shown = |own| page(vec![line(own, "", 11), button()]);
    for is_at_home in [true, false] {
        let frames = [[shown("own"), shown("own")], [shown("new"), shown("new")]];
        let (root, [sidebar, pane], mut native) = beside(cx, programs, frames);
        let from = match is_at_home {
            true => &sidebar,
            false => &pane,
        };
        native
            .cx
            .update(answers(from, Some(focus_on("opens")), &native));
        two_frames(&mut native);
        let home = root.read_with(&native, |beside, _| beside.homes[0].clone());
        let as_last_drawn = !is_at_home;
        sidebar.update(&mut native, |seat, cx| {
            seat.set_keys_free_in(Some(home.into()), as_last_drawn, cx)
        });
        native
            .cx
            .update(answers(&sidebar, Some(focus_on("own")), &native));
        two_frames(&mut native);
        assert_eq!(has_the_keys(&sidebar, "own", &mut native), is_at_home);
    }
}
