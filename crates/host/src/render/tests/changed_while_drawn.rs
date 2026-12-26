//! What a draw changes is shown by it only where it has not drawn that yet. A view it has drawn would
//! stand as it was, with no frame asked for, so a test that draws one fails and names who changed it.
use super::*;
use gpui_kit::{App, EntityId, TestAppContext, VisualTestContext};
use std::cell::Cell;
use std::rc::Rc;

struct Within {
    changes: Option<EntityId>,
    draws: Rc<Cell<usize>>,
}

struct Around {
    within: Entity<Within>,
    changes_within: bool,
}

impl Render for Within {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draws.set(self.draws.get() + 1);
        if let Some(changed) = self.changes {
            App::notify(cx, changed);
        }
        div().size_full()
    }
}

impl Render for Around {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.changes_within {
            App::notify(cx, self.within.entity_id());
        }
        div().size_full().child(self.within.clone())
    }
}

/// How often what stands within is drawn as the one that changes the other draws once more.
fn drawn_once_more(cx: &mut TestAppContext, changes_within: bool) -> usize {
    let draws = Rc::new(Cell::new(0));
    let window = cx.open_window(size(px(120.), px(80.)), {
        let draws = draws.clone();
        move |_, cx| {
            let changes = (!changes_within).then(|| cx.entity_id());
            Around {
                within: cx.new(|_| Within { changes, draws }),
                changes_within,
            }
        }
    });
    let around = window.root(cx).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    let before = draws.get();
    around.update(&mut native, |around, cx| match changes_within {
        true => cx.notify(),
        false => around.within.update(cx, |_, cx| cx.notify()),
    });
    native.run_until_parked();
    draws.get() - before
}

#[gpui_kit::test]
fn what_the_draw_has_not_come_to_is_drawn_as_it_was_changed(cx: &mut TestAppContext) {
    assert_eq!(drawn_once_more(cx, true), 1);
}

#[gpui_kit::test]
#[should_panic(expected = "changed a view the window had drawn already")]
fn what_the_draw_has_drawn_is_not_changed_by_it(cx: &mut TestAppContext) {
    drawn_once_more(cx, false);
}
