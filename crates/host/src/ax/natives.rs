//! The inspector's native nodes: what the host's own controls and fields
//! record of themselves as they are drawn (`a11y::inspected`) while the
//! door serves, and a press that goes in as a pointer's does.

use super::shown::{Shown, Views};
use crate::a11y::Native;
use gpui_kit::{
    App, Bounds, FocusHandle, Global, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Styled as _, Window, canvas,
};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// Every native element drawn while the door serves. Each record lives in
/// its element's own state, which gpui drops in the first frame the element
/// is not drawn and carries over a cached view's reuse; this keeps only a
/// weak hold on it.
#[derive(Default)]
pub struct Natives {
    drawn: Vec<Weak<RefCell<Drawn>>>,
    order: u64,
}

impl Global for Natives {}

/// One native element as its last draw left it.
pub struct Drawn {
    /// The id it is known by: `Native::known_as`, else its own element id.
    pub id: String,
    /// Its whole gpui path, ids joined by `.`: what tells apart two
    /// elements that share an id.
    pub at: String,
    pub native: Native,
    pub shown: Shown,
    probe: FocusHandle,
    order: u64,
}

impl Drawn {
    pub fn holds_keys(&self, window: &Window, cx: &mut App) -> bool {
        match &self.native.focus {
            Some(focus) => focus.contains_focused(window, cx),
            None => self.probe.within_focused(window, cx),
        }
    }

    /// What `press` can do to it: a pointer's `click` on any, `type` on a
    /// field.
    pub fn presses(&self) -> Vec<&'static str> {
        match self.native.set_value {
            Some(_) => vec!["click", "type"],
            None => vec!["click"],
        }
    }
}

/// Starts recording: from the next draw on, every native element is kept.
pub fn serve(cx: &mut App) {
    cx.set_global(Natives::default());
    cx.set_global(Views::default());
    #[expect(
        clippy::disallowed_methods,
        reason = "every drawing reads whether its elements are kept"
    )]
    cx.refresh_windows();
}

/// Stops recording, as the door closes: no draw keeps a native element.
pub fn stop(cx: &mut App) {
    if cx.has_global::<Natives>() {
        cx.remove_global::<Natives>();
    }
    if cx.has_global::<Views>() {
        cx.remove_global::<Views>();
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "every drawing reads whether its elements are kept"
    )]
    cx.refresh_windows();
}

pub fn mark(native: Native) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| record(native, bounds, window, cx),
        |_, _, _, _| {},
    )
    .moving_along()
    .showing(gpui_kit::Shows::Nothing)
    .absolute()
    .inset_0()
}

pub fn mask() -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let native = Native {
                private: true,
                ..Default::default()
            };
            record_as("masked", native, bounds, window, cx)
        },
        |_, _, _, _| {},
    )
    .moving_along()
    .showing(gpui_kit::Shows::Nothing)
    .absolute()
    .inset_0()
}

pub(crate) fn record(native: Native, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    record_as("inspected", native, bounds, window, cx)
}

fn record_as(
    name: &'static str,
    native: Native,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if !cx.has_global::<Natives>() {
        return;
    }
    let shown = Shown::new(bounds, window);
    window.with_global_id(name.into(), |global, window| {
        let mut path = global.ids();
        path.pop();
        let id = match (&native.known_as, path.last()) {
            (Some(known_as), _) => known_as.to_string(),
            (None, own) => own.map(ToString::to_string).unwrap_or_default(),
        };
        let at = path
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(".");
        window.with_element_state::<Rc<RefCell<Drawn>>, _>(global, |kept, window| {
            let probe = match &kept {
                Some(kept) => kept.borrow().probe.clone(),
                None => cx.focus_handle(),
            };
            window.set_focus_handle(&probe, cx);
            let natives = cx.global_mut::<Natives>();
            natives.order += 1;
            let drawn = Drawn {
                id,
                at,
                native,
                shown,
                probe,
                order: natives.order,
            };
            let kept = match kept {
                Some(kept) => {
                    *kept.borrow_mut() = drawn;
                    kept
                }
                None => {
                    let kept = Rc::new(RefCell::new(drawn));
                    natives.drawn.retain(|drawn| drawn.strong_count() > 0);
                    natives.drawn.push(Rc::downgrade(&kept));
                    kept
                }
            };
            if kept.borrow().native.private {
                let at = kept.borrow().at.clone();
                for other in natives.drawn.iter().filter_map(Weak::upgrade) {
                    let elsewhere = Rc::ptr_eq(&other, &kept) || other.borrow().at != at;
                    if elsewhere {
                        continue;
                    }
                    let mut other = other.borrow_mut();
                    let label = other.native.label.take();
                    other.native.label = label.map(|_| gpui_kit::SharedString::from("•••"));
                    let value = other.native.value.take();
                    other.native.value = value.map(|_| "•••".to_owned());
                }
            }
            ((), kept)
        })
    })
}

/// Every native element its window last drew, in the order they were
/// recorded.
pub fn drawn(cx: &App) -> Vec<Rc<RefCell<Drawn>>> {
    let Some(natives) = cx.try_global::<Natives>() else {
        return Vec::new();
    };
    let mut drawn: Vec<_> = natives.drawn.iter().filter_map(Weak::upgrade).collect();
    drawn.sort_by_key(|drawn| drawn.borrow().order);
    let masks: Vec<String> = drawn
        .iter()
        .map(|drawn| drawn.borrow())
        .filter(|drawn| drawn.native.private)
        .map(|drawn| format!("{}.", drawn.at))
        .collect();
    drawn.retain(|drawn| {
        let drawn = drawn.borrow();
        !drawn.native.private && !masks.iter().any(|mask| drawn.at.starts_with(mask))
    });
    drawn
}

/// Why a native press did not go in: a status and the words.
pub type Refused = (u16, String);

/// A pointer pressed and released at the middle of what the window shows
/// of `drawn`, through the window's own input dispatch, so its own click
/// listeners run as a person's click runs them. Refused when nothing of it
/// is shown, or when something drawn over it would take the press.
pub fn press(
    drawn: &Rc<RefCell<Drawn>>,
    press: &str,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), Refused> {
    if press != "click" {
        return Err((400, format!("a native element takes a click, not {press}")));
    }
    let at = {
        let drawn = drawn.borrow();
        drawn.shown.aim(&drawn.id, window)?
    };
    let from = PlatformInput::MouseMove(MouseMoveEvent {
        position: window.mouse_position(),
        ..Default::default()
    });
    window.dispatch_event(from, cx);
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
        cx,
    );
    Ok(())
}

/// Sets a native field's text to `text`, as assistive technology's
/// SetValue sets it.
pub fn type_into(
    drawn: &Rc<RefCell<Drawn>>,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), Refused> {
    let (set_value, id) = {
        let drawn = drawn.borrow();
        (drawn.native.set_value.clone(), drawn.id.clone())
    };
    let set_value = set_value.ok_or_else(|| (400, format!("{id} is not a field")))?;
    set_value(text.to_owned(), window, cx);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::a11y::Control as _;
    use crate::ax::shown::wheel;
    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, ParentElement as _, Render, Role,
        StatefulInteractiveElement as _, TestAppContext, VisualTestContext, div, px, size,
    };
    use gpui_kit::{ElementId, point};
    use std::cell::Cell;

    struct Screen {
        pressed: Rc<Cell<usize>>,
        covered: Rc<Cell<bool>>,
        gone: Rc<Cell<bool>>,
    }

    impl Render for Screen {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let pressed = self.pressed.clone();
            let send = div()
                .id("send")
                .control(Role::Button, ducktape_locale::Words::as_is("Send"))
                .w(px(80.))
                .h(px(30.))
                .on_click(move |_, _, _| pressed.set(pressed.get() + 1));
            let cover = div().id("cover").absolute().inset_0().occlude();
            div()
                .id("screen")
                .size_full()
                .relative()
                .children((!self.gone.get()).then_some(send))
                .children(self.covered.get().then_some(cover))
        }
    }

    struct Mounted {
        native: VisualTestContext,
        pressed: Rc<Cell<usize>>,
        covered: Rc<Cell<bool>>,
        gone: Rc<Cell<bool>>,
    }

    fn mounted(cx: &mut TestAppContext) -> Mounted {
        cx.update(|cx| {
            gpui_kit::init(cx);
            serve(cx);
        });
        let pressed = Rc::new(Cell::new(0));
        let covered = Rc::new(Cell::new(false));
        let gone = Rc::new(Cell::new(false));
        let screen = (pressed.clone(), covered.clone(), gone.clone());
        let window = cx.open_window(size(px(300.), px(200.)), move |_, _| Screen {
            pressed: screen.0.clone(),
            covered: screen.1.clone(),
            gone: screen.2.clone(),
        });
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        Mounted {
            native,
            pressed,
            covered,
            gone,
        }
    }

    fn redrawn(native: &mut VisualTestContext) {
        native.update(|window, cx| {
            window.refresh();
            crate::render::draw_frame(window, cx);
        });
    }

    fn send(native: &mut VisualTestContext) -> Option<Rc<RefCell<Drawn>>> {
        native.update(|_, cx| {
            drawn(cx)
                .into_iter()
                .find(|drawn| drawn.borrow().id == "send")
        })
    }

    #[gpui_kit::test]
    fn a_control_is_recorded_and_pressed_as_a_pointer_presses_it(cx: &mut TestAppContext) {
        let mut screen = mounted(cx);
        let send = send(&mut screen.native).expect("the button is recorded");
        {
            let send = send.borrow();
            assert_eq!(send.native.role, Some(Role::Button));
            assert_eq!(send.native.label.as_deref(), Some("Send"));
            assert!(send.at.ends_with("screen.send"), "{}", send.at);
            assert_eq!(send.presses(), ["click"]);
        }
        screen
            .native
            .update(|window, cx| press(&send, "click", window, cx))
            .unwrap();
        assert_eq!(screen.pressed.get(), 1);
        let refused = screen
            .native
            .update(|window, cx| press(&send, "submit", window, cx));
        assert_eq!(refused.unwrap_err().0, 400);
        assert_eq!(screen.pressed.get(), 1);
    }

    #[gpui_kit::test]
    fn a_covered_control_is_not_pressed(cx: &mut TestAppContext) {
        let mut screen = mounted(cx);
        screen.covered.set(true);
        redrawn(&mut screen.native);
        let send = send(&mut screen.native).unwrap();
        let refused = screen
            .native
            .update(|window, cx| press(&send, "click", window, cx));
        let (status, words) = refused.unwrap_err();
        assert_eq!(status, 409);
        assert!(words.contains("covered"), "{words}");
        assert_eq!(screen.pressed.get(), 0);
    }

    #[gpui_kit::test]
    fn a_control_not_drawn_is_gone(cx: &mut TestAppContext) {
        let mut screen = mounted(cx);
        assert!(send(&mut screen.native).is_some());
        screen.gone.set(true);
        redrawn(&mut screen.native);
        assert!(send(&mut screen.native).is_none());
    }

    struct List {
        pressed: Rc<RefCell<Vec<usize>>>,
        covered: bool,
    }

    impl Render for List {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let rows = (0..10).map(|row| {
                let pressed = self.pressed.clone();
                div()
                    .id(ElementId::Name(format!("row-{row}").into()))
                    .control(
                        Role::Button,
                        ducktape_locale::Words::as_is(format!("Row {row}")),
                    )
                    .w(px(80.))
                    .h(px(30.))
                    .flex_shrink_0()
                    .on_click(move |_, _, _| pressed.borrow_mut().push(row))
            });
            let list = div()
                .id("list")
                .flex()
                .flex_col()
                .w(px(100.))
                .h(px(90.))
                .overflow_y_scroll()
                .children(rows);
            let cover = div().id("cover").absolute().inset_0().occlude();
            div()
                .id("screen")
                .size_full()
                .relative()
                .child(list)
                .children(self.covered.then_some(cover))
        }
    }

    fn listed(
        cx: &mut TestAppContext,
        covered: bool,
    ) -> (VisualTestContext, Rc<RefCell<Vec<usize>>>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            serve(cx);
        });
        let pressed = Rc::new(RefCell::new(Vec::new()));
        let list = pressed.clone();
        let window = cx.open_window(size(px(300.), px(200.)), move |_, _| List {
            pressed: list.clone(),
            covered,
        });
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        (native, pressed)
    }

    fn row(native: &mut VisualTestContext, row: usize) -> Rc<RefCell<Drawn>> {
        let id = format!("row-{row}");
        native
            .update(|_, cx| drawn(cx).into_iter().find(|drawn| drawn.borrow().id == id))
            .unwrap_or_else(|| panic!("row {row} is not drawn"))
    }

    fn shown(native: &mut VisualTestContext, at: usize) -> Shown {
        row(native, at).borrow().shown.clone()
    }

    #[gpui_kit::test]
    fn a_wheel_at_a_row_scrolls_the_list_under_it(cx: &mut TestAppContext) {
        let (mut native, _) = listed(cx, false);
        let before = shown(&mut native, 1);
        let was = native.update(|window, _| before.visible(window));
        let by = point(px(0.), px(-30.));
        native.update(|window, cx| wheel(was.center(), by, window, cx));
        let after = shown(&mut native, 1);
        let now = native.update(|window, _| after.bounds(window));
        assert_eq!(now.origin.y, was.origin.y - px(30.));
    }

    #[gpui_kit::test]
    fn a_clipped_row_is_wheeled_into_view_and_pressed_once(cx: &mut TestAppContext) {
        let (mut native, pressed) = listed(cx, false);
        let clipped = shown(&mut native, 5);
        assert!(native.update(|window, _| clipped.area(window)) <= 0.);
        let by = native.update(|window, _| clipped.toward(window));
        assert_eq!(by, point(px(0.), px(-90.)));
        native.update(|window, cx| wheel(clipped.clip(window).center(), by, window, cx));
        let shows = shown(&mut native, 5);
        let left = native.update(|window, _| shows.toward(window));
        assert_eq!(left, point(px(0.), px(0.)));
        let five = row(&mut native, 5);
        native
            .update(|window, cx| press(&five, "click", window, cx))
            .unwrap();
        assert_eq!(*pressed.borrow(), [5]);
    }

    struct Clips(Rc<RefCell<Vec<usize>>>);

    impl Render for Clips {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let pressed = self.0.clone();
            let held = div()
                .id("row-7")
                .control(Role::Button, ducktape_locale::Words::as_is("Row 7"))
                .size(px(20.))
                .on_click(move |_, _, _| pressed.borrow_mut().push(7));
            let clip = div().w(px(80.)).h(px(20.)).overflow_hidden().child(held);
            div().w(px(80.)).h(px(20.)).flex_shrink_0().child(clip)
        }
    }

    struct Scrolls(gpui_kit::Entity<Clips>);

    impl Render for Scrolls {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let beside = |height: f32| div().w(px(80.)).h(px(height)).flex_shrink_0();
            div()
                .id("list")
                .flex()
                .flex_col()
                .size_full()
                .overflow_y_scroll()
                .child(beside(100.))
                .child(self.0.clone().retained())
                .child(beside(400.))
        }
    }

    #[gpui_kit::test]
    fn what_a_row_clips_is_met_where_a_scroll_has_the_row(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            serve(cx);
        });
        let pressed = Rc::new(RefCell::new(Vec::new()));
        let clips = Clips(pressed.clone());
        let window = cx.open_window(size(px(300.), px(200.)), move |_, cx| {
            Scrolls(cx.new(|_| clips))
        });
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        for top in [100., 60., 20.] {
            let held = shown(&mut native, 7);
            let (visible, toward) =
                native.update(|window, _| (held.visible(window), held.toward(window)));
            assert_eq!(visible.origin, point(px(0.), px(top)));
            assert_eq!(visible.size, size(px(20.), px(20.)));
            assert_eq!(toward, point(px(0.), px(0.)));
            let by = point(px(0.), px(-40.));
            native.update(|window, cx| wheel(point(px(200.), px(190.)), by, window, cx));
        }
        native.update(|window, cx| {
            wheel(
                point(px(200.), px(190.)),
                point(px(0.), px(40.)),
                window,
                cx,
            )
        });
        let held = row(&mut native, 7);
        native
            .update(|window, cx| press(&held, "click", window, cx))
            .unwrap();
        assert_eq!(*pressed.borrow(), [7]);
    }

    #[gpui_kit::test]
    fn a_covered_list_is_not_wheeled(cx: &mut TestAppContext) {
        let (mut native, _) = listed(cx, true);
        let first = shown(&mut native, 0);
        let (status, words) = native
            .update(|window, _| first.aim("row-0", window))
            .unwrap_err();
        assert_eq!(status, 409);
        assert!(words.contains("covered"), "{words}");
    }
}
