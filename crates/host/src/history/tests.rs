use super::*;

fn linked(window: &mut History, seat: u64, place: &[u8]) {
    window.arrive(seat, Arrival::Link);
    window.visit(seat, place.to_vec());
}

fn standing(window: &mut History, seat: u64, place: &[u8]) {
    window.arrive(seat, Arrival::Front);
    window.replace(seat, place.to_vec());
}

#[test]
fn links_cross_seats_and_back_does_not_add_another_visit() {
    let mut window = History::default();
    let mut other = History::default();
    standing(&mut other, 1, b"unrelated");
    standing(&mut window, 1, b"document");
    linked(&mut window, 2, b"room/17");
    window.visit(2, b"room/17".to_vec());
    linked(&mut window, 3, b"task");
    assert_eq!(window.ahead(), Ahead::Seat(2));
    assert_eq!(window.back(), Return::Focus(2));
    assert_eq!(window.back(), Return::Focus(1));
    assert_eq!(window.current(), Some(1));
    assert_eq!(other.current(), Some(1));
    assert_eq!(other.ahead(), Ahead::Root);
}

#[test]
fn a_seat_a_link_moved_returns_to_the_place_it_was_left_at() {
    let mut window = History::default();
    standing(&mut window, 1, b"room/17");
    linked(&mut window, 2, b"document");
    linked(&mut window, 1, b"room/19");
    window.visit(1, b"room/21".to_vec());
    assert_eq!(window.ahead(), Ahead::Place(1));
    assert_eq!(window.back(), Return::Restore(1, b"room/19".to_vec()));
    assert_eq!(window.back(), Return::Focus(2));
    assert_eq!(window.back(), Return::Restore(1, b"room/17".to_vec()));
    assert_eq!(window.ahead(), Ahead::Root);
}

#[test]
fn a_seat_brought_forward_by_hand_is_visited_where_it_stood() {
    let mut window = History::default();
    standing(&mut window, 1, b"room/17");
    window.arrive(2, Arrival::Front);
    window.arrive(1, Arrival::Front);
    window.visit(1, b"room/19".to_vec());
    assert_eq!(window.back(), Return::Restore(1, b"room/17".to_vec()));
    assert_eq!(window.back(), Return::Focus(2));
    assert_eq!(window.back(), Return::Focus(1));
}

#[test]
fn a_place_that_went_is_not_returned_to_and_a_seat_behind_never_comes_forward() {
    let mut window = History::default();
    window.arrive(1, Arrival::Front);
    window.visit(1, b"one".to_vec());
    window.visit(1, b"two".to_vec());
    window.visit(1, b"two/thread".to_vec());
    window.replace(1, b"two".to_vec());
    window.visit(2, b"other".to_vec());
    window.replace(2, b"another".to_vec());
    assert_eq!(window.current(), Some(1));
    assert_eq!(window.back(), Return::Restore(1, b"one".to_vec()));
}

#[test]
fn a_window_of_panes_keeps_its_last_visit_and_leads_nowhere_from_it() {
    let mut window = History::default();
    standing(&mut window, 1, b"room/17");
    assert!(!window.leads_back());
    assert_eq!(window.back(), Return::Root);
    assert_eq!(window.current(), Some(1));
    window.visit(1, b"room/19".to_vec());
    assert_eq!(window.ahead(), Ahead::Place(1));
    assert_eq!(window.back(), Return::Restore(1, b"room/17".to_vec()));
}

#[test]
fn a_stacked_window_leaves_its_last_visit_by_its_seats_root_and_then_the_seat() {
    let mut window = History::stacked();
    assert!(!window.leads_back());
    window.arrive(1, Arrival::Front);
    assert!(!window.leads_back());
    window.visit(1, b"room/17".to_vec());
    assert_eq!(window.ahead(), Ahead::SeatRoot(1));
    assert_eq!(window.back(), Return::Restore(1, Vec::new()));
    assert!(!window.leads_back());
    assert_eq!(window.back(), Return::Root);
    assert_eq!(window.current(), None);
}

#[test]
fn a_stacked_windows_first_link_goes_back_to_the_screen_it_was_followed_on_and_no_seats_root() {
    let mut window = History::stacked();
    window.arrive(1, Arrival::Followed);
    window.visit(1, b"room/17".to_vec());
    assert_eq!(window.ahead(), Ahead::Root);
    assert!(!window.leads_back());
    assert_eq!(window.before(1), Some(true), "a screen is before it");
    assert_eq!(window.steps(), steps(1, 0));
    assert_eq!(window.back(), Return::Root);
    assert_eq!(window.current(), None);
    assert_eq!(window.forward(), Return::Focus(1));
    window.visit(1, Vec::new());
    assert_eq!(
        window.steps(),
        steps(2, 0),
        "its list is a visit of its own"
    );
    assert_eq!(window.back(), Return::Restore(1, b"room/17".to_vec()));
    assert_eq!(window.back(), Return::Root);
}

#[test]
fn a_link_followed_beside_other_panes_has_nothing_before_it() {
    let mut window = History::default();
    window.arrive(1, Arrival::Followed);
    window.visit(1, b"room/17".to_vec());
    assert_eq!(window.before(1), Some(false));
    assert_eq!(window.back_asked(), Return::Restore(1, Vec::new()));
}

#[test]
fn a_seat_brought_back_after_every_seat_was_left_stands_where_it_stood() {
    let mut window = History::stacked();
    linked(&mut window, 1, b"room/17");
    window.visit(1, b"room/19".to_vec());
    assert_eq!(window.leave(), [1, 1]);
    assert_eq!(window.current(), None);
    window.arrive(1, Arrival::Front);
    assert_eq!(window.ahead(), Ahead::SeatRoot(1));
    assert_eq!(window.back(), Return::Restore(1, Vec::new()));
    assert_eq!(window.back(), Return::Root);
}

#[test]
fn a_seat_that_closed_leaves_no_visit_and_no_place() {
    let mut window = History::default();
    standing(&mut window, 1, b"one");
    linked(&mut window, 2, b"other");
    window.arrive(1, Arrival::Front);
    window.remove(2);
    assert!(!window.holds(2));
    assert_eq!(window.seats().collect::<Vec<_>>(), [1]);
    standing(&mut window, 2, b"new");
    assert_eq!(window.back(), Return::Focus(1));
    assert_eq!(window.leave(), [1]);
    assert_eq!(window.current(), None);
}

#[test]
fn a_views_own_back_on_the_only_visit_of_panes_returns_it_to_its_root() {
    let mut window = History::default();
    linked(&mut window, 1, b"group/4");
    assert_eq!(window.ahead(), Ahead::Root);
    assert_eq!(window.back(), Return::Root);
    assert_eq!(window.back_asked(), Return::Restore(1, Vec::new()));
    assert_eq!(window.back_asked(), Return::Root);
    assert_eq!(window.current(), Some(1));
    linked(&mut window, 2, b"task");
    assert_eq!(window.back_asked(), Return::Focus(1));
}

#[test]
fn a_seat_that_named_no_place_stood_on_its_root_and_a_link_s_visit_has_no_root_under_it() {
    let mut window = History::default();
    window.arrive(1, Arrival::Front);
    assert!(!window.leads_back());
    window.visit(1, b"5/stats".to_vec());
    assert_eq!(window.ahead(), Ahead::SeatRoot(1));
    window.arrive(2, Arrival::Link);
    window.visit(2, b"room/17".to_vec());
    assert_eq!(window.back(), Return::Focus(1));
    assert_eq!(window.back(), Return::Restore(1, Vec::new()));
    assert!(!window.leads_back());
}

#[test]
fn a_step_up_returns_to_the_visit_of_its_place_and_drops_every_visit_made_since() {
    let mut window = History::stacked();
    window.arrive(1, Arrival::Front);
    window.visit(1, b"5/stats".to_vec());
    window.visit(1, b"5/calls".to_vec());
    window.visit(1, b"5/calls/week".to_vec());
    window.replace(1, Vec::new());
    assert!(!window.leads_back(), "the list, with nothing before it");
    assert_eq!(window.back(), Return::Root);
    assert_eq!(window.current(), None);
}

#[test]
fn a_step_up_to_the_root_beneath_a_stack_s_first_visit_leaves_that_visit_ahead() {
    let mut window = History::stacked();
    linked(&mut window, 1, b"room/17");
    assert_eq!(window.steps(), steps(2, 0));
    window.replace(1, Vec::new());
    assert_eq!(window.steps(), steps(1, 1));
    assert_eq!(window.back(), Return::Root);
    assert_eq!(window.steps(), steps(0, 2));
    assert_eq!(window.forward(), Return::Focus(1));
    assert_eq!(
        window.forward(),
        Return::Restore(1, b"room/17".to_vec()),
        "where the view went up from"
    );
}

#[test]
fn a_step_up_does_not_reach_past_another_seats_visit() {
    let mut window = History::default();
    standing(&mut window, 1, b"page");
    linked(&mut window, 2, b"room");
    linked(&mut window, 1, b"other");
    window.replace(1, b"page".to_vec());
    assert_eq!(window.back(), Return::Focus(2));
    assert_eq!(window.back(), Return::Focus(1));
    assert!(!window.leads_back());
}

#[test]
fn a_visit_is_before_a_seats_own_whichever_seat_it_was_in() {
    let mut window = History::stacked();
    assert_eq!(window.before(1), None);
    linked(&mut window, 1, b"room/17");
    assert_eq!(window.before(1), Some(false));
    linked(&mut window, 2, b"task");
    assert_eq!(window.before(2), Some(true));
    assert_eq!(
        window.before(1),
        Some(false),
        "it stands behind as it stood"
    );
    linked(&mut window, 1, b"room/19");
    assert_eq!(window.before(1), Some(true));
    window.back();
    window.back();
    assert_eq!(
        window.before(1),
        Some(true),
        "room/19 was gone back from, and may be a page room/17 is left by"
    );
    assert_eq!(window.before(2), None);
}

#[test]
fn a_root_come_to_by_an_icon_stays_it_where_a_link_sends_its_seat_on() {
    for mut window in [History::default(), phone()] {
        window.arrive(1, Arrival::Front);
        linked(&mut window, 2, b"document");
        linked(&mut window, 1, b"room/17");
        assert_eq!(window.back(), Return::Focus(2));
        assert_eq!(window.back(), Return::Restore(1, Vec::new()));
        assert!(!window.leads_back());
    }
}

/// A phone with chat in two seats, as a link opened beside what is read has it, and pages in one.
fn phone() -> History {
    let mut window = History::stacked();
    for seat in [1, 2, 3] {
        window.shows(seat, program_in(seat));
    }
    window
}

fn program_in(seat: u64) -> &'static str {
    match seat {
        2 => "pages",
        _ => "chat",
    }
}

fn steps_in(window: &mut History, place: &[u8]) {
    if let Some(seat) = window.current() {
        window.visit(seat, place.to_vec());
    }
}

fn steps_out(window: &mut History, place: &[u8]) {
    if let Some(seat) = window.current() {
        window.replace(seat, place.to_vec());
    }
}

/// What the person sees, and sees at each Back until they stand before the stack again: the program and its place,
/// the one its seat was last asked to show.
fn seen_going_back(window: &mut History) -> Vec<(&'static str, String)> {
    let mut seen = Vec::new();
    while let Some(seat) = window.current() {
        let place = window.place_of(seat).unwrap_or_default();
        seen.push((program_in(seat), String::from_utf8(place).expect("words")));
        window.back();
    }
    seen
}

fn seen(places: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    let places = places.iter();
    places
        .map(|(program, place)| (*program, (*place).to_owned()))
        .collect()
}

#[test]
fn on_a_phone_back_shows_no_screen_twice_whatever_way_each_was_come_to() {
    let ways: [fn(&mut History); 9] = [
        |window| linked(window, 1, b"room"),
        |window| linked(window, 1, b"thread"),
        |window| linked(window, 2, b"room"),
        |window| linked(window, 3, b"thread"),
        |window| window.arrive(1, Arrival::Front),
        |window| steps_in(window, b"room"),
        |window| steps_out(window, b"room"),
        |window| steps_out(window, b""),
        |window| _ = window.back(),
    ];
    let walks = ways.len().pow(5);
    for walk in 0..walks {
        let taken = (0..5).map(|step| walk / ways.len().pow(step) % ways.len());
        let taken: Vec<usize> = taken.collect();
        let mut window = phone();
        for way in &taken {
            ways[*way](&mut window);
        }
        let back = window.steps().back;
        let seen = seen_going_back(&mut window);
        assert_eq!(seen.len(), back, "{taken:?}: {seen:?}");
        let screens: BTreeSet<_> = seen.iter().collect();
        assert_eq!(screens.len(), seen.len(), "{taken:?}: {seen:?}");
    }
}

#[test]
fn a_thread_opened_again_after_the_list_and_a_channel_is_not_met_again_going_back() {
    let mut window = phone();
    for _ in 0..2 {
        window.arrive(1, Arrival::Followed);
        window.visit(1, b"thread".to_vec());
    }
    assert_eq!(window.steps(), steps(1, 0), "opened where it is shown");
    steps_out(&mut window, b"");
    steps_in(&mut window, b"channel");
    linked(&mut window, 1, b"thread");
    let back = [("chat", "thread"), ("chat", "channel"), ("chat", "")];
    assert_eq!(seen_going_back(&mut window), seen(&back));
}

#[test]
fn a_screen_opened_again_goes_back_to_where_it_was_opened_and_past_where_it_stood() {
    for again_in in [1, 3] {
        let mut window = phone();
        window.arrive(1, Arrival::Front);
        linked(&mut window, 1, b"thread");
        linked(&mut window, 2, b"document");
        linked(&mut window, 1, b"channel");
        linked(&mut window, again_in, b"thread");
        let back = [
            ("chat", "thread"),
            ("chat", "channel"),
            ("pages", "document"),
            ("chat", ""),
        ];
        assert_eq!(seen_going_back(&mut window), seen(&back), "in {again_in}");
    }
}

#[test]
fn a_step_out_to_a_room_seen_before_closes_the_thread_and_keeps_what_was_between() {
    let mut window = phone();
    window.arrive(1, Arrival::Front);
    steps_in(&mut window, b"room");
    linked(&mut window, 1, b"channel");
    linked(&mut window, 1, b"thread");
    steps_out(&mut window, b"room");
    let back = [("chat", "room"), ("chat", "channel"), ("chat", "")];
    assert_eq!(seen_going_back(&mut window), seen(&back));
}

#[test]
fn a_link_from_a_thread_to_its_room_goes_back_to_the_thread_and_from_there_to_the_list() {
    let mut window = phone();
    linked(&mut window, 1, b"thread");
    assert_eq!(window.before(1), Some(false), "its view leaves it");
    linked(&mut window, 1, b"room");
    window.back();
    assert_eq!(window.before(1), Some(true), "its view would show the room");
    let back = [("chat", "thread"), ("chat", "")];
    assert_eq!(seen_going_back(&mut window), seen(&back));
}

#[test]
fn a_second_link_to_the_only_screen_leaves_it_to_its_view_which_goes_out_to_the_room() {
    for again_in in [1, 3] {
        let mut window = phone();
        linked(&mut window, 1, b"thread");
        linked(&mut window, again_in, b"message in the thread");
        window.replace(again_in, b"thread".to_vec());
        assert_eq!(window.before(again_in), Some(false), "in {again_in}");
        steps_out(&mut window, b"room");
        let back = [("chat", "room"), ("chat", "")];
        assert_eq!(seen_going_back(&mut window), seen(&back), "in {again_in}");
    }
}

#[test]
fn what_was_opened_over_a_list_come_to_again_is_left_to_where_the_list_was_left_to() {
    let mut window = phone();
    window.arrive(1, Arrival::Front);
    linked(&mut window, 2, b"document");
    window.arrive(1, Arrival::Front);
    let back = [("chat", ""), ("pages", "document")];
    assert_eq!(seen_going_back(&mut window), seen(&back));
}

#[test]
fn a_link_s_seat_left_before_it_named_its_place_keeps_that_place_under_the_next() {
    let mut window = History::default();
    standing(&mut window, 1, b"page");
    window.arrive(2, Arrival::Link);
    window.arrive(1, Arrival::Front);
    window.visit(2, b"room/17".to_vec());
    assert_eq!(window.back(), Return::Focus(2));
    window.visit(2, b"room/19".to_vec());
    assert_eq!(window.back(), Return::Restore(2, b"room/17".to_vec()));
    assert_eq!(window.back(), Return::Focus(1));
}

#[test]
fn a_seat_handed_a_route_behind_stands_where_its_view_lands_whenever_it_comes_in_front() {
    for names_it_first in [true, false] {
        let mut window = History::default();
        standing(&mut window, 1, b"page");
        window.hand_behind(2);
        if names_it_first {
            window.visit(2, b"room/17".to_vec());
        }
        window.arrive(2, Arrival::Front);
        if !names_it_first {
            window.visit(2, b"room/17".to_vec());
        }
        window.visit(2, b"room/19".to_vec());
        assert_eq!(window.back(), Return::Restore(2, b"room/17".to_vec()));
        assert_eq!(window.back(), Return::Focus(1));
    }
}

#[test]
fn a_place_shown_again_where_it_stands_drops_no_visit() {
    let mut window = History::default();
    standing(&mut window, 1, b"room/17");
    for place in [b"room/19", b"room/17", b"room/21"] {
        window.visit(1, place.to_vec());
    }
    assert_eq!(window.back(), Return::Restore(1, b"room/17".to_vec()));
    window.replace(1, b"room/17".to_vec());
    assert_eq!(window.back(), Return::Restore(1, b"room/19".to_vec()));
    assert_eq!(window.back(), Return::Restore(1, b"room/17".to_vec()));
}

#[test]
fn each_visit_keeps_where_it_was_left_standing_and_a_link_on_its_way_takes_none_of_it() {
    let at = |y: f32| Stood(HashMap::from([(Vec::new(), At::Offset { x: 0., y })]));
    let mut window = History::default();
    standing(&mut window, 1, b"room/17");
    window.arrive(2, Arrival::Front);
    window.arrive(1, Arrival::Link);
    window.left_at(1, at(-30.));
    window.visit(1, b"room/19".to_vec());
    assert_eq!(window.stood(), Stood::default(), "a place first seen");
    window.left_at(1, at(-70.));
    window.visit(1, b"room/21".to_vec());
    let elsewhere = window.replace(1, b"room/23".to_vec());
    assert_eq!(elsewhere, None, "the same visit under another name");
    let stepped_back = window.replace(1, b"room/19".to_vec());
    assert_eq!(stepped_back, Some(at(-70.)));
    window.visit(1, b"room/21".to_vec());
    assert_eq!(window.back(), Return::Restore(1, b"room/19".to_vec()));
    assert_eq!(window.stood(), at(-70.));
    assert_eq!(window.back(), Return::Focus(2));
    assert_eq!(window.back(), Return::Restore(1, b"room/17".to_vec()));
    assert_eq!(window.stood(), at(-30.));
}

#[test]
fn back_and_forward_stay_in_the_seat_the_person_is_in_and_going_to_another_is_no_visit() {
    let mut window = History::default();
    window.stand_in(1);
    standing(&mut window, 1, b"room/17");
    window.visit(1, b"room/19".to_vec());
    assert!(window.before_in(1));
    window.stand_in(2);
    standing(&mut window, 2, b"document");
    assert_eq!(window.ahead(), Ahead::Root, "the room is beside it");
    assert_eq!(window.back(), Return::Root);
    assert!(!window.before_in(2));
    window.visit(2, b"document/2".to_vec());
    assert_eq!(window.ahead(), Ahead::Place(2));

    window.stand_in(1);
    assert_eq!(window.current(), Some(1));
    assert!(window.leads_back_in(2));
    assert_eq!(window.back(), Return::Restore(1, b"room/17".to_vec()));
    assert_eq!(window.back(), Return::Root);

    window.stand_in(2);
    assert_eq!(window.back(), Return::Restore(2, b"document".to_vec()));
    assert_eq!(window.back(), Return::Root);
}

#[test]
fn what_is_done_in_one_seat_leaves_what_lies_ahead_in_another() {
    let mut window = History::default();
    window.stand_in(1);
    standing(&mut window, 1, b"room/17");
    window.visit(1, b"room/19".to_vec());
    window.back();
    window.stand_in(2);
    standing(&mut window, 2, b"document");
    assert_eq!(window.forward(), Return::Root, "the room is beside it");
    window.visit(2, b"document/2".to_vec());

    window.stand_in(1);
    assert_eq!(window.forward(), Return::Restore(1, b"room/19".to_vec()));
    window.stand_in(2);
    window.back();
    window.stand_in(1);
    window.back();
    window.stand_in(2);
    assert_eq!(window.forward(), Return::Restore(2, b"document/2".to_vec()));
}

#[test]
fn forward_leads_where_back_came_from_in_the_order_it_was_left() {
    let mut window = History::default();
    standing(&mut window, 1, b"list");
    window.visit(1, b"room/17".to_vec());
    linked(&mut window, 2, b"task");
    linked(&mut window, 1, b"room/19");
    assert_eq!(window.forward(), Return::Root, "nothing was left yet");
    for _ in 0..3 {
        window.back();
    }
    assert_eq!(window.ahead(), Ahead::Root);
    assert_eq!(window.forward(), Return::Restore(1, b"room/17".to_vec()));
    assert_eq!(window.forward(), Return::Focus(2));
    assert_eq!(window.forward(), Return::Restore(1, b"room/19".to_vec()));
    assert_eq!(window.forward(), Return::Root);
    assert_eq!(window.back(), Return::Focus(2));
}

#[test]
fn somewhere_new_leaves_nothing_ahead_and_a_new_name_for_the_same_visit_leaves_all() {
    let left = || {
        let mut window = History::default();
        standing(&mut window, 1, b"room/17");
        window.visit(1, b"room/19".to_vec());
        window.back();
        window
    };
    let mut renamed = left();
    renamed.replace(1, b"room/17?tab=files".to_vec());
    renamed.arrive(1, Arrival::Front);
    assert_eq!(renamed.forward(), Return::Restore(1, b"room/19".to_vec()));

    let mut visited = left();
    visited.visit(1, b"room/21".to_vec());
    assert_eq!(visited.forward(), Return::Root);

    let mut arrived = left();
    arrived.arrive(2, Arrival::Front);
    assert_eq!(arrived.forward(), Return::Root);
}

#[test]
fn a_step_up_leaves_what_it_left_ahead() {
    let mut window = History::default();
    standing(&mut window, 1, b"tasks");
    window.visit(1, b"tasks/4".to_vec());
    window.visit(1, b"tasks/4/files".to_vec());
    window.replace(1, b"tasks".to_vec());
    assert!(!window.leads_back());
    assert_eq!(window.forward(), Return::Restore(1, b"tasks/4".to_vec()));
    let files = Return::Restore(1, b"tasks/4/files".to_vec());
    assert_eq!(window.forward(), files);
}

#[test]
fn a_views_own_back_from_the_only_visit_leaves_it_ahead() {
    let mut window = History::default();
    linked(&mut window, 1, b"group/4");
    window.back_asked();
    assert_eq!(window.forward(), Return::Restore(1, b"group/4".to_vec()));
}

#[test]
fn a_seat_that_closed_is_not_ahead_and_what_is_left_of_it_is_one_visit() {
    let mut window = History::default();
    standing(&mut window, 1, b"one");
    linked(&mut window, 2, b"other");
    window.arrive(1, Arrival::Front);
    window.visit(1, b"two".to_vec());
    for _ in 0..3 {
        window.back();
    }
    window.remove(2);
    assert_eq!(window.forward(), Return::Restore(1, b"two".to_vec()));
}

#[test]
fn a_link_s_seat_left_before_it_named_its_place_is_gone_forward_to_there() {
    let mut window = History::default();
    standing(&mut window, 1, b"page");
    window.arrive(2, Arrival::Link);
    assert_eq!(window.back(), Return::Focus(1));
    window.visit(2, b"room/17".to_vec());
    assert_eq!(window.forward(), Return::Focus(2));
    window.visit(2, b"room/19".to_vec());
    assert_eq!(window.back(), Return::Restore(2, b"room/17".to_vec()));
}

#[test]
fn where_a_page_stood_is_kept_with_the_visit_its_view_still_drew() {
    let at = |y: f32| Stood(HashMap::from([(Vec::new(), At::Offset { x: 0., y })]));
    let mut window = History::default();
    standing(&mut window, 1, b"one");
    for (place, stood) in [(b"two", -10.), (b"six", -20.)] {
        window.left_at(1, at(stood));
        window.visit(1, place.to_vec());
    }
    window.back();
    window.back();
    window.left_at(1, at(-30.));
    assert_eq!(window.stood(), at(-10.), "one, where it was left");
    window.forward();
    assert_eq!(window.stood(), at(-20.), "two, never drawn on the way");
    window.left_at(1, at(-15.));
    window.forward();
    assert_eq!(window.stood(), at(-30.), "six, drawn as Back was pressed");
    window.left_at(1, at(-25.));
    window.back();
    window.back();
    assert_eq!(window.stood(), at(-15.), "one, as it was left again");
}

fn steps(back: usize, forward: usize) -> Steps {
    Steps { back, forward }
}

fn goes_all_the_way_back(window: &mut History) {
    let whole = window.steps();
    for behind in (0..whole.back).rev() {
        window.back();
        assert_eq!(window.steps(), steps(behind, whole.back - behind));
    }
}

#[test]
fn back_goes_as_many_screens_as_the_window_says_and_forward_all_of_them_again() {
    let mut panes = History::default();
    assert_eq!(panes.steps(), steps(0, 0));
    standing(&mut panes, 1, b"list");
    assert_eq!(panes.steps(), steps(0, 0));
    linked(&mut panes, 2, b"room/17");
    panes.visit(2, b"room/19".to_vec());
    assert_eq!(panes.steps(), steps(2, 0));
    goes_all_the_way_back(&mut panes);
    assert_eq!(panes.back(), Return::Root);

    let mut stacked = History::stacked();
    assert_eq!(stacked.steps(), steps(0, 0));
    linked(&mut stacked, 1, b"room/17");
    assert_eq!(stacked.steps(), steps(2, 0), "its seat's root is under it");
    linked(&mut stacked, 2, b"");
    assert_eq!(stacked.steps(), steps(3, 0));
    goes_all_the_way_back(&mut stacked);
    assert_eq!(stacked.current(), None);
    assert_eq!(stacked.forward(), Return::Focus(1));
    assert_eq!(stacked.forward(), Return::Restore(1, b"room/17".to_vec()));
    assert_eq!(stacked.steps(), steps(2, 1));
    assert_eq!(stacked.forward(), Return::Focus(2));
    assert_eq!(stacked.steps(), steps(3, 0));
}

#[test]
fn a_tab_goes_back_out_of_a_seat_with_nothing_before_it_and_forward_into_it_again() {
    let mut window = History::default();
    window.stand_in(1);
    standing(&mut window, 1, b"room/17");
    window.visit(1, b"room/19".to_vec());
    window.stand_in(2);
    standing(&mut window, 2, b"document");
    assert_eq!(window.steps(), steps(2, 0));
    assert_eq!(window.back(), Return::Root, "nothing is before it there");
    assert_eq!(window.back_in_window(), Return::Focus(1));
    window.stand_in(1);
    assert_eq!(window.current(), Some(1));
    let room = |id: &[u8]| Return::Restore(1, id.to_vec());
    assert_eq!(window.back_in_window(), room(b"room/17"));
    assert_eq!(window.back_in_window(), Return::Root);
    assert_eq!(window.steps(), steps(0, 2));
    assert_eq!(window.forward_in_window(), room(b"room/19"));
    assert_eq!(window.forward_in_window(), Return::Focus(2));
    window.stand_in(2);
    assert_eq!(window.steps(), steps(2, 0));
}

fn loaded_again(window: &History, handed: Option<u64>, mut into: History) -> History {
    let kept = serde_json::to_string(&window.kept()).expect("JSON");
    let kept: Kept = serde_json::from_str(&kept).expect("the visits read");
    let kept = kept.renamed(|seat| (seat != 9).then_some(seat + 10));
    handed.into_iter().for_each(|seat| into.hand_behind(seat));
    into.take_up(&kept);
    into
}

#[test]
fn a_window_loaded_again_goes_back_and_forward_as_it_did() {
    let mut window = History::default();
    standing(&mut window, 1, b"list");
    linked(&mut window, 9, b"a seat not opened again");
    linked(&mut window, 2, b"room/17");
    window.visit(2, b"room/19".to_vec());
    window.visit(2, b"room/21".to_vec());
    window.back();
    let mut again = loaded_again(&window, Some(12), History::default());
    assert_eq!(again.steps(), steps(2, 1));
    again.visit(12, b"room/19".to_vec());
    assert_eq!(again.steps(), steps(2, 1), "the route it was handed again");
    assert_eq!(again.forward(), Return::Restore(12, b"room/21".to_vec()));
    again.back();
    assert_eq!(again.back(), Return::Restore(12, b"room/17".to_vec()));
    assert_eq!(again.back(), Return::Restore(11, b"list".to_vec()));
    assert_eq!(again.back(), Return::Root);
}

#[test]
fn what_opened_as_the_window_loaded_stands_after_the_visits_kept() {
    let mut window = History::default();
    standing(&mut window, 1, b"list");
    window.visit(1, b"list/4".to_vec());
    window.back();
    let mut opened = History::default();
    linked(&mut opened, 3, b"room/17");
    let mut again = loaded_again(&window, None, opened);
    assert_eq!(again.steps(), steps(1, 0));
    assert_eq!(again.current(), Some(3));
    assert_eq!(again.back(), Return::Focus(11));
}

#[test]
fn a_tab_keeps_as_many_visits_as_its_list_has_entries_for() {
    let mut window = History::default();
    window.arrive(1, Arrival::Front);
    for place in 0..100u8 {
        window.visit(1, vec![1, place]);
    }
    for _ in 0..40 {
        window.back();
    }
    let again = loaded_again(&window, Some(11), History::default());
    assert_eq!(again.steps(), Steps::IN_A_TAB);
}
