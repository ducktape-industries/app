//! What goes on while the person is at another screen: a call, or a view that has their camera, their microphone or their
//! screen. A strip names each and says what of theirs is on, and a press on it goes back there.

use super::look::{self, Palette};
use super::stack::Tab;
use super::strip::{self, Stands, Strip};
use super::{Page, Root, home};
use ducktape_host::a11y::{self, Control as _};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::history::Arrival;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::motion;
use ducktape_host::render::OnNow;
use gpui_kit::{
    App, Context, Div, Edges, FontWeight, InteractiveElement as _, ParentElement as _, Pixels,
    Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, accesskit,
    div, px, svg,
};

/// What one frame draws of the seats: no page while a form stands in place of every one.
#[derive(Clone, Copy)]
pub(super) struct InSight {
    pub(super) page: Option<Page>,
    pub(super) over_all: bool,
}

const TABS_WITH_A_VIEW: [Tab; 2] = [Tab::Main, Tab::Notifications];

/// One seat out of sight in which something goes on.
#[derive(Clone)]
pub(super) struct GoingOn {
    instance: u64,
    title: Phrase,
    on: OnNow,
}

fn says(on: OnNow) -> Phrase {
    match (on.camera, on.microphone, on.screen) {
        (true, true, true) => phrase!(camera_microphone_and_screen_sharing_on),
        (true, true, false) => phrase!(camera_and_microphone_on),
        (true, false, true) => phrase!(camera_and_screen_sharing_on),
        (false, true, true) => phrase!(microphone_and_screen_sharing_on),
        (true, false, false) => phrase!(camera_on),
        (false, true, false) => phrase!(microphone_on),
        (false, false, true) => phrase!(screen_sharing_on),
        (false, false, false) => phrase!(microphone_and_camera_off),
    }
}

fn icon(on: OnNow) -> &'static str {
    match (on.screen, on.camera, on.microphone) {
        (true, _, _) => "icons/monitor-up.svg",
        (false, true, _) => "icons/video.svg",
        (false, false, true) => "icons/mic.svg",
        (false, false, false) => "icons/headphones.svg",
    }
}

fn row(
    going: &GoingOn,
    leads_back: bool,
    safe: &Edges<Pixels>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Stateful<Div> {
    let (t, ink) = (Tongue::of(cx), palette.background());
    let instance = going.instance;
    let (title, on) = (going.title.said(t), says(going.on).said(t));
    let back_said = say!(t, return_);
    let id = SharedString::from(format!("going-on/{instance}"));
    let icon = (!palette.stacked()).then(|| {
        svg()
            .path(icon(going.on))
            .flex_none()
            .size(px(look::ICON_SHEET))
            .text_color(ink)
    });
    let heading = palette.line(look::BODY, FontWeight::MEDIUM, ink);
    let caption = palette.text(look::SECONDARY, FontWeight::NORMAL, ink);
    let words = div()
        .min_w_0()
        .child(heading.child(title.clone()))
        .child(caption.child(on.clone()));
    let back = palette
        .text(look::BODY, FontWeight::MEDIUM, ink)
        .flex_none()
        .child(back_said.clone());
    let both = look::apart(div().flex_1().min_w_0(), palette)
        .child(words)
        .children(leads_back.then_some(back));
    let row = div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .w_full()
        .min_h(px(look::HIT))
        .pl(safe.left + px(look::GUTTER))
        .pr(safe.right + px(look::GUTTER))
        .py(px(look::gap::SM))
        .flex()
        .items_center()
        .gap(px(look::gap::LG))
        .children(icon)
        .child(both);
    if !leads_back {
        let told = Words::joined([title, on], ", ");
        return a11y::live(row, Role::Status, accesskit::Live::Polite, told);
    }
    let row = row
        .control(Role::Button, Words::joined([title, back_said], ", "))
        .aria_description(SharedString::from(on))
        .active(|style| style.opacity(look::PRESSED))
        .on_press(cx.listener(move |root, _, window, cx| root.goes_back_to(instance, window, cx)));
    a11y::keyboard(row, ink)
}

impl Root {
    fn goes_on_elsewhere(&self, in_sight: InSight, cx: &App) -> Vec<GoingOn> {
        let stack = self.stack.read(cx);
        let of_the_tabs = (TABS_WITH_A_VIEW.into_iter())
            .filter(|tab| in_sight.page != Some(Page::Root(*tab)))
            .filter_map(|tab| stack.at_the_root_of(tab));
        let opened = (stack.open().iter())
            .map(|opened| (opened.program, opened.instance))
            .filter(|(_, instance)| in_sight.page.and_then(Page::instance) != Some(*instance));
        let over_all = stack.over_all().filter(|_| !in_sight.over_all);
        let seats = self.shared.seats.read(cx);
        let elsewhere = opened.chain(of_the_tabs).chain(over_all);
        let goes_on = elsewhere.filter_map(|(program, instance)| {
            let on = seats.seat(instance)?.read(cx).goes_on()?;
            let title = self.panes.title(instance).map(str::to_owned);
            let title = title.map_or_else(
                || home::name_in(home::row_of(self.drawn.rows(cx), program).as_ref(), program),
                Phrase::as_is,
            );
            Some(GoingOn {
                instance,
                title,
                on,
            })
        });
        goes_on.collect()
    }

    pub(super) fn going_on_strip(
        &mut self,
        in_sight: InSight,
        safe: &Edges<Pixels>,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Strip> {
        let going = self.goes_on_elsewhere(in_sight, cx);
        let going = (!going.is_empty()).then_some(going);
        let slide = motion::idiom().sheet;
        let shown = motion::follow(&mut self.drawn_going_on, going, (slide, slide), window, cx)?;
        let rows = |cx: &mut Context<Self>| {
            let rows: Vec<_> = (shown.what.iter())
                .map(|going| row(going, in_sight.page.is_some(), safe, palette, cx))
                .collect();
            div().flex().flex_col().children(rows)
        };
        let width = window.viewport_size().width;
        let measured = rows(cx).w(width);
        let stands = Stands {
            top: safe.top,
            width,
            tall: strip::tall(measured, width, window, cx),
            ground: palette.success(),
        };
        let whole = rows(cx);
        Some(Strip::of("going-on", stands, shown.at(), whole))
    }

    fn goes_back_to(&mut self, instance: u64, window: &mut Window, cx: &mut Context<Self>) {
        let stack = self.stack.read(cx);
        let is_it = |seat: Option<(&str, u64)>| seat.is_some_and(|(_, seated)| seated == instance);
        if is_it(stack.over_all()) {
            if self.is_the_screen_covered(cx) {
                return self.back(cx);
            }
            window.blur(cx);
            return cx.notify();
        }
        let shows_it = |tab: &Tab| is_it(stack.at_the_root_of(*tab));
        if let Some(tab) = TABS_WITH_A_VIEW.into_iter().find(shows_it) {
            return self.go_to_as_it_was_left(tab, cx);
        }
        let from = self.page(cx);
        self.paging = None;
        self.drawer = None;
        self.set_sheet(None, cx);
        self.keep_pages(0, cx);
        self.moves_the_stack(cx, |stack| stack.push_seat(instance, Arrival::Front));
        self.moved(from, false, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_each_of_the_persons_that_is_on_and_no_other() {
        for of_eight in 0..8 {
            let [camera, microphone, screen] = [1, 2, 4].map(|bit| of_eight & bit != 0);
            let on = OnNow {
                camera,
                microphone,
                screen,
            };
            let nothing_is_on = on == OnNow::default();
            for (t, names, switched) in [
                (
                    Tongue::ENGLISH,
                    ["camera", "microphone", "screen"],
                    ["on", "off"],
                ),
                (
                    Tongue::brought("ko"),
                    ["카메라", "마이크", "화면"],
                    ["켜짐", "꺼짐"],
                ),
            ] {
                let said = says(on).said(t).as_str().to_lowercase();
                assert!(
                    said.ends_with(switched[usize::from(nothing_is_on)]),
                    "{said}"
                );
                let named = names.map(|name| said.contains(name));
                let told = match nothing_is_on {
                    true => [true, true, false],
                    false => [camera, microphone, screen],
                };
                assert_eq!(named, told, "{said}");
            }
        }
    }
}
