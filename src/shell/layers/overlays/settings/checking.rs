//! Settings' page of how this computer checks that it is its person: all that stands on it is `session::checks`'s, drawn
//! here as Settings' rows. What was pressed there is kept while the app's page that makes recovery words is up, and goes
//! on from there.
use super::super::OverlayLayer;
use super::{heading, subheading};
use crate::a11y::{Control as _, Patch};
use crate::shell::ink::{self, BODY, Ink, SECONDARY, sans};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::runtime::{intern, pages};
use ducktape_host::session::checks::{
    Button, Checks, ChecksEvent, Does, Piece, Press, Row, Way, Ways,
};
use gpui_kit::*;

/// The page while it is open.
pub(in crate::shell::layers::overlays) struct Checking {
    checks: Entity<Checks>,
    _hears: [Subscription; 2],
}

impl OverlayLayer {
    fn checks(&mut self, cx: &mut Context<Self>) -> Entity<Checks> {
        let account = self.account.clone();
        let open = self.checking.get_or_insert_with(|| {
            let checks = cx.new(|cx| Checks::new(account, cx));
            Checking {
                _hears: [
                    cx.observe(&checks, |_, _, cx| cx.notify()),
                    cx.subscribe(&checks, |this, _, event: &ChecksEvent, cx| match event {
                        ChecksEvent::Opens(key) => {
                            let (windows, net) = (this.app.windows.clone(), this.net.clone());
                            windows.update(cx, |windows, cx| windows.show_own_page(&net, key, cx));
                        }
                        // the question that comes up by itself is asked where the app is locked, and no computer's is
                        ChecksEvent::Leaves => {}
                    }),
                ],
                checks,
            }
        });
        open.checks.clone()
    }

    pub(super) fn check_page(&mut self, ink: &Ink, cx: &mut Context<Self>) -> Vec<Div> {
        let t = Tongue::of(cx);
        let checks = self.checks(cx);
        let drawn = checks.read(cx).drawn(t);
        let page = Drawing { checks, ink };
        let (title, about) = match drawn.asks {
            Some((title, about)) => (title, Some(about)),
            None => (pages::CHECK.name.said(t), None),
        };
        let waits = drawn.is_busy.then(|| ink::spinner("check/busy", ink.muted));
        let head = div()
            .flex()
            .justify_between()
            .child(heading(title, ink))
            .children(waits);
        let mut rows = vec![head];
        rows.extend(about.map(|about| ink::note("check/about", about, ink.muted).pb(px(8.))));
        rows.extend(drawn.pieces.into_iter().map(|piece| page.piece(piece)));
        if !drawn.foot.is_empty() {
            let buttons = drawn.foot.into_iter();
            let buttons = buttons.map(|button| page.button(button, drawn.is_busy));
            let foot = div().flex().flex_wrap().gap(px(8.)).pt(px(16.));
            rows.push(foot.children(buttons));
        }
        rows.extend(
            drawn
                .foot_note
                .map(|note| ink::note("check/foot", note, ink.muted).pt(px(8.))),
        );
        rows
    }
}

struct Drawing<'a> {
    checks: Entity<Checks>,
    ink: &'a Ink,
}

impl Drawing<'_> {
    fn piece(&self, piece: Piece) -> Div {
        let ink = self.ink;
        match piece {
            Piece::Loading(words) => div()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(12.))
                .child(ink::spinner("check/reading", ink.muted))
                .child(ink::note("check/loading", words, ink.muted)),
            Piece::Head(words) => subheading(words, ink).pt(px(16.)),
            Piece::Note(words) => {
                let id = SharedString::from(words.clone());
                ink::note(id, words, ink.muted).py(px(12.))
            }
            Piece::Wrong(words) => ink::undone("check/wrong", words, ink.danger),
            Piece::Ways(Ways { label, ways, .. }) => div().child(
                div()
                    .id("check/ways")
                    .control(Role::Group, label)
                    .children(ways.into_iter().map(|way| self.way(way))),
            ),
            Piece::Row(row) => div().child(self.row(row)),
        }
    }

    fn way(&self, way: Way) -> Stateful<Div> {
        let lines: Vec<_> = way.about.into_iter().collect();
        let on = way
            .is_on
            .then(|| ink::icon("icons/check.svg", self.ink.ink));
        let row = self.line(way.id, way.icon, way.title.clone(), &lines);
        // no radio: each changes how they are checked as it is pressed, which an arrow on its way past it must not
        let row = named(row.children(on), Role::Button, way.title, lines);
        self.pressed(row.aria_toggled(way.is_on.into()), way.press)
    }

    fn row(&self, row: Row) -> Stateful<Div> {
        let ink = self.ink;
        let Row {
            id,
            icon,
            title,
            lines,
            does,
        } = row;
        let drawn = self.line(&id, icon, title.clone(), &lines);
        match does {
            Does::Nothing => {
                let all = std::iter::once(title).chain(lines);
                crate::a11y::read_as(drawn, Words::joined(all, ". "))
            }
            Does::Says(words) => {
                let all = std::iter::once(title).chain(lines).chain([words.clone()]);
                let says = sans(400, SECONDARY).text_color(ink.muted).child(words);
                crate::a11y::read_as(drawn.child(says), Words::joined(all, ". "))
            }
            Does::Leads(press) => {
                let on = ink::icon("icons/chevron-right.svg", ink.muted);
                let row = named(drawn.child(on), Role::Button, title, lines);
                self.pressed(row, Some(press))
            }
            Does::Switches { is_on, press } => {
                let row = drawn.child(ink::track(is_on, ink));
                let row = named(row, Role::Switch, title, lines);
                self.pressed(row.aria_toggled(is_on.into()), press)
            }
        }
    }

    fn line(&self, id: &str, icon: &'static str, title: Words, lines: &[Words]) -> Stateful<Div> {
        let ink = self.ink;
        let lines = lines.iter().cloned().map(|line| {
            let line = sans(400, SECONDARY).text_color(ink.muted).child(line);
            line.min_w_0()
        });
        let id = intern(&format!("check/{id}"));
        div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .flex()
            .items_center()
            .gap(px(12.))
            .py(px(12.))
            .border_b_1()
            .border_color(ink.line)
            .child(ink::icon(icon, ink.muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(sans(500, BODY).text_color(ink.ink).child(title))
                    .children(lines),
            )
    }

    fn pressed(&self, row: Stateful<Div>, press: Option<Press>) -> Stateful<Div> {
        let Some(press) = press else {
            return Patch::default().disabled().on(row.opacity(0.4));
        };
        let (checks, hover) = (self.checks.clone(), self.ink.surface);
        let row = row
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(move |_, _, cx| checks.update(cx, |checks, cx| checks.press(press, cx)));
        crate::a11y::keyboard(row, self.ink.ink)
    }

    fn button(&self, button: Button, is_busy: bool) -> AnyElement {
        let kind = match button.is_main {
            true => ink::Kind::Primary,
            false => ink::Kind::Secondary,
        };
        let (checks, press) = (self.checks.clone(), button.press);
        let stands = match press {
            _ if is_busy => ink::Press::Off,
            None => ink::Press::Off,
            Some(_) => ink::Press::Ready,
        };
        let run = move |cx: &mut App| {
            if let Some(press) = press {
                checks.update(cx, |checks, cx| checks.press(press, cx));
            }
        };
        ink::button(button.id, button.label, kind, run, stands, self.ink)
    }
}

/// `row` as one control called `title`, which says its `lines` beside that.
fn named(row: Stateful<Div>, role: Role, title: Words, lines: Vec<Words>) -> Stateful<Div> {
    let row = row.control(role, title);
    match lines.is_empty() {
        true => row,
        false => row.aria_description(SharedString::from(Words::joined(lines, " "))),
    }
}
