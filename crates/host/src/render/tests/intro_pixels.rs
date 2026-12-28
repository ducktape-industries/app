//! The intro as a real renderer draws it: its figure stands on the page, though no picture of it was ever read back or uploaded.
use super::picture_pixels::{RenderingApp, rendering_app};
use super::*;
use crate::intro::Intro;
use crate::session::{Prefs, Screen, Slice};
use gpui_kit::{AnyWindowHandle, KeyDownEvent, PlatformInput};
use std::time::Duration;

const PHONE: (f32, f32) = (402., 874.);

pub(super) struct Page(pub(super) Entity<Intro>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().relative().size_full().child(self.0.clone())
    }
}

pub(super) fn page((wide, high): (f32, f32), cx: &mut RenderingApp) -> AnyWindowHandle {
    let opened = cx.open_window(size(px(wide), px(high)), |window, cx| {
        crate::locale::choose(Some("en"), cx);
        let mut prefs = Prefs::load();
        prefs.intro_waits = true;
        let prefs = cx.new(|_| Slice::new(prefs));
        let screen = cx.new(|_| Slice::new(Screen::Connect));
        let intro = Intro::waiting(&prefs, &screen, px(0.), window, cx).expect("it waits");
        window.activate_window();
        cx.new(|_| Page(intro))
    });
    opened.unwrap().into()
}

pub(super) fn goes_on(window: AnyWindowHandle, by: Duration, cx: &mut RenderingApp) {
    cx.advance_clock(by);
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.simulate_next_frame(cx);
        window.simulate_motion(cx);
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

fn after(tenths: u32, window: AnyWindowHandle, cx: &mut RenderingApp) -> image::RgbaImage {
    for _ in 0..tenths {
        goes_on(window, Duration::from_millis(100), cx);
    }
    cx.capture_screenshot(window).unwrap()
}

/// The share of points of the figure's room that are of another color than the page's corner.
fn inked(shot: &image::RgbaImage) -> f32 {
    let page = shot.get_pixel(2, 2).0;
    let rows = shot.height() * 14 / 100..shot.height() * 44 / 100;
    let room = rows.flat_map(|y| (0..shot.width()).map(move |x| (x, y)));
    let (mut all, mut ink) = (0., 0.);
    for (x, y) in room {
        all += 1.;
        let point = shot.get_pixel(x, y).0;
        ink += f32::from(u8::from(point[1].abs_diff(page[1]) > 64));
    }
    ink / all
}

#[test]
fn the_figure_stands_on_its_page_and_another_on_the_next() {
    let mut cx = rendering_app(Arc::new(()));
    let window = page(PHONE, &mut cx);
    let first = after(16, window, &mut cx);
    assert!(inked(&first) > 0.03, "no roll: {}", inked(&first));
    let later = after(3, window, &mut cx);
    assert!(first != later, "a figure stands still on a page at rest");
    let next = PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke::parse("right").unwrap(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.update_window(window, |_, window, cx| window.dispatch_event(next, cx))
        .unwrap();
    let second = after(16, window, &mut cx);
    assert!(inked(&second) > 0.03, "no pond: {}", inked(&second));
    assert!(first != second, "the page never turned");
}
