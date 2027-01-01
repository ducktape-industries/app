//! The page of how this phone checks that it is its person: all that stands on it is `session::checks`'s, drawn here as the
//! app's pages are. What was pressed there is kept while another screen of the app's own is over it, such as the one that
//! makes recovery words, and goes on from there.
use super::look::{self, Palette, Spoken as _};
use super::row::{Line, Row};
use super::{Page, Root, about, join};
use ducktape_host::a11y::{self, Control as _, Patch};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::Tongue;
use ducktape_host::motion::loading_circle;
use ducktape_host::runtime::{intern, pages};
use ducktape_host::session::checks::{
    self, Button, Checks, ChecksEvent, Does, Drawn, Piece, Press, Way, Ways,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Div, Entity, FocusHandle, FontWeight, InteractiveElement as _,
    ParentElement as _, Pixels, Role, Stateful, Styled as _, Subscription, div, px,
};

/// The page while it is open.
pub(super) struct Open {
    checks: Entity<Checks>,
    /// As it was drawn last, which is how it slides off once nothing is left to ask.
    drawn: Option<Drawn>,
    leaves: bool,
    /// Where the keys are in the ways the question has.
    stop: FocusHandle,
    _hears: [Subscription; 2],
}

impl Root {
    pub(super) fn show_checks(&mut self, cx: &mut Context<Self>) {
        if self.page(cx) != Page::Check {
            self.push_page(Page::Check, cx);
        }
    }

    /// Nothing of it is kept once it left the stack and the screen.
    pub(super) fn checks_settle(&mut self) {
        let slides = self.moving.is_some_and(|moving| moving.left == Page::Check);
        if !slides && !self.pages.contains(&Page::Check) {
            self.checks = None;
        }
    }

    /// Whether the page is on top and has buttons at its foot.
    pub(super) fn checks_have_a_foot(&self, cx: &App) -> bool {
        let open = (self.checks.as_ref()).filter(|_| self.page(cx) == Page::Check);
        open.is_some_and(|open| !open.checks.read(cx).drawn(Tongue::of(cx)).foot.is_empty())
    }

    fn checks_open(&mut self, cx: &mut Context<Self>) -> &mut Open {
        let account = self.shared.account.clone();
        self.checks.get_or_insert_with(|| {
            let checks = cx.new(|cx| Checks::new(account, cx));
            Open {
                drawn: None,
                leaves: false,
                stop: cx.focus_handle().tab_stop(true),
                _hears: [
                    cx.observe(&checks, |_, _, cx| cx.notify()),
                    cx.subscribe(&checks, |root, _, event: &ChecksEvent, cx| match event {
                        ChecksEvent::Leaves => root.checks_leave(cx),
                        ChecksEvent::Opens(key) => root.show_own_page(key, cx),
                    }),
                ],
                checks,
            }
        })
    }

    fn checks_leave(&mut self, cx: &mut Context<Self>) {
        if self.page(cx) != Page::Check {
            return;
        }
        if let Some(open) = &mut self.checks {
            open.leaves = true;
        }
        self.pop_page(cx);
    }

    pub(super) fn check_page(
        &mut self,
        ends_above: Pixels,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = Tongue::of(cx);
        let is_on_top = self.page(cx) == Page::Check;
        let open = self.checks_open(cx);
        open.leaves &= !is_on_top;
        let drawn = match open.drawn.take().filter(|_| open.leaves) {
            Some(drawn) => drawn,
            None => open.checks.read(cx).drawn(t),
        };
        open.drawn = Some(drawn.clone());
        let page = Drawing {
            checks: open.checks.clone(),
            stop: open.stop.clone(),
            is_busy: drawn.is_busy,
            palette,
        };
        page.drawn(drawn, ends_above, t, cx)
    }
}

struct Drawing {
    checks: Entity<Checks>,
    stop: FocusHandle,
    is_busy: bool,
    palette: Palette,
}

impl Drawing {
    fn drawn(&self, drawn: Drawn, ends_above: Pixels, t: Tongue, cx: &Context<Root>) -> Div {
        let palette = self.palette;
        let name = pages::CHECK.name.said(t);
        let (bar, asks) = match drawn.asks {
            Some((title, about)) => (div().h(px(look::HEADER)).flex_none(), Some((title, about))),
            None => {
                let back = cx.listener(|root, _, _, cx| root.pop_page(cx));
                let title = palette.text(look::BODY, FontWeight::MEDIUM, palette.foreground());
                let title = title.heads("check/title", 1, name.clone());
                let bar = look::header("check/back", back, palette, t);
                (bar.child(title), None)
            }
        };
        let says_busy = drawn.foot.iter().any(|button| button.is_main);
        let waits = (self.is_busy && !says_busy).then(|| {
            div()
                .flex_1()
                .flex()
                .justify_end()
                .pr(px(look::gap::SM))
                .child(loading_circle(px(look::ICON_ROW), palette.muted()))
        });
        let asks = asks.map(|(title, about)| {
            div()
                .flex()
                .flex_col()
                .gap(px(look::gap::SM))
                .p(px(look::GUTTER))
                .child(
                    palette
                        .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                        .heads("check/title", 1, title),
                )
                .child(
                    palette
                        .text(look::BODY, FontWeight::NORMAL, palette.muted())
                        .says("check/about", about),
                )
        });
        let pieces = drawn.pieces.into_iter().enumerate();
        let pieces = pieces.map(|(at, piece)| self.piece(at, piece));
        let has_a_foot = !drawn.foot.is_empty();
        let body = look::scrolls("check", name, palette)
            .flex_1()
            .children(asks)
            .children(pieces)
            .when(!has_a_foot, |body| {
                body.pb(ends_above + px(look::gap::BLOCK))
            });
        let foot = has_a_foot.then(|| {
            let note = drawn.foot_note.map(|note| {
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .text_center()
                    .says("check/foot", note)
            });
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(look::gap::MD))
                .pt(px(look::gap::LG))
                .px(px(look::GUTTER))
                .pb(ends_above + px(look::gap::BLOCK))
                .children(drawn.foot.into_iter().map(|button| self.button(button)))
                .children(note)
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(bar.flex().items_center().children(waits))
            .child(body)
            .children(foot)
    }

    fn piece(&self, at: usize, piece: Piece) -> Div {
        let palette = self.palette;
        let id = |kind: &str| intern(&format!("check/{kind}/{at}"));
        match piece {
            Piece::Loading(words) => div()
                .flex()
                .items_center()
                .gap(px(look::gap::SM))
                .p(px(look::GUTTER))
                .child(loading_circle(px(look::ICON_ROW), palette.muted()))
                .child(
                    palette
                        .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                        .says(id("loading"), words),
                ),
            Piece::Head(words) => about::section(id("head"), words, None, palette),
            Piece::Note(words) => palette
                .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .py(px(look::gap::LG))
                .px(px(look::GUTTER))
                .says(id("note"), words),
            Piece::Wrong(words) => div().child(join::notice("check/wrong", words, palette)),
            Piece::Ways(ways) => div().child(self.ways(ways)),
            Piece::Row(row) => div().child(self.row(row)),
        }
    }

    fn ways(&self, ways: Ways) -> Stateful<Div> {
        let Ways {
            label,
            ways,
            are_framed,
        } = ways;
        let group = div().id("check/ways").flex().flex_col();
        if !are_framed {
            // each changes how they are checked as it is pressed, which an arrow on its way past it must not
            let rows = ways.into_iter().map(|way| {
                let (is_on, press) = (way.is_on, way.press);
                self.pressed(self.way(way).one_of(is_on), press)
            });
            return group.control(Role::Group, label).children(rows);
        }
        let at = ways.iter().position(|way| way.is_on).unwrap_or_default();
        let picks: Vec<_> = ways.iter().map(|way| way.press).collect();
        let (walked, checks) = ([at, ways.len()], self.checks.clone());
        let framed = ways.into_iter().enumerate();
        let framed = framed.map(|(nth, way)| self.framed(way, (nth == at).then_some(&self.stop)));
        let group = group
            .control(Role::RadioGroup, label)
            .gap(px(look::gap::LG))
            .px(px(look::GUTTER))
            .children(framed);
        let arrows = gpui_kit::accesskit::Orientation::Vertical;
        a11y::roving(group, &self.stop, arrows, walked, move |to, _, cx| {
            if let Some(press) = picks[to] {
                checks.update(cx, |checks, cx| checks.press(press, cx));
            }
        })
    }

    fn way(&self, way: Way) -> Row {
        let id = intern(&format!("check/{}", way.id));
        Row::new(id, way.icon, way.title, self.palette).under(way.about)
    }

    /// The frame of the one that is on is thicker, and what stands in it does not move.
    fn framed(&self, way: Way, stop: Option<&FocusHandle>) -> Stateful<Div> {
        let palette = self.palette;
        let (is_on, press) = (way.is_on, way.press);
        let (edge, ink) = match is_on {
            true => (2., palette.foreground()),
            false => (1., palette.border()),
        };
        let row = (self.way(way).choice(is_on, stop))
            .border(px(edge))
            .border_color(ink)
            .px(px(look::GUTTER - edge))
            .py(px(look::gap::LG - edge));
        self.pressed(row, press)
    }

    fn row(&self, row: checks::Row) -> Stateful<Div> {
        let palette = self.palette;
        let id = intern(&format!("check/{}", row.id));
        let lines = row.lines.into_iter();
        let lines = lines.map(|words| Line::new(words, palette.muted()));
        let drawn = Row::new(id, row.icon, row.title, palette).lines(lines);
        match row.does {
            Does::Nothing => drawn.words(),
            Does::Says(words) => drawn.badge(words).words(),
            Does::Leads(press) => self.pressed(drawn.opens(), Some(press)),
            Does::Switches { is_on, press } => self.pressed(drawn.switch(is_on), press),
        }
    }

    fn pressed(&self, row: Stateful<Div>, press: Option<Press>) -> Stateful<Div> {
        match press {
            Some(press) => {
                let checks = self.checks.clone();
                row.on_press(move |_, _, cx| {
                    checks.update(cx, |checks, cx| checks.press(press, cx));
                })
            }
            None => Patch::default().disabled().on(row.opacity(look::PREPARING)),
        }
    }

    fn button(&self, button: Button) -> Stateful<Div> {
        let stands = match button.press {
            _ if self.is_busy && button.is_main => join::Stands::Busy,
            _ if self.is_busy => join::Stands::Off,
            None => join::Stands::Off,
            Some(_) => join::Stands::Ready,
        };
        let kind = match button.is_main {
            true => join::Kind::Primary,
            false => join::Kind::Secondary,
        };
        let id = intern(&format!("check/{}", button.id));
        let drawn = join::button(id, button.label, kind, None, stands, self.palette);
        match button.press.filter(|_| stands == join::Stands::Ready) {
            Some(press) => self.pressed(drawn, Some(press)),
            None => drawn,
        }
    }
}
