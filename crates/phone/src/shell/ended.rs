//! What stands for the network in use once it is over, in place of its tabs and programs: that it ended, who ended it and
//! when, what became of what was in it, and the ways on. Settings and the networks this phone knows stay reachable, by
//! the drawer.

use super::look::{self, Palette, Spoken as _};
use super::sheet::Sheet;
use super::{Layer, Page, Root, join, network, networks};
use ducktape_host::a11y;
use ducktape_host::contract;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{End, KnownNetwork, Left, NetworkAction, Over, keeps_networks};
use gpui_kit::accesskit::Live;
use gpui_kit::{
    App, Context, Div, FontWeight, InteractiveElement as _, ParentElement as _, Role, Stateful,
    Styled as _, Window, div, px,
};

const COLUMN: f32 = 320.;

impl Root {
    pub(super) fn the_end<'a>(&self, cx: &'a App) -> Option<&'a Over> {
        let over = self.drawn.over(cx)?;
        let is_past =
            self.past_the_end_of.is_some() && self.past_the_end_of == over.network.chain();
        (!is_past).then_some(over)
    }

    pub(super) fn or_the_end(&self, page: Page, cx: &App) -> Page {
        let is_the_networks = match page {
            Page::Root(tab) => tab != super::Tab::Account,
            Page::Program(..) | Page::Group(_) => true,
            Page::About(_) | Page::Network(_) | Page::Ended => false,
        };
        match is_the_networks && self.the_end(cx).is_some() {
            true => Page::Ended,
            false => page,
        }
    }

    pub(super) fn is_paged_over(&self, cx: &App) -> bool {
        !self.pages_over(cx).is_empty() || self.page(cx) == Page::Ended
    }

    pub(super) fn join_step(&self, cx: &App) -> Option<join::Step> {
        let step = join::step(*self.shared.screen.read(cx).get());
        step.filter(|_| self.the_end(cx).is_none())
    }

    pub(super) fn joins(&self, cx: &App) -> bool {
        self.drawn.joining(cx) && self.the_end(cx).is_none()
    }

    pub(super) fn shows_the_end(&mut self, cx: &mut Context<Self>) {
        self.past_the_end_of = None;
        cx.notify();
    }

    fn goes_past_the_end(&mut self, chain: Option<String>, cx: &mut Context<Self>) {
        self.past_the_end_of = chain;
        cx.notify();
    }

    pub(super) fn end_screen(
        &self,
        drawn: Layer,
        window: &Window,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let over = self.the_end(cx)?;
        let t = Tongue::of(cx);
        let shown = self.root_shown(drawn, cx);
        let under_the_name = match shown.heading.connecting {
            true => networks::caption(&shown.heading, Words::default(), t),
            false => Words::default(),
        };
        let header =
            networks::header(&shown, under_the_name, false, None, palette, window, cx).border_b_0();
        let says = look::scrolls("ended/page", End::title(&over.network.label(), t), palette)
            .flex_1()
            .flex()
            .child(says(over, palette, t));
        Some(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(header)
                .child(says)
                .child(self.goes_on(over, palette, cx)),
        )
    }

    fn goes_on(&self, over: &Over, palette: Palette, cx: &Context<Self>) -> Div {
        let t = Tongue::of(cx);
        let button = |id, label, kind| join::button(id, label, kind, None, false, palette).w_full();
        let verbs = keeps_networks().then(|| {
            let device = contract::os().facts().device_noun.said(t);
            let (named, left) = (network::key(&over.network), over.left);
            let removes = button(
                "ended/remove",
                say!(t, remove_from_this_device, device),
                join::Kind::Primary,
            )
            .on_press(cx.listener(move |root, _, window, cx| match left {
                Left::Gone => root.forget_network(named, window, cx),
                Left::Going | Left::KeptHere => root.show(Sheet::ForgetNetwork(named), cx),
            }));
            let another = button(
                "ended/another",
                say!(t, start_or_join_another),
                join::Kind::Secondary,
            )
            .on_press(cx.listener(|root, _, window, cx| {
                root.act(NetworkAction::Add, window, cx);
            }));
            [removes, another]
        });
        let looks = over.can_be_seen.then(|| {
            let chain = over.network.chain();
            button("ended/look", say!(t, see_what_was_open), join::Kind::Quiet).on_press(
                cx.listener(move |root, _, _, cx| {
                    root.goes_past_the_end(chain.clone(), cx);
                }),
            )
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(look::gap::SM))
            .p(px(look::GUTTER))
            .children(verbs.into_iter().flatten())
            .children(looks)
    }
}

fn says(over: &Over, palette: Palette, t: Tongue) -> Stateful<Div> {
    let label = over.network.label();
    let (title, says, left) = (End::title(&label, t), over.end.says(t), over.left.says(t));
    let said = Words::joined([title.clone(), says.clone()], ". ");
    let said = Words::joined([said, left.clone()], " ");
    let line = |id: &'static str, said: Words| {
        palette
            .text(look::BODY, FontWeight::NORMAL, palette.muted())
            .says(id, said)
    };
    a11y::live(div().id("ended"), Role::Status, Live::Polite, said)
        .debug_selector(|| "ended".to_owned())
        .m_auto()
        .max_w(px(COLUMN))
        .p(px(look::GUTTER))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(look::gap::XL))
        .text_center()
        .child(its_mark(&over.network, &label, palette))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(look::gap::XS))
                .child(
                    palette
                        .text(look::TITLE, FontWeight::MEDIUM, palette.foreground())
                        .heads("ended/title", 2, title),
                )
                .child(line("ended/says", says))
                .child(line("ended/left", left)),
        )
}

fn its_mark(network: &KnownNetwork, label: &str, palette: Palette) -> Div {
    let mark = networks::mark(label, &network.mark, network::HERO, palette);
    networks::faint_once(true, mark)
}
