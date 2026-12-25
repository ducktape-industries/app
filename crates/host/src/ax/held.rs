//! What holds a shell's tests to the audit (`docs/ax.md`): when a test ends, each window it leaves
//! open is walked with Tab, its motions run out, as `ax audit --walk` walks it: a broken rule fails the
//! test. What a window showed on the way is held where the test's own step asks ([`passing`]).
use super::audit::{Observer, Painted, Reading, Report, audit};
use super::{AxNode, modal_active, screen_names, snapshot, words};
use gpui_kit::{AnyWindowHandle, App, Global, TestAppContext, Window};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

/// What the audit is told of a window by the shell that drew it.
pub struct Told {
    pub name: String,
    /// The shell's screen is not the desk (AX-018).
    pub launcher: bool,
    /// The shell is a phone's (AX-129).
    pub fingers: bool,
    /// `(control name, chord)` of each control Help lists (AX-114).
    pub chords: Vec<(String, String)>,
}

/// Reads of a window what the audit is told of it; a window it answers none for is not walked.
pub type Tells = dyn Fn(AnyWindowHandle, &App) -> Option<Told>;

/// The words on each frame read so far (AX-125).
type Words = Rc<RefCell<Vec<Painted>>>;

struct Holds {
    tells: Rc<Tells>,
    broken: BTreeSet<String>,
}

impl Global for Holds {}

/// Holds every window open when `cx`'s test ends to the audit, asked once or more.
pub fn at_the_end(
    cx: &mut TestAppContext,
    tells: impl Fn(AnyWindowHandle, &App) -> Option<Told> + 'static,
) {
    if cx.read(|cx| cx.has_global::<Holds>()) {
        return;
    }
    let tells: Rc<Tells> = Rc::new(tells);
    let broken = BTreeSet::new();
    cx.update(|cx| {
        cx.set_global(Holds {
            tells: tells.clone(),
            broken,
        })
    });
    let mut ended = cx.clone();
    cx.on_quit(move || {
        for window in ended.windows() {
            let report = walked(&ended, window, &*tells);
            keep(&mut ended, report);
        }
        let broken = ended.read(|cx| {
            let broken = cx.global::<Holds>().broken.iter();
            broken.cloned().collect::<Vec<_>>()
        });
        assert!(
            broken.is_empty(),
            "docs/ax.md is broken:\n{}",
            broken.join("\n")
        );
    });
}

/// Holds what each window shows now to the rules that need no walk, from the tree it was last sent:
/// nothing is drawn for it. What is broken is said when the test ends.
pub fn passing(cx: &mut TestAppContext) {
    let tells = cx.read(|cx| cx.try_global::<Holds>().map(|holds| holds.tells.clone()));
    let Some(tells) = tells else {
        return;
    };
    for window in cx.windows() {
        let report = glanced(cx, window, &*tells);
        keep(cx, report);
    }
}

fn keep(cx: &mut TestAppContext, report: Option<(String, Report)>) {
    let Some((name, report)) = report else {
        return;
    };
    let broken = report
        .errors()
        .map(|broken| format!("{} {name} {}: {}", broken.rule, broken.id, broken.message));
    cx.update(|cx| cx.global_mut::<Holds>().broken.extend(broken));
}

fn drawn(window: &mut Window, cx: &mut App) {
    window.simulate_next_frame(cx);
    window.draw(cx).clear(cx);
}

/// Longer than any motion the shells play once.
const PAST_EVERY_MOTION: std::time::Duration = std::time::Duration::from_secs(1);

/// Runs out the motions under way, and what the end of one does: a test ends where its step left
/// the window, which a person sees come to rest.
fn rested(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<()> {
    cx.executor().advance_clock(PAST_EVERY_MOTION);
    for _ in 0..2 {
        cx.run_until_parked();
        let drew = window.update(cx, |_, window, cx| drawn(window, cx));
        drew.ok()?;
    }
    cx.run_until_parked();
    Some(())
}

/// A reading begun, whose snapshots `S` takes, and the words on each frame it read.
type Begun<S> = (Observer<fn(&str) -> bool, S>, Words);

/// The window's reading, its first snapshot taken: with `walk`, one a Tab walk goes on from.
fn begun(
    name: String,
    walk: bool,
    window: &mut Window,
    cx: &mut App,
) -> Begun<impl FnMut(&mut Window, &mut App) -> Vec<AxNode> + use<>> {
    let painted = Rc::new(RefCell::new(Vec::new()));
    let kept = painted.clone();
    let modal = modal_active(window.sent_a11y_tree().as_ref());
    let everything: fn(&str) -> bool = |_| true;
    let observer = Observer::open(window, cx, walk, modal, everything, move |window, _| {
        let tree = window.sent_a11y_tree();
        let words = words::painted(tree.as_ref(), window);
        kept.borrow_mut().extend(words);
        snapshot(&name, tree.as_ref(), window, true)
    });
    (observer, painted)
}

fn reported(told: Told, painted: &Words, read: Reading) -> Report {
    let reading = Reading {
        chords: told.chords,
        fingers: told.fingers,
        painted: painted.take(),
        ..read
    };
    audit(&reading, told.launcher)
}

fn finished<S: FnMut(&mut Window, &mut App) -> Vec<AxNode>>(
    observer: Observer<fn(&str) -> bool, S>,
    window: &mut Window,
    cx: &mut App,
) -> Reading {
    Reading {
        names: screen_names(window.sent_a11y_tree().as_ref()),
        ..observer.finish(window, cx)
    }
}

fn glanced(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    tells: &Tells,
) -> Option<(String, Report)> {
    let told = cx.read(|cx| tells(window, cx))?;
    let name = told.name.clone();
    let report = window.update(cx, |_, window, cx| {
        window.sent_a11y_tree()?;
        let (observer, painted) = begun(name.clone(), false, window, cx);
        let read = finished(observer, window, cx);
        Some((name, reported(told, &painted, read)))
    });
    report.ok()?
}

fn walked(cx: &TestAppContext, window: AnyWindowHandle, tells: &Tells) -> Option<(String, Report)> {
    let mut cx = cx.clone();
    let told = cx.read(|cx| tells(window, cx))?;
    let active = window.update(&mut cx, |_, window, _| {
        window.activate_window();
        window.simulate_a11y();
    });
    active.ok()?;
    rested(&mut cx, window)?;
    let name = told.name.clone();
    let (mut observer, painted) = window
        .update(&mut cx, |_, window, cx| {
            drawn(window, cx);
            begun(name.clone(), true, window, cx)
        })
        .ok()?;
    loop {
        let pressed = window.update(&mut cx, |_, window, cx| observer.press(window, cx));
        if !pressed.ok()? {
            break;
        }
        cx.run_until_parked();
        let read = window.update(&mut cx, |_, window, cx| {
            drawn(window, cx);
            observer.read(window, cx)
        });
        read.ok()?;
    }
    let read = window
        .update(&mut cx, |_, window, cx| finished(observer, window, cx))
        .ok()?;
    Some((name, reported(told, &painted, read)))
}
