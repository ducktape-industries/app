//! What a person asked of a view goes out whatever becomes of its screen: a chain of asks (a post is read, sealed and sent,
//! each step begun by the answer to the one before) cut at each of its steps, by every way a screen goes.
use super::*;
use crate::runtime::{Intent, Settled, Turn};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
enum Goes {
    /// Another place is shown in its frame's stead.
    OutOfSight,
    /// Its window stands behind another, which nothing draws.
    Behind,
    Closed,
}

struct Page {
    network: Arc<crate::runtime::Network>,
    seat: Entity<Seat>,
    mounted: Arc<Mutex<Mounted>>,
    pump: Pump,
    native: VisualTestContext,
    asked: Rc<RefCell<Vec<String>>>,
    settled: Rc<Cell<usize>>,
    _heard: [Subscription; 2],
}

/// The view's tick that asks `title` of the app, which stands for the op a chain ends in.
fn sends(title: &str) -> wire::Frame {
    wire::Frame {
        requests: vec![wire::Request {
            id: 5,
            kind: "host.title".into(),
            payload: wire::encode(&title.to_owned()),
        }],
        ..keyed("sent")
    }
}

impl Page {
    fn open(cx: &mut TestAppContext, program: &'static str, frames: &[wire::Frame]) -> Self {
        Self::open_in(cx, program, frames, true)
    }

    fn open_in(
        cx: &mut TestAppContext,
        program: &'static str,
        frames: &[wire::Frame],
        is_in_front: bool,
    ) -> Self {
        let network = crate::runtime::Network::new();
        lock(&network.connection).chain = format!("{program}-net");
        let pump = answers_in_order(&network, program, frames);
        let (seat, _, mut native) = in_a_window(&network, cx, program, false, is_in_front);
        draw_now(&mut native);
        let mounted = mounted_of(&seat, &native);
        declares(&mounted, "host.title");
        let asked = Rc::new(RefCell::new(Vec::new()));
        let settled = Rc::new(Cell::new(0));
        let (hears, ends) = (asked.clone(), settled.clone());
        let heard = native.update(|_, cx| {
            [
                cx.subscribe(&seat, move |_, Turn(intents), _| {
                    hears.borrow_mut().extend(titles(intents));
                }),
                cx.subscribe(&seat, move |_, _: &Settled, _| ends.set(ends.get() + 1)),
            ]
        });
        Self {
            network,
            seat,
            mounted,
            pump,
            native,
            asked,
            settled,
            _heard: heard,
        }
    }

    /// What `id` hears of the request the view has out: words on the way, and the answer, which is `done`.
    fn asks(&self, id: u64) -> impl Fn(crate::runtime::kernel::Answer, bool) + use<> {
        with_view(&self.mounted, |view| {
            crate::runtime::kernel::asked_at_length_for_test(view, id)
        })
    }

    fn goes(&mut self, how: Goes) {
        let last = self.native.update(|window, cx| {
            self.seat.update(cx, |seat, cx| match how {
                Goes::OutOfSight => {
                    seat.show_in_its_frame(false, cx);
                    Vec::new()
                }
                Goes::Behind => {
                    seat.place(window.window_handle(), Some((400., 300.)), false, cx);
                    Vec::new()
                }
                Goes::Closed => seat.hide(cx),
            })
        });
        self.asked.borrow_mut().extend(titles(&last));
        self.native.run_until_parked();
    }

    fn is_over(&self) -> bool {
        self.seat.read_with(&self.native, |seat, _| seat.is_over())
    }
}

fn with_view<R>(
    mounted: &Arc<Mutex<Mounted>>,
    then: impl FnOnce(&mut crate::runtime::View) -> R,
) -> R {
    match &mut lock(mounted).slot {
        Slot::Ready(view) => then(view),
        _ => panic!("not seated"),
    }
}

fn declares(mounted: &Arc<Mutex<Mounted>>, kind: &str) {
    let (capability, _) = wire::methods::Capability::of_kind(kind).expect("a kind of the host's");
    with_view(mounted, |view| view.listing.capabilities.push(capability));
}

fn titles(intents: &[Intent]) -> Vec<String> {
    let title = |intent: &Intent| match intent {
        Intent::Title(title) => Some(title.clone()),
        _ => None,
    };
    intents.iter().filter_map(title).collect()
}

/// A person presses Send in a view that asks twice before it sends, each ask telling how far it is before it is answered (a
/// file goes up). Its screen goes at `step`: while the press is being taken, or before one of those words. No window is drawn
/// from there on.
fn sent_though_its_screen(cx: &mut TestAppContext, how: Goes, step: usize) {
    for is_in_front in [true, false] {
        sent_from_its_window(cx, how, step, is_in_front);
    }
}

/// The window a person presses in is not always the one in front: with no window manager, none is.
fn sent_from_its_window(cx: &mut TestAppContext, how: Goes, step: usize, is_in_front: bool) {
    let stands = if is_in_front { "front" } else { "behind" };
    let case = format!("going-on-{how:?}-{step}-{stands}").to_lowercase();
    let frames = [
        keyed("page"),
        keyed("reads"),
        keyed("reads on"),
        keyed("seals"),
        keyed("seals on"),
        sends("a post"),
        keyed("done"),
    ];
    let program = crate::runtime::intern(&case);
    let mut page = Page::open_in(cx, program, &frames, is_in_front);
    let asks = [page.asks(90), page.asks(91)];
    let words = (asks.iter()).flat_map(|says| [(says, false), (says, true)]);
    page.pump.hold();
    presses(&page.seat, &mut page.native);
    assert_eq!(page.pump.held_kinds(), ["Frame"], "{case}: not pressed");
    if step == 0 {
        page.goes(how);
    }
    page.pump.at_once();
    page.pump.release_all();
    page.native.run_until_parked();
    for (nth, (says, done)) in (1..).zip(words) {
        match step.cmp(&nth) {
            Ordering::Equal => page.goes(how),
            Ordering::Greater => draw_now(&mut page.native),
            Ordering::Less => {}
        }
        assert!(!page.is_over(), "{case}: it ended with an answer to come");
        assert!(page.asked.borrow().is_empty(), "{case}: it went too soon");
        says(Ok(Vec::new()), done);
        page.native.run_until_parked();
    }
    assert_eq!(*page.asked.borrow(), ["a post"], "{case}");
    let ends = matches!(how, Goes::Closed);
    assert_eq!(page.is_over(), ends, "{case}");
    assert_eq!(page.settled.get(), usize::from(ends), "{case}");
}

#[gpui_kit::test]
fn a_post_goes_once_though_its_conversation_is_covered(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for step in 0..5 {
        sent_though_its_screen(cx, Goes::OutOfSight, step);
    }
}

#[gpui_kit::test]
fn a_post_goes_once_though_its_window_stands_behind_another(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for step in 0..5 {
        sent_though_its_screen(cx, Goes::Behind, step);
    }
}

#[gpui_kit::test]
fn a_post_goes_once_though_its_pane_closed(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for step in 0..5 {
        sent_though_its_screen(cx, Goes::Closed, step);
    }
}

#[gpui_kit::test]
fn a_press_not_yet_taken_as_its_pane_closes_is_taken(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let frames = [keyed("page"), sends("a post"), keyed("done")];
    let mut page = Page::open(cx, "going-on-untaken", &frames);
    page.pump.hold();
    pressed(&page.mounted);
    page.goes(Goes::Closed);
    assert_eq!(page.pump.held_kinds(), ["Frame"], "the press was let go of");
    page.pump.at_once();
    page.pump.release_all();
    page.native.run_until_parked();
    assert_eq!(*page.asked.borrow(), ["a post"]);
    assert!(page.is_over());
}

/// The tick a press began lands once its pane is gone, and asks for what only an open one has.
#[gpui_kit::test]
fn what_is_for_an_open_pane_does_not_begin_once_it_closed(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let pick = wire::encode(&wire::methods::Pick { multiple: false });
    for (kind, payload) in [
        ("file.pick", pick),
        ("slot.create", Vec::new()),
        ("live.subscribe", Vec::new()),
        ("session.watch", Vec::new()),
    ] {
        let case = format!("going-on-{kind}").replace('.', "-");
        let asks = wire::Frame {
            requests: vec![wire::Request {
                id: 5,
                kind: kind.into(),
                payload,
            }],
            ..keyed("asks")
        };
        let frames = [keyed("page"), asks, keyed("told")];
        let mut page = Page::open(cx, crate::runtime::intern(&case), &frames);
        declares(&page.mounted, kind);
        page.pump.hold();
        presses(&page.seat, &mut page.native);
        page.goes(Goes::Closed);
        page.pump.at_once();
        page.pump.release_all();
        page.native.run_until_parked();
        let is_refused = |event: &wire::Event| match event {
            wire::Event::Response { id: 5, result, .. } => (result.as_ref())
                .is_err_and(|why| why.code == wire::methods::refusal::REQUEST_CLOSED),
            _ => false,
        };
        let heard = with_view(&page.mounted, |view| {
            view.ticked_with.iter().flatten().any(is_refused)
        });
        assert!(heard, "{kind}: a closed pane's view was not told so");
        assert!(page.is_over(), "{kind}: it holds the seat");
    }
}

#[gpui_kit::test]
fn what_an_open_pane_waits_for_ends_as_it_closes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut page = Page::open(cx, "going-on-picked", &five_trees());
    let _picked = page.asks(90);
    with_view(&page.mounted, |view| view.asked_for_its_pane.insert(90));
    page.goes(Goes::Closed);
    assert!(page.is_over(), "nobody is there to pick anything");
}

/// A view that keeps what a person wrote in its state alone has the next pane at its place start with it, though it is not
/// done; one that keeps it elsewhere leaves its state once it is.
#[gpui_kit::test]
fn a_closed_panes_words_are_there_while_its_view_goes_on(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    crate::runtime::left::a_key_every_test_shares();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    for (wire, are_in_its_state_alone) in [("94", true), ("95", false)] {
        let program = crate::runtime::intern(&format!("going-on-words-{wire}"));
        let mut page = Page::open(cx, program, &[keyed("page"), keyed("told")]);
        with_view(&page.mounted, |view| view.listing.wire = wire.into());
        let says = page.asks(90);
        page.goes(Goes::Closed);
        assert!(!page.is_over(), "{wire}");
        let on = lock(&page.network.connection).clone();
        let found = || {
            let found = crate::runtime::left::found(&on, program, 999, &None);
            futures::executor::block_on(found)
        };
        let meanwhile = found();
        assert_eq!(meanwhile.is_some(), are_in_its_state_alone, "{wire}");
        if let Some(left) = meanwhile {
            left.taken_up();
        }
        says(Ok(Vec::new()), true);
        page.native.run_until_parked();
        assert!(page.is_over(), "{wire}");
        assert_eq!(
            found().is_none(),
            are_in_its_state_alone,
            "{wire}: once done"
        );
    }
    crate::contract::testing::snapshot_to_disk_for_test(false);
}

/// What comes by itself has an unseen view do nothing: news alone would have one ask on for as long as it came.
#[gpui_kit::test]
fn an_unseen_view_hears_its_news_once_it_is_seen_again(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut page = Page::open(cx, "going-on-news", &five_trees());
    let news = with_view(&page.mounted, |view| {
        crate::runtime::kernel::follows_for_test(view, 90)
    });
    news(Ok(vec![1]));
    page.native.run_until_parked();
    draw_now(&mut page.native);
    let ticks = || with_view(&page.mounted, |view| view.ticks);
    assert_eq!(ticks(), 2, "in sight it hears what it follows");
    page.goes(Goes::OutOfSight);
    news(Ok(vec![2]));
    page.native.run_until_parked();
    let ticks = || with_view(&page.mounted, |view| view.ticks);
    assert_eq!(ticks(), 2, "out of sight its news waits");
    let show = |seat: &mut Seat, cx: &mut gpui_kit::Context<Seat>| {
        seat.show_in_its_frame(true, cx);
    };
    page.native.update(|_, cx| page.seat.update(cx, show));
    page.native.run_until_parked();
    let heard = with_view(&page.mounted, |view| view.ticked_with.last().cloned());
    let came = wire::Event::Response {
        id: 90,
        result: Ok(vec![2]),
        done: false,
    };
    let heard = heard.expect("it ticked");
    assert!(heard.contains(&came), "seen again, it hears it");
}

#[gpui_kit::test]
fn a_view_that_only_follows_something_ends_as_its_pane_closes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut page = Page::open(cx, "going-on-feed", &five_trees());
    let news = with_view(&page.mounted, |view| {
        crate::runtime::kernel::follows_for_test(view, 90)
    });
    news(Ok(vec![1]));
    page.native.run_until_parked();
    draw_now(&mut page.native);
    let last = page
        .native
        .update(|_, cx| page.seat.update(cx, |seat, cx| seat.hide(cx)));
    assert!(last.is_empty());
    assert!(page.is_over(), "nothing was asked of it");
}

#[cfg(feature = "door")]
#[gpui_kit::test]
fn a_closed_panes_view_goes_back_once_it_is_done_though_its_seat_is_held(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "going-on-goes-back";
    let frames = [keyed("page"), keyed("done")];
    let (seats, seat, mut native, _pump) = placed_by_seats(&network, cx, PROGRAM, &frames);
    draw_now(&mut native);
    let answer = with_view(&mounted_of(&seat, &native), |view| {
        crate::runtime::kernel::asked_for_test(view, 90)
    });
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    let is_its_own = || lock(&network.seats).contains_key(&(PROGRAM, instance));
    native.update(|_, cx| seats.update(cx, |seats, cx| seats.keep(|_| false, cx)));
    native.run_until_parked();
    assert!(is_its_own(), "its view goes on with what was asked of it");
    answer(Ok(Vec::new()));
    native.run_until_parked();
    assert!(seat.read_with(&native, |seat, _| seat.is_over()));
    assert!(!is_its_own(), "a seat with nothing to do holds its view");
}

/// The session's seats hold a closed pane's view until it is done, and hear of it what concerns the person alone.
#[cfg(feature = "door")]
#[gpui_kit::test]
fn a_closed_panes_seat_is_held_until_its_post_went(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let frames = [keyed("page"), keyed("seals"), keyed("done")];
    let (seats, seat, mut native, _pump) = placed_by_seats(&network, cx, "going-on-held", &frames);
    draw_now(&mut native);
    let (instance, mounted) = (
        seat.read_with(&native, |seat, _| seat.instance()),
        mounted_of(&seat, &native),
    );
    let answer = with_view(&mounted, |view| {
        crate::runtime::kernel::asked_for_test(view, 90)
    });
    let held = seat.downgrade();
    drop(seat);
    native.update(|window, cx| {
        seats.update(cx, |seats, cx| seats.keep(|_| false, cx));
        window.remove_window();
    });
    native.run_until_parked();
    assert!(
        seats
            .read_with(&native, |seats, _| seats.seat(instance))
            .is_none(),
        "its pane has no seat"
    );
    assert!(held.upgrade().is_some(), "its post was let go of");
    answer(Ok(Vec::new()));
    native.run_until_parked();
    let is_the_answer = |event: &wire::Event| matches!(event, wire::Event::Response { id: 90, .. });
    let heard = with_view(&mounted, |view| {
        view.ticked_with.iter().flatten().any(is_the_answer)
    });
    assert!(heard, "the view did not hear the answer");
    assert!(held.upgrade().is_none(), "it is held with nothing to do");
}
