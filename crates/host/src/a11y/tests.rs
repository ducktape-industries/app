//! What the shells' own controls share, walked as a person with a keyboard walks them.
use super::*;
use crate::locale::Words;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    AnyView, AppContext as _, Entity, Modifiers, MouseButton, Pixels, ScrollHandle, TestAppContext,
    VisualTestContext, point, px,
};

/// Rows in a scroller half of them stand below, itself in a scroller it stands below.
struct Rows {
    outer: ScrollHandle,
    inner: ScrollHandle,
    rows: Vec<FocusHandle>,
}

const ROW: f32 = 40.;

impl Rows {
    fn drawn(cx: &mut TestAppContext) -> (Entity<Self>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        cx.add_window_view(|_, cx| Self {
            outer: ScrollHandle::new(),
            inner: ScrollHandle::new(),
            rows: (0..10).map(|_| cx.focus_handle().tab_stop(true)).collect(),
        })
    }
}

fn page(id: &'static str, scroll: &ScrollHandle) -> Stateful<gpui_kit::Div> {
    let page = div().id(id).w(px(100.)).h(px(100.)).flex_shrink_0();
    scrolls(
        page.overflow_y_scroll().track_scroll(scroll),
        Role::Group,
        Words::as_is(id),
        gpui_kit::black(),
    )
}

impl gpui_kit::Render for Rows {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let rows = self.rows.iter().enumerate().map(|(nth, focus)| {
            let row = div().id(nth).control(Role::Button, Words::as_is("Row"));
            focus_shown(row.track_focus(focus), gpui_kit::black()).h(px(ROW))
        });
        let above = div().h(px(150.));
        page("outer", &self.outer)
            .child(above)
            .child(page("inner", &self.inner).children(rows))
    }
}

fn drawn(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
}

fn by_a_key(nth: usize, rows: &Entity<Rows>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("tab");
    rows.update_in(cx, |rows, window, cx| rows.rows[nth].focus(window, cx));
    drawn(cx);
}

fn stood(rows: &Entity<Rows>, cx: &mut VisualTestContext) -> (f32, f32) {
    let of = |scroll: &ScrollHandle| f32::from(scroll.offset().y);
    rows.read_with(cx, |rows, _| (of(&rows.outer), of(&rows.inner)))
}

#[gpui_kit::test]
fn a_control_the_keys_come_to_is_shown_by_every_scroller_around_it(cx: &mut TestAppContext) {
    let (rows, cx) = Rows::drawn(cx);
    drawn(cx);
    assert_eq!(stood(&rows, cx), (0., 0.));
    by_a_key(5, &rows, cx);
    let to_its_end = 100. - 6. * ROW;
    assert_eq!(stood(&rows, cx), (-150., to_its_end));
    by_a_key(0, &rows, cx);
    assert_eq!(stood(&rows, cx).1, 0.);
}

#[gpui_kit::test]
fn a_control_whose_edge_is_marked_wears_the_apps_ring_and_keeps_the_shadow_it_throws(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let thrown = || gpui_kit::BoxShadow {
        inset: false,
        ..ring(gpui_kit::black())
    };
    let style = |mut drawn: gpui_kit::Div| drawn.style().clone();
    let raised = style(div().shadow(vec![thrown()]));
    cx.update(|cx| {
        let [beside, line] = ring_seen_on_any_colour(cx).try_into().unwrap();
        let ringed = Some(vec![thrown(), beside, line]);
        let blue = || div().border_color(gpui_kit::blue());
        for said in [
            blue(),
            blue().shadow(vec![thrown(), ring(gpui_kit::blue())]),
        ] {
            let worn = with_the_apps_ring(style(said), &raised, cx);
            assert_eq!(worn.box_shadow, ringed);
        }
        let fades = style(div().opacity(0.5));
        assert_eq!(with_the_apps_ring(fades.clone(), &raised, cx), fades);
    });
}

#[gpui_kit::test]
fn a_control_shown_once_leaves_the_page_where_it_is_scrolled_after(cx: &mut TestAppContext) {
    let (rows, cx) = Rows::drawn(cx);
    by_a_key(5, &rows, cx);
    rows.update(cx, |rows, cx| {
        rows.inner.set_offset(point(px(0.), px(0.)));
        cx.notify();
    });
    drawn(cx);
    assert_eq!(stood(&rows, cx).1, 0.);
}

#[gpui_kit::test]
fn a_press_moves_no_page_nor_the_first_key_after_it(cx: &mut TestAppContext) {
    let (rows, cx) = Rows::drawn(cx);
    drawn(cx);
    cx.simulate_mouse_down(point(px(1.), px(1.)), MouseButton::Left, Modifiers::none());
    rows.update_in(cx, |rows, window, cx| rows.rows[5].focus(window, cx));
    drawn(cx);
    assert_eq!(stood(&rows, cx), (0., 0.));
    cx.simulate_keystrokes("a");
    drawn(cx);
    assert_eq!(stood(&rows, cx), (0., 0.));
}

/// A padded page that holds one thing `tall`.
struct Padded {
    scroll: ScrollHandle,
    tall: f32,
}

impl gpui_kit::Render for Padded {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        page("padded", &self.scroll)
            .p(px(20.))
            .child(div().h(px(self.tall)))
    }
}

#[gpui_kit::test]
fn a_padded_page_scrolls_to_its_padding_and_is_no_stop_where_all_of_it_shows(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (padded, cx) = cx.add_window_view(|_, _| Padded {
        scroll: ScrollHandle::new(),
        tall: 60.,
    });
    drawn(cx);
    let reach = |padded: &Entity<Padded>, cx: &mut VisualTestContext| {
        padded.read_with(cx, |padded, _| f32::from(padded.scroll.max_offset().y))
    };
    assert_eq!(reach(&padded, cx), 0.);
    cx.update(|window, cx| {
        window.focus_next(cx);
        assert!(window.focused(cx).is_none(), "nothing to scroll to");
    });
    padded.update(cx, |padded, cx| {
        padded.tall = 100.;
        cx.notify();
    });
    drawn(cx);
    assert_eq!(reach(&padded, cx), 40.);
    cx.update(|window, cx| {
        window.focus_next(cx);
        assert!(window.focused(cx).is_some(), "the keys read the rest");
    });
}

/// A field below what its page shows.
struct Typed {
    scroll: ScrollHandle,
    field: Entity<InputState>,
}

impl gpui_kit::Render for Typed {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let field = text_field("field", &self.field, div().h(px(ROW)));
        page("typed", &self.scroll)
            .child(div().h(px(150.)))
            .child(field.control(Role::TextInput, Words::as_is("Field")))
    }
}

#[gpui_kit::test]
fn a_field_the_keys_come_to_is_shown_as_any_control_is(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (typed, cx) = cx.add_window_view(|window, cx| Typed {
        scroll: ScrollHandle::new(),
        field: cx.new(|cx| InputState::new(window, cx)),
    });
    drawn(cx);
    cx.simulate_keystrokes("tab");
    typed.update_in(cx, |typed, window, cx| {
        typed.field.update(cx, |field, cx| field.focus(window, cx))
    });
    drawn(cx);
    let stands = typed.read_with(cx, |typed, _| f32::from(typed.scroll.offset().y));
    assert_eq!(stands, 100. - 150. - ROW);
}

struct Text {
    scroll: ScrollHandle,
    tall: Pixels,
}

impl gpui_kit::Render for Text {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        page("text", &self.scroll).child(div().h(self.tall))
    }
}

/// How far a page of text `tall` is read after each of `keys`, once Tab was pressed, and whether it
/// was a stop.
fn read(tall: f32, keys: &[&str], cx: &mut TestAppContext) -> (bool, Vec<f32>) {
    cx.update(gpui_kit::init);
    let (text, cx) = cx.add_window_view(|_, _| Text {
        scroll: ScrollHandle::new(),
        tall: px(tall),
    });
    drawn(cx);
    let is_a_stop = cx.update(|window, cx| {
        window.focus_next(cx);
        window.focused(cx).is_some()
    });
    drawn(cx);
    let read = keys.iter().map(|key| {
        cx.simulate_keystrokes(key);
        drawn(cx);
        text.read_with(cx, |text, _| f32::from(text.scroll.offset().y))
    });
    (is_a_stop, read.collect())
}

#[gpui_kit::test]
fn text_longer_than_its_page_is_a_stop_and_keys_read_it_to_its_end(cx: &mut TestAppContext) {
    let (is_a_stop, read) = read(500., &["down", "up", "end", "down", "home"], cx);
    assert!(is_a_stop);
    let [line, back, end, past, home] = read[..] else {
        panic!("{read:?}");
    };
    assert!(line < 0. && line > -100., "a line is {line}");
    assert_eq!([back, end, past, home], [0., -400., -400., 0.]);
}

#[gpui_kit::test]
fn text_that_fits_its_page_is_no_stop(cx: &mut TestAppContext) {
    assert_eq!(read(80., &["end"], cx), (false, vec![0.]));
}

struct Still;

impl gpui_kit::Render for Still {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("still")
            .control(Role::Label, Words::as_is("Still"))
    }
}

/// A view that is drawn once, beside a control and in what has the keys at first.
struct Beside {
    still: Entity<Still>,
    around: FocusHandle,
    inside: FocusHandle,
}

impl gpui_kit::Render for Beside {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let kept = gpui_kit::StyleRefinement::default().size(px(10.));
        let inside = div()
            .id("inside")
            .control(Role::Button, Words::as_is("Inside"));
        div()
            .id("around")
            .control(Role::Group, Words::as_is("Around"))
            .track_focus(&self.around)
            .child(AnyView::from(self.still.clone()).cached(kept))
            .child(inside.track_focus(&self.inside))
    }
}

/// A view taken as it was last drawn says nothing of a focus outside it.
#[gpui_kit::test]
fn a_kept_view_carries_no_focus_but_its_own(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (beside, cx) = cx.add_window_view(|_, cx| Beside {
        still: cx.new(|_| Still),
        around: cx.focus_handle(),
        inside: cx.focus_handle(),
    });
    cx.update(|window, _| window.simulate_a11y());
    let mut told = |inside: bool| {
        beside.update_in(cx, |beside, window, cx| {
            let to = match inside {
                true => &beside.inside,
                false => &beside.around,
            };
            to.clone().focus(window, cx);
        });
        drawn(cx);
        cx.update(|window, _| {
            let tree = window.sent_a11y_tree().expect("a tree was sent");
            let focused = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
            focused.expect("the focus is a node").1.role()
        })
    };
    told(false);
    assert_eq!(told(false), Role::Group);
    assert_eq!(told(true), Role::Button);
    assert_eq!(told(false), Role::Group);
}

struct Pressed {
    times: usize,
}

impl gpui_kit::Render for Pressed {
    fn render(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let room = window.viewport_size();
        div().w(room.width).h(room.height).child(
            div()
                .id("far")
                .debug_selector(|| "far".to_owned())
                .absolute()
                .right_0()
                .bottom_0()
                .size(px(20.))
                .on_click(cx.listener(|this, _, _, _| this.times += 1)),
        )
    }
}

#[gpui_kit::test]
fn a_window_drawn_larger_is_pressed_where_it_is_drawn(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, _| Pressed { times: 0 });
    let (room, scale) = cx.update(|window, _| (window.viewport_size(), window.scale_factor()));
    cx.update(|window, cx| window.set_zoom(2., cx));
    drawn(cx);
    cx.update(|window, _| {
        assert_eq!(window.viewport_size(), room.map(|side| side / 2.));
        assert_eq!(window.scale_factor(), scale * 2.);
    });
    let far = cx.debug_bounds("far").expect("the control is drawn");
    assert_eq!(far.bottom_right(), point(room.width / 2., room.height / 2.));
    let corner = point(room.width, room.height);
    cx.simulate_click(corner - point(px(30.), px(30.)), Modifiers::none());
    assert_eq!(view.read_with(cx, |view, _| view.times), 1);
    cx.simulate_click(corner - point(px(50.), px(50.)), Modifiers::none());
    assert_eq!(view.read_with(cx, |view, _| view.times), 1, "beside it");

    cx.update(|window, cx| window.set_zoom(1., cx));
    drawn(cx);
    cx.update(|window, _| assert_eq!(window.viewport_size(), room));
}

/// A composite of two items, its Tab stop on the first, under what has the keys at first.
struct Picks {
    around: FocusHandle,
    typed_in: FocusHandle,
    stop: FocusHandle,
}

impl gpui_kit::Render for Picks {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let row = |id: &'static str| div().id(id).h(px(ROW));
        let items = ["first", "second"].map(|id| {
            let item = row(id).control(Role::Tab, Words::as_is(id));
            let stop = (id == "first").then_some(&self.stop);
            roving_item(item, stop, gpui_kit::black())
        });
        row("around")
            .size_full()
            .track_focus(&self.around)
            .child(row("typed-in").track_focus(&self.typed_in))
            .children(items)
    }
}

/// So what lies around the item hears that the press is taken, and a caret stays where it was.
#[gpui_kit::test]
fn a_press_on_any_item_of_a_composite_is_its_own_and_moves_no_focus(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (picks, cx) = cx.add_window_view(|_, cx| Picks {
        around: cx.focus_handle(),
        typed_in: cx.focus_handle(),
        stop: cx.focus_handle().tab_stop(true),
    });
    drawn(cx);
    let typed_in = picks.read_with(cx, |picks, _| picks.typed_in.clone());
    for nth in [0., 1., 2.] {
        let middle = point(px(1.), px(ROW * (nth + 0.5)));
        cx.simulate_click(middle, Modifiers::none());
        drawn(cx);
        assert!(cx.update(|window, _| typed_in.is_focused(window)), "{nth}");
    }
}
