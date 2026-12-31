//! A view that nobody sees starts over, and takes newer code, as it is next seen; what tells of the others, and one that
//! died, do at once.
use super::super::first_frame_tests::frames_wat;
use super::*;
use view_wire::methods::OverAll;

struct Covered {
    seat: Entity<Seat>,
    native: VisualTestContext,
    mounted: Arc<Mutex<Mounted>>,
    drawn: Arc<()>,
}

impl Covered {
    fn is_replaced(&mut self) -> bool {
        self.native.run_until_parked();
        draw_now(&mut self.native);
        !Arc::ptr_eq(&drawn_view(&self.mounted), &self.drawn)
    }

    fn follows_again(&self) -> bool {
        match &lock(&self.mounted).slot {
            Slot::Ready(view) => *view.stays_current.borrow(),
            _ => panic!("not seated"),
        }
    }
}

fn starts_over_out_of_sight(
    network: &Arc<crate::runtime::Network>,
    program: &'static str,
    over_all: OverAll,
    cx: &mut TestAppContext,
) -> Covered {
    let (seat, mut native, mounted, _pump, runner, drawn) = swappable(network, cx, program);
    native.update(|_, cx| {
        seat.update(cx, |seat, cx| {
            let placed = Placed {
                over_all,
                ..seat.placed()
            };
            seat.set_placed(placed, cx);
        });
    });
    let same = seated_as_a_load_seats_it(&mounted);
    hidden(&seat, true, &mut native);
    park_swap(network, &mounted, program, &runner, same);
    Covered {
        seat,
        native,
        mounted,
        drawn,
    }
}

#[gpui_kit::test]
fn a_view_out_of_sight_starts_over_as_it_is_next_seen(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let mut covered = starts_over_out_of_sight(&network, "at-rest-covered", OverAll::Nowhere, cx);
    assert!(!covered.is_replaced());
    assert!(!covered.follows_again());
    hidden(&covered.seat, false, &mut covered.native);
    assert!(covered.is_replaced());
    assert!(covered.follows_again());
    let locked = lock(&covered.mounted);
    assert!(locked.swap.is_none() && locked.step.is_none() && locked.retry.is_none());
}

#[gpui_kit::test]
fn the_sidebar_starts_over_at_once_wherever_it_is(cx: &mut TestAppContext) {
    const PROGRAM: &str = "at-rest-sidebar";
    let network = crate::runtime::Network::new();
    let roster = network.roster();
    roster.bind(Some(::abi::Roles::from_iter([(
        crate::runtime::slot::ROLE,
        PROGRAM,
    )])));
    roster.list_for_test(crate::backend::views::Program {
        name: PROGRAM.into(),
        code: ::abi::BlobId::Sha256([0x34; 32]),
        bare: false,
    });
    let mut covered = starts_over_out_of_sight(&network, PROGRAM, OverAll::Nowhere, cx);
    assert!(covered.is_replaced());
    assert!(covered.follows_again());
}

#[gpui_kit::test]
fn the_view_over_every_screen_starts_over_at_once_with_nothing_up(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    let over_all = OverAll::Here { calls: 0 };
    let mut covered = starts_over_out_of_sight(&network, "at-rest-over-all", over_all, cx);
    assert!(covered.is_replaced());
    assert!(covered.follows_again());
}

#[gpui_kit::test]
fn a_view_that_died_out_of_sight_is_replaced_there(cx: &mut TestAppContext) {
    const PROGRAM: &str = "at-rest-dead";
    let network = crate::runtime::Network::new();
    crate::contract::testing::revives_for_test(true);
    let (seat, mut native, mounted, pump, runner, drawn) = swappable(&network, cx, PROGRAM);
    let new = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[keyed("new")]));
    hidden(&seat, true, &mut native);
    pump.hold();
    match &mut lock(&mounted).slot {
        Slot::Ready(view) => view.pending.push(wire::Event::Theme {
            dark: true,
            colours: Vec::new(),
            strong: None,
        }),
        _ => panic!("not seated"),
    }
    native.update(|_, cx| seat.update(cx, |seat, cx| seat.turn(cx)));
    native.run_until_parked();
    assert_eq!(pump.held_kinds(), ["Frame"]);
    park_swap(&network, &mounted, PROGRAM, &runner, new);
    pump.die();
    let mut covered = Covered {
        seat,
        native,
        mounted,
        drawn,
    };
    let is_replaced = covered.is_replaced();
    crate::contract::testing::revives_for_test(false);
    assert!(is_replaced);
    assert!(!covered.follows_again());
}
