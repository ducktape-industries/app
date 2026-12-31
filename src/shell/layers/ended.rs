//! What stands for the network in use once it is over, in place of its workspace: that it ended, who ended it and when,
//! what became of what was in it, and the ways on, beside the other networks this computer is in.

use super::super::entities::{EndedDrawn, Overlay, Removes, SettingsPage};
use super::super::ink::{self, BODY, Ink, Kind, LARGE, Press, sans};
use super::super::theme;
use super::chrome::worn_at;
use super::teardown::told_by;
use super::{BAR, WindowRoot};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{End, KnownNetwork, NetworkAction, TakingBack};
use ducktape_host::teardown::{Chain, Why};
use gpui_kit::*;

const MARK: f32 = 72.;
const COLUMN: f32 = 440.;
const GUTTER: f32 = 14.;

impl WindowRoot {
    pub(super) fn end_drawn(
        &self,
        ended: &EndedDrawn,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let over = &ended.over;
        let label = over.network.label();
        let (title, says, left) = (End::title(&label, t), over.end.says(t), over.left.says(t));
        let head = div()
            .h(px(BAR))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .pl(px(theme::traffic_lights(window).unwrap_or(GUTTER)))
            .pr(px(GUTTER))
            .border_b_1()
            .border_color(ink.line)
            .child(
                (sans(500, BODY).min_w_0().truncate())
                    .child(ink::words("ended/network", Words::as_is(label))),
            );
        let line = |id: &'static str, said: Words| {
            (sans(400, BODY).text_color(ink.muted)).child(ink::words(id, said))
        };
        let verbs = ended.removes.map(|removes| {
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(12.))
                .child(self.removes(&over.network, removes, ink, t))
                .child(self.goes_to_another(ink, t))
        });
        let looks = over.can_be_seen.then(|| {
            let (root, chain) = (cx.weak_entity(), over.network.chain());
            let look = move |cx: &mut App| {
                let _ = root.update(cx, |root, cx| root.goes_past_the_end(chain.clone(), cx));
            };
            ink::link_running("ended/look", say!(t, see_what_was_open), look, true, ink)
        });
        let taking_back = ended.taking_back.as_ref();
        let goes_on = (over.can_go_on).then(|| self.goes_on(&over.network, taking_back, ink, t));
        let still_over = taking_back.and_then(|taking| taking.still_over.as_ref());
        let still_over = still_over.map(|why| line("ended/still-over", why_still_over(why, t)));
        let links = (looks.is_some() || goes_on.is_some()).then(|| {
            let links = div().flex().flex_wrap().justify_center().gap(px(24.));
            links.children(looks).children(goes_on)
        });
        let said = Words::joined([title.clone(), says.clone()], ". ");
        let said = Words::joined([said, left.clone()], " ");
        let column = crate::a11y::live(
            div().id("ended"),
            Role::Status,
            accesskit::Live::Polite,
            said,
        )
        .m_auto()
        .max_w(px(COLUMN))
        .p(px(24.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(24.))
        .text_center()
        .child(worn_at(&over.network, MARK, LARGE, ink))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .child(ink::h1("ended/title", title, ink))
                .child(line("ended/says", says))
                .child(line("ended/left", left)),
        )
        .children(verbs)
        .children(links)
        .children(still_over);
        let overlays = self.overlays.clone();
        let page = div()
            .id("ended/page")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .overflow_y_scroll()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                overlays.update(cx, |overlays, cx| {
                    if let Some(menu @ Overlay::Menu(_)) = *overlays.get() {
                        overlays.close(menu, cx);
                    }
                })
            })
            .child(column);
        let rail = (self.chrome.as_ref()).map(|chrome| chrome.read(cx).rail_alone());
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(head)
            .child(div().flex_1().min_h_0().flex().children(rail).child(page))
            .into_any_element()
    }

    fn removes(
        &self,
        network: &KnownNetwork,
        removes: Removes,
        ink: &Ink,
        t: Tongue,
    ) -> AnyElement {
        let (windows, session) = (self.app.windows.clone(), self.app.session.clone());
        let teardown = self.app.net.teardown.clone();
        let node = network.node().to_owned();
        let (chain, place) = (Chain::from(network), network.place());
        let run = move |cx: &mut App| match removes {
            Removes::Unread => {}
            Removes::Forgets => {
                let leave = NetworkAction::Leave(node.clone());
                windows.update(cx, |windows, cx| windows.act(leave, &session, cx));
            }
            Removes::AsksToForget => {
                windows.update(cx, |windows, cx| windows.ask_to_forget(place.clone(), cx));
            }
            Removes::EndsItsNode => {
                teardown.update(cx, |teardown, cx| teardown.open(chain.clone(), cx));
                let page = Some(SettingsPage::Networks);
                windows.update(cx, |windows, cx| windows.open_settings(page, cx));
            }
        };
        let press = match removes {
            Removes::Unread => Press::Off,
            Removes::Forgets | Removes::AsksToForget | Removes::EndsItsNode => Press::Ready,
        };
        let label = say!(t, remove_from_this_computer);
        ink::button("ended/remove", label, Kind::Primary, run, press, ink)
    }

    fn goes_on(
        &self,
        network: &KnownNetwork,
        taking_back: Option<&TakingBack>,
        ink: &Ink,
        t: Tongue,
    ) -> AnyElement {
        let (teardown, chain) = (self.app.net.teardown.clone(), Chain::from(network));
        let run = move |cx: &mut App| {
            teardown.update(cx, |teardown, cx| teardown.take_back(chain.clone(), cx))
        };
        let is_asked = taking_back.is_some_and(|taking| taking.still_over.is_none());
        let press = match is_asked {
            true => Press::Busy,
            false => Press::Ready,
        };
        ink::link_pressed(
            "ended/goes-on",
            say!(t, keep_it_going),
            run,
            true,
            press,
            ink,
        )
    }

    fn goes_to_another(&self, ink: &Ink, t: Tongue) -> AnyElement {
        let (windows, session) = (self.app.windows.clone(), self.app.session.clone());
        let run = move |cx: &mut App| {
            windows.update(cx, |windows, cx| {
                windows.act(NetworkAction::Add, &session, cx)
            })
        };
        let label = say!(t, start_or_join_another);
        ink::button("ended/another", label, Kind::Secondary, run, false, ink)
    }
}

fn why_still_over(why: &Why, t: Tongue) -> Words {
    told_by(why, t).unwrap_or_else(|| {
        let logged = say!(t, apps_log_says_why_settings);
        Words::joined([say!(t, it_could_not_be_kept_going), logged], " ")
    })
}
