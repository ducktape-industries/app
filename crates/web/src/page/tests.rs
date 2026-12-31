use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ducktape_locale::Phrase;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, ScrollDelta, ScrollEvent, ScrollHandle, ScrollStrategy,
    StatefulInteractiveElement as _, Styled as _, TestAppContext, UniformListScrollHandle,
    VisualTestContext, Window, WindowId, div, point, px, uniform_list,
};

use super::{Density, Tell, density, owns_wheel, rezoom, tell};
use crate::AsksThePerson;

fn asks_nobody() -> AsksThePerson {
    Rc::new(|_| Box::pin(std::future::ready(None)))
}

struct Document {
    scroll: ScrollHandle,
    page_heard: Rc<Cell<usize>>,
}

impl Render for Document {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page_heard = self.page_heard.clone();
        let page = div().id("page").flex_shrink_0().w(px(400.)).h(px(200.));
        let page = owns_wheel(page, move |_, _, _| page_heard.set(page_heard.get() + 1));
        div()
            .id("document")
            .flex()
            .flex_col()
            .w(px(400.))
            .h(px(400.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(page)
            .child(div().flex_shrink_0().w(px(400.)).h(px(2000.)))
    }
}

fn wheel_at(visual: &mut VisualTestContext, y: f32) {
    visual.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    visual.simulate_event(ScrollEvent {
        position: point(px(100.), px(y)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
        ..ScrollEvent::default()
    });
}

#[gpui_kit::test]
fn a_wheel_over_the_page_scrolls_the_page_alone_and_one_beside_it_the_document(
    cx: &mut TestAppContext,
) {
    let scroll = ScrollHandle::new();
    let page_heard = Rc::new(Cell::new(0));
    let window = cx.add_window({
        let (scroll, page_heard) = (scroll.clone(), page_heard.clone());
        move |_, _| Document { scroll, page_heard }
    });
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    wheel_at(&mut visual, 100.);
    assert_eq!(page_heard.get(), 1);
    assert_eq!(scroll.offset().y, px(0.));
    wheel_at(&mut visual, 300.);
    assert_eq!(page_heard.get(), 1);
    assert!(scroll.offset().y < px(0.));
}

#[test]
fn a_scale_change_alone_redraws_the_page_at_the_new_scale() {
    let (scale, size) = (Cell::new(1.0), Cell::new((800, 600)));
    let settled = tell(&scale, &size, 1.0667, (800, 600));
    assert_eq!(
        settled,
        Tell {
            screen: true,
            resize: true
        }
    );
    let still = tell(&scale, &size, 1.0667, (800, 600));
    assert_eq!(
        still,
        Tell {
            screen: false,
            resize: false
        }
    );
    let wider = tell(&scale, &size, 1.0667, (900, 600));
    assert_eq!(
        wider,
        Tell {
            screen: false,
            resize: true
        }
    );
    assert_eq!((scale.get(), size.get()), (1.0667, (900, 600)));
}

#[test]
fn a_page_paints_at_the_windows_scale_whichever_side_carries_it() {
    for scale in [1.0, 1.0667, 1.177, 1.25, 2.0] {
        let Density { told, view } = density(scale);
        assert!((told * view - scale).abs() < 1e-6);
        match cfg!(target_os = "linux") {
            true => assert_eq!((told, view), (1.0, scale)),
            false => assert_eq!((told, view), (scale, 1.0)),
        }
    }
}

#[test]
fn a_page_sets_its_zoom_when_it_moves_or_the_page_is_new_not_every_turn() {
    let last = Cell::new(None);
    assert!(rezoom(&last, 0.35, false));
    assert!(!rezoom(&last, 0.35, false));
    assert!(rezoom(&last, 0.35, true));
    assert!(rezoom(&last, 0.5, false));
    assert!(!rezoom(&last, 0.5, false));
    assert_eq!(last.get(), Some(0.5));
}

#[gpui_kit::test]
fn a_page_gets_the_keys_on_press_and_cannot_move_them_after_blur(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let shared = Rc::new(super::Shared::new(
        Default::default(),
        "about:blank",
        false,
        1.,
    ));
    let window = cx.add_window({
        let shared = shared.clone();
        move |window, cx| super::Page::drawing(shared, asks_nobody(), window, cx)
    });
    let page = window.root(cx).expect("the page in its window");
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.update(|window, _| window.activate_window());
    visual.run_until_parked();
    visual.update(|window, cx| {
        assert!(window.is_window_active());
        window.draw(cx).clear(cx);
    });
    assert!(!shared.has_keys.get());
    visual.simulate_click(point(px(10.), px(10.)), gpui_kit::Modifiers::none());
    visual.update(|window, cx| {
        assert!(window.focused(cx).is_some());
        window.draw(cx).clear(cx);
    });
    assert!(shared.has_keys.get());
    shared.take_focus.set(Some(true));
    let other = visual.update(|window, cx| {
        let other = cx.focus_handle();
        window.focus(&other, cx);
        window.draw(cx).clear(cx);
        page.update(cx, |page, cx| page.settled_in(window, cx));
        other
    });
    visual.run_until_parked();
    assert!(!shared.has_keys.get());
    assert_eq!(shared.take_focus.get(), None);
    assert!(visual.update(|window, _| other.is_focused(window)));
}

#[gpui_kit::test]
fn a_popup_opens_as_the_page_is_told_and_no_draw_opens_it(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let shared = Rc::new(super::Shared::new(
        Default::default(),
        "about:blank",
        false,
        1.,
    ));
    let window = cx.add_window({
        let shared = shared.clone();
        move |window, cx| super::Page::drawing(shared, asks_nobody(), window, cx)
    });
    let page = window.root(cx).expect("the page in its window");
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    shared.open_window("about:blank".to_owned(), None);
    visual.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        page.read_with(&visual, |page, _| page.opened.is_none()),
        "a draw opened it"
    );
    visual.update(|window, cx| page.update(cx, |page, cx| page.settled_in(window, cx)));
    page.read_with(&visual, |page, _| {
        assert!(page.opened.is_some(), "the page was told and opened none")
    });
}

#[gpui_kit::test]
fn a_page_opened_before_the_engine_begins_waits_and_is_told_when_it_refuses(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let root = std::path::Path::new("profiles");
    let first = cx.update(|cx| crate::first_asked(root, cx));
    let again = cx.update(|cx| crate::first_asked(root, cx));
    assert!(first);
    assert!(!again, "one engine, however many pages ask for it");
    let window = cx.add_window(|window, cx| {
        let shared = super::Shared::new(Default::default(), "about:blank", false, 1.);
        super::Page::drawing(Rc::new(shared), asks_nobody(), window, cx)
    });
    let page = window.root(cx).expect("the page in its window");
    let told = Rc::new(RefCell::new(Vec::new()));
    cx.update(|cx| {
        let told = told.clone();
        cx.subscribe(&page, move |_, state: &crate::PageState, _| {
            told.borrow_mut().push(state.failed())
        })
        .detach();
    });
    cx.run_until_parked();
    assert!(!page.read_with(cx, |page, _| page.unavailable()));
    assert!(told.borrow().is_empty());

    assert!(!crate::began(Err(Phrase::as_is(
        "The engine did not start."
    ))));
    cx.run_until_parked();
    assert!(page.read_with(cx, |page, _| page.unavailable()));
    assert_eq!(*told.borrow(), [true]);
}

const ROWS: usize = 40;

/// Draws a page as owners do: by itself, or as the first row of a list, or not at all, keeping it.
struct Owner {
    page: Entity<super::Page>,
    draws: Draws,
    rows: UniformListScrollHandle,
}

#[derive(Clone, Copy, PartialEq)]
enum Draws {
    Page,
    Rows,
    Nothing,
}

impl Render for Owner {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page = self.page.clone();
        let is_row = |row| div().h(px(100.)).child(format!("row {row}"));
        div()
            .size(px(400.))
            .children((self.draws == Draws::Page).then(|| page.clone()))
            .children((self.draws == Draws::Rows).then(|| {
                uniform_list("rows", ROWS, move |shown, _, _| {
                    let rows =
                        shown.map(|row| is_row(row).children((row == 0).then(|| page.clone())));
                    rows.collect::<Vec<_>>()
                })
                .size_full()
                .track_scroll(&self.rows)
            }))
    }
}

/// A window read by something, and the page its owner draws there: answered, and its browser asked.
struct Read {
    visual: VisualTestContext,
    owner: Entity<Owner>,
    shared: Rc<super::Shared>,
    window: WindowId,
}

impl Read {
    fn opens(draws: Draws, cx: &mut TestAppContext) -> Self {
        let shared = Rc::new(super::Shared::new(
            Default::default(),
            "about:blank",
            false,
            1.,
        ));
        shared.state.borrow_mut().loaded = Some(crate::Loaded::Answered(404));
        let window = cx.add_window({
            let shared = shared.clone();
            move |window, cx| Owner {
                page: cx.new(|cx| super::Page::drawing(shared, asks_nobody(), window, cx)),
                draws,
                rows: UniformListScrollHandle::new(),
            }
        });
        let owner = window.root(cx).expect("the owner in its window");
        let mut visual = VisualTestContext::from_window(window.into(), cx);
        visual.update(|window, _| window.simulate_a11y());
        let mut read = Self {
            visual,
            owner,
            shared,
            window: window.window_id(),
        };
        read.draws(|_| {});
        read.shared.a11y.asks(1);
        read
    }

    fn draws(&mut self, change: impl FnOnce(&mut Owner)) {
        self.owner.update(&mut self.visual, |owner, cx| {
            change(owner);
            cx.notify();
        });
        self.visual.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn is_waited_for(&self) -> bool {
        crate::tree_owed(&[self.window]).is_some()
    }
}

#[gpui_kit::test]
fn a_page_its_owner_draws_no_more_is_not_waited_for(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut read = Read::opens(Draws::Page, cx);
    assert!(read.is_waited_for());
    read.draws(|owner| owner.draws = Draws::Nothing);
    assert!(!read.is_waited_for(), "a 404 has the owner's words");
    assert!(read.shared.a11y.asks(1), "and its browser was let go");
    read.draws(|owner| owner.draws = Draws::Page);
    assert!(read.is_waited_for(), "it is drawn again");
}

#[gpui_kit::test]
fn a_page_whose_row_is_scrolled_out_is_not_waited_for(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let mut read = Read::opens(Draws::Rows, cx);
    assert!(read.is_waited_for());
    read.draws(|owner| owner.rows.scroll_to_item(ROWS - 1, ScrollStrategy::Top));
    assert!(!read.is_waited_for(), "no frame holds it");
    assert!(read.shared.a11y.asks(1), "and its browser was let go");
    read.draws(|owner| owner.rows.scroll_to_item(0, ScrollStrategy::Top));
    assert!(read.is_waited_for(), "its row is back");
}

#[gpui_kit::test]
fn a_page_is_waited_for_by_who_reads_its_own_window(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let read = Read::opens(Draws::Page, cx);
    let mut other = Read::opens(Draws::Page, cx);
    other.draws(|owner| owner.draws = Draws::Nothing);
    assert!(read.is_waited_for());
    assert!(!other.is_waited_for());
}

/// A page made in the window its pane opened in, the window the pane goes to next, and what the page's
/// owner hears of it.
struct Moved {
    page: Entity<super::Page>,
    shared: Rc<super::Shared>,
    first: AnyWindowHandle,
    second: AnyWindowHandle,
    titles: Rc<RefCell<Vec<String>>>,
    redraws: Rc<Cell<usize>>,
}

impl Moved {
    fn opens(cx: &mut TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let mut read = Read::opens(Draws::Page, cx);
        let page = read.owner.read_with(cx, |owner, _| owner.page.clone());
        let second = cx.add_window({
            let page = page.clone();
            move |_, _| Owner {
                page,
                draws: Draws::Page,
                rows: UniformListScrollHandle::new(),
            }
        });
        let titles = Rc::new(RefCell::new(Vec::new()));
        let redraws = Rc::new(Cell::new(0));
        cx.update(|cx| {
            let (titles, redraws) = (titles.clone(), redraws.clone());
            cx.subscribe(&page, move |_, state: &crate::PageState, _| {
                titles.borrow_mut().push(state.title.clone())
            })
            .detach();
            cx.observe(&page, move |_, _| redraws.set(redraws.get() + 1))
                .detach();
        });
        Self {
            page,
            first: read.visual.update(|window, _| window.window_handle()),
            shared: read.shared,
            second: second.into(),
            titles,
            redraws,
        }
    }

    fn moves(&self, cx: &mut TestAppContext) {
        self.page
            .update(cx, |page, cx| page.set_window(self.second, cx));
        cx.run_until_parked();
    }

    fn first_closes(&self, cx: &mut TestAppContext) {
        let closed = self.first.update(cx, |_, window, _| window.remove_window());
        assert!(closed.is_ok());
        cx.run_until_parked();
    }

    fn paints(&self, title: &str, cx: &mut TestAppContext) {
        self.shared.state.borrow_mut().title = title.to_owned();
        self.shared.dirty.set(true);
        self.redraws.set(0);
        super::Page::settle(&self.page.downgrade(), &mut cx.to_async());
        cx.run_until_parked();
    }

    fn popup_is_in(&self, cx: &TestAppContext) -> Option<AnyWindowHandle> {
        self.page.read_with(cx, |page, cx| {
            let opened = page.opened.as_ref()?;
            Some(opened.page.read(cx).window)
        })
    }
}

#[gpui_kit::test]
fn a_page_goes_on_in_the_window_it_moved_to_once_the_first_is_closed(cx: &mut TestAppContext) {
    let moved = Moved::opens(cx);
    moved.moves(cx);
    moved.first_closes(cx);
    moved.shared.open_window("about:blank".to_owned(), None);
    moved.paints("Moved", cx);
    assert_eq!(*moved.titles.borrow(), ["Moved"]);
    assert!(moved.redraws.get() > 0, "what CEF painted is not drawn");
    assert_eq!(moved.popup_is_in(cx), Some(moved.second));
}

#[gpui_kit::test]
fn a_page_between_two_windows_tells_its_owner_and_its_popup_waits(cx: &mut TestAppContext) {
    let moved = Moved::opens(cx);
    moved.first_closes(cx);
    moved.shared.open_window("about:blank".to_owned(), None);
    moved.paints("Between", cx);
    assert_eq!(*moved.titles.borrow(), ["Between"]);
    assert!(moved.redraws.get() > 0, "what CEF painted is not drawn");
    assert_eq!(moved.popup_is_in(cx), None);
    moved.moves(cx);
    assert_eq!(moved.popup_is_in(cx), Some(moved.second));
}

#[gpui_kit::test]
fn a_page_and_its_popup_go_by_the_keys_of_the_window_they_moved_to(cx: &mut TestAppContext) {
    let moved = Moved::opens(cx);
    moved.shared.open_window("about:blank".to_owned(), None);
    moved.paints("Opened", cx);
    assert_eq!(moved.popup_is_in(cx), Some(moved.first));
    moved.moves(cx);
    assert_eq!(moved.popup_is_in(cx), Some(moved.second));

    moved.page.update(cx, |page, _| page.opened = None);
    let focus = moved.page.read_with(cx, |page, _| page.focus.clone());
    let takes_the_keys = |window: AnyWindowHandle, cx: &mut TestAppContext| {
        let mut visual = VisualTestContext::from_window(window, cx);
        visual.update(|window, _| window.activate_window());
        visual.run_until_parked();
        visual.update(|window, cx| {
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
        });
        visual.run_until_parked();
        moved.shared.has_keys.get()
    };
    assert!(
        !takes_the_keys(moved.first, cx),
        "its pane left that window"
    );
    assert!(takes_the_keys(moved.second, cx));
}
