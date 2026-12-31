//! What a person does in a view while new code for it is being seated: their words stay in the field they write them
//! in, and a press or a key is answered by the view it was made in at once, whatever the new code is doing.
use super::super::first_frame_tests::frames_wat;
use super::keyboard::{button, line, page};
use super::*;
use gpui_kit::component::input::InputState;

const STEPS: [&str; 4] = ["Snapshot", "Seated", "Restored", "Frame"];

/// A page of one line, which has the keys, and a button.
struct Page {
    network: Arc<crate::runtime::Network>,
    program: &'static str,
    runner: Arc<dyn ViewRunner>,
    pump: Pump,
    seat: Entity<Seat>,
    mounted: Arc<Mutex<Mounted>>,
    native: VisualTestContext,
}

impl Page {
    fn open(program: &'static str, cx: &mut TestAppContext) -> Self {
        Self::answering(program, Self::frame(""), cx)
    }

    fn answering(program: &'static str, frame: wire::Frame, cx: &mut TestAppContext) -> Self {
        let network = crate::runtime::Network::new();
        let runner = DeferredRunner::default();
        let pump = runner.pump.clone();
        let runner: Arc<dyn ViewRunner> = Arc::new(runner);
        let code = crate::runtime::view::prepared_on_for_test(&runner, frames_wat(&[frame]));
        crate::runtime::seat_code_on_for_test(&runner, &network, program, 320, code);
        let (seat, _, mut native) = open(&network, cx, program, false);
        native.update(|window, _| window.activate_window());
        draw_now(&mut native);
        let mounted = mounted_of(&seat, &native);
        let mut page = Self {
            network,
            program,
            runner,
            pump,
            seat,
            mounted,
            native,
        };
        let middle = page.of_the_line(|line| line.input_bounds().center());
        page.native.simulate_click(middle, Default::default());
        three_frames(&mut page.native);
        page
    }

    fn frame(words: &str) -> wire::Frame {
        page(vec![line("message", words, 11), button()])
    }

    fn is_replaced_by_code_knowing(&mut self, words: &str) {
        let code = frames_wat(&[Self::frame(words)]);
        let code = crate::runtime::view::prepared_on_for_test(&self.runner, code);
        self.pump.hold();
        park_swap(
            &self.network,
            &self.mounted,
            self.program,
            &self.runner,
            code,
        );
        self.native.run_until_parked();
    }

    fn of_the_line<R>(&mut self, read: impl Fn(&InputState) -> R) -> R {
        let seat = self.seat.clone();
        self.native.update(|_, cx| {
            let tree = seat.read(cx).tree().expect("the page is drawn");
            let line = tree.read(cx).line_for_test("message").expect("a line");
            read(line.read(cx))
        })
    }

    fn tree(&self) -> Option<gpui_kit::EntityId> {
        let tree = self.seat.read_with(&self.native, |seat, _| seat.tree());
        tree.map(|tree| tree.entity_id())
    }

    fn reads(&mut self) -> String {
        self.of_the_line(|line| line.value().to_string())
    }

    fn step_lands(&mut self, step: &str) {
        assert_eq!(self.pump.held_kinds(), [step]);
        assert!(self.pump.release_next());
        self.native.run_until_parked();
    }

    fn everything_lands(&mut self) {
        self.pump.at_once();
        self.pump.release_all();
        three_frames(&mut self.native);
    }

    fn heard(&self) -> Vec<wire::Event> {
        match &lock(&self.mounted).slot {
            Slot::Ready(view) => view.ticked_with.iter().flatten().cloned().collect(),
            _ => panic!("not seated"),
        }
    }
}

#[gpui_kit::test]
fn what_is_written_as_new_code_is_seated_stands_in_it_and_is_written_on(cx: &mut TestAppContext) {
    let mut page = Page::open("meanwhile-writes", cx);
    let old = drawn_view(&page.mounted);
    page.is_replaced_by_code_knowing("");
    for (step, letter) in STEPS.into_iter().zip(["a", "s", "k", " "]) {
        page.native.simulate_input(letter);
        page.step_lands(step);
    }
    page.native.simulate_input("b");
    page.everything_lands();
    assert!(!Arc::ptr_eq(&drawn_view(&page.mounted), &old));
    page.native.simulate_input("o");
    assert_eq!(page.reads(), "ask bo");
    page.everything_lands();
    let told_last = page
        .heard()
        .into_iter()
        .rev()
        .find_map(|event| match event {
            wire::Event::Text { change, .. } => Some(change.text),
            _ => None,
        });
    assert_eq!(told_last.as_deref(), Some("ask bo"));
}

#[gpui_kit::test]
fn the_keys_stay_where_a_frame_turns_new_code_before_its_seat_hears_of_it(cx: &mut TestAppContext) {
    let busy = wire::Frame {
        busy: true,
        ..Page::frame("")
    };
    let mut page = Page::answering("meanwhile-after-a-frame", busy, cx);
    let (old, drawn) = (drawn_view(&page.mounted), page.tree());
    page.is_replaced_by_code_knowing("");
    for step in &STEPS[..3] {
        page.step_lands(step);
    }
    assert!(page.pump.release_next());
    while Arc::ptr_eq(&drawn_view(&page.mounted), &old) {
        assert!(page.native.executor().tick(), "no new code came");
    }
    assert_eq!(page.tree(), drawn, "the seat heard of it before the frame");
    (page.native).update(|window, cx| window.simulate_next_frame(cx));
    assert_ne!(page.tree(), drawn, "the frame turned no new code");
    page.everything_lands();
    page.native.simulate_input("ask");
    assert_eq!(page.reads(), "ask");
}

#[gpui_kit::test]
fn a_syllable_being_composed_as_new_code_is_seated_is_composed_on(cx: &mut TestAppContext) {
    for (program, is_known) in [
        ("meanwhile-composes-known", true),
        ("meanwhile-composes", false),
    ] {
        let mut page = Page::open(program, cx);
        let begins = |page: &mut Page| {
            let begun = page.native.with_input_handler(|field| {
                field.replace_and_mark_text_in_range(None, "하", Some(1..1));
            });
            begun.expect("the line has the keys");
        };
        match is_known {
            true => {
                begins(&mut page);
                three_frames(&mut page.native);
                page.is_replaced_by_code_knowing("하");
            }
            false => {
                page.is_replaced_by_code_knowing("");
                begins(&mut page);
            }
        }
        STEPS.into_iter().for_each(|step| page.step_lands(step));
        page.everything_lands();
        let marked = page.native.with_input_handler(|field| {
            let marked = field.marked_text_range();
            field.replace_and_mark_text_in_range(None, "한", Some(1..1));
            field.replace_text_in_range(None, "한");
            marked
        });
        assert_eq!(marked, Some(Some(0..1)), "{program}");
        assert_eq!(page.reads(), "한", "{program}");
    }
}

fn is_answered_while_new_code_never_answers(
    program: &'static str,
    cx: &mut TestAppContext,
    acts: impl Fn(&mut Page),
) {
    let is_the_act = |event: &wire::Event| {
        matches!(
            event,
            wire::Event::Click { handler: 3, .. } | wire::Event::KeyDown { handler: 2, .. }
        )
    };
    for (landed, stuck) in STEPS.into_iter().enumerate() {
        let mut page = Page::open(program, cx);
        let old = drawn_view(&page.mounted);
        page.is_replaced_by_code_knowing("");
        STEPS[..landed]
            .iter()
            .for_each(|step| page.step_lands(step));
        acts(&mut page);
        let asks_the_drawn_view = stuck == "Snapshot";
        if asks_the_drawn_view {
            page.step_lands(stuck);
        }
        page.native.run_until_parked();
        let heard = page.heard();
        assert!(heard.iter().any(is_the_act), "{stuck}: {heard:?}");
        assert!(Arc::ptr_eq(&drawn_view(&page.mounted), &old));
        page.everything_lands();
        assert!(!Arc::ptr_eq(&drawn_view(&page.mounted), &old), "{stuck}");
    }
}

#[gpui_kit::test]
fn a_click_as_new_code_is_seated_is_answered_by_the_view_it_was_made_in(cx: &mut TestAppContext) {
    is_answered_while_new_code_never_answers("meanwhile-clicks", cx, |page| {
        let line = page.of_the_line(|line| line.input_bounds().center());
        let button = line + gpui_kit::point(px(0.), px(24.));
        page.native.simulate_click(button, Default::default());
    });
}

#[gpui_kit::test]
fn an_enter_as_new_code_is_seated_is_answered_by_the_view_it_was_made_in(cx: &mut TestAppContext) {
    is_answered_while_new_code_never_answers("meanwhile-enter", cx, |page| {
        let line = page.of_the_line(|line| line.input_bounds().center());
        page.native.simulate_click(line, Default::default());
        page.native.simulate_keystrokes("enter");
    });
}
