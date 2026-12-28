use super::*;
use crate::locale::phrase;
use gpui_kit::{AppContext as _, TestAppContext};

const SHORT: &str = "Not saved.";

fn pass(millis: u64, cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(millis));
    cx.run_until_parked();
}

fn up(toast: &Entity<Toast>, cx: &TestAppContext) -> String {
    toast.read_with(cx, |toast, _| {
        toast.standing().of(Tongue::English).to_string()
    })
}

fn fail(toast: &Entity<Toast>, said: Phrase, cx: &mut TestAppContext) {
    toast.update(cx, |toast, cx| toast.failed(said, cx));
}

type Looks = fn(&Entity<Toast>, bool, &mut TestAppContext);

const LOOKS: [Looks; 2] = [
    |_, in_front, cx| cx.update(|cx| cx.set_global(Backgrounded(!in_front))),
    |toast, in_sight, cx| toast.update(cx, |toast, cx| toast.in_sight(in_sight, cx)),
];

#[gpui_kit::test]
fn whatever_failed_goes_by_itself_and_said_again_has_its_time_anew(cx: &mut TestAppContext) {
    let toast = cx.new(Toast::new);
    let raises: [fn(&mut Toast, &mut Context<Toast>); 3] = [
        |toast, cx| toast.failed(Phrase::as_is(SHORT), cx),
        |toast, cx| toast.unreached(Phrase::as_is(SHORT), cx),
        |toast, cx| toast.failing("copy", Phrase::as_is(SHORT), cx),
    ];
    for raise in raises {
        for _ in ["said", "said again"] {
            toast.update(cx, raise);
            pass(4900, cx);
            assert_eq!(up(&toast, cx), SHORT, "it went before it was read");
        }
        pass(200, cx);
        assert_eq!(up(&toast, cx), "");
    }
}

#[gpui_kit::test]
fn more_words_stand_longer_and_none_for_good(cx: &mut TestAppContext) {
    let toast = cx.new(Toast::new);
    let endless = "x".repeat(10_000);
    for (said, stands) in [("x".repeat(100), 7000), (endless, 15_000)] {
        fail(&toast, Phrase::as_is(said), cx);
        pass(stands - 100, cx);
        assert_ne!(up(&toast, cx), "", "it went before {stands} ms");
        pass(200, cx);
        assert_eq!(up(&toast, cx), "", "it stood past {stands} ms");
    }
}

#[test]
fn a_korean_syllable_is_read_as_two_letters_are() {
    assert_eq!(
        time_to_read(&"가".repeat(50)),
        time_to_read(&"x".repeat(100))
    );
}

#[gpui_kit::test]
fn what_nobody_could_read_has_its_time_once_somebody_can(cx: &mut TestAppContext) {
    let said = || phrase(SHORT, "저장하지 못했습니다.");
    for looks in LOOKS {
        let toast = cx.new(Toast::new);
        fail(&toast, said(), cx);
        pass(4000, cx);
        looks(&toast, false, cx);
        pass(60_000, cx);
        assert_eq!(up(&toast, cx), SHORT, "it went unread");
        looks(&toast, true, cx);
        pass(4900, cx);
        assert_eq!(up(&toast, cx), SHORT);
        looks(&toast, true, cx);
        pass(200, cx);
        assert_eq!(up(&toast, cx), "", "looking on gave it more time");

        looks(&toast, false, cx);
        fail(&toast, said(), cx);
        pass(60_000, cx);
        looks(&toast, true, cx);
        assert_eq!(up(&toast, cx), SHORT, "it came and went unread");
        pass(5100, cx);
        assert_eq!(up(&toast, cx), "");
    }
}
