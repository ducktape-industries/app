//! The choices before an account: use an invite here, or start a network on a computer.

use super::*;
use crate::shell::notice;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Welcome,
    Invite,
    Computer,
}

impl EventEmitter<Page> for Join {}

impl Page {
    pub(super) fn placeholder(self, t: Tongue) -> Words {
        match self {
            Self::Invite => say!(t, invite_example),
            _ => OPENED_BY.example.said(t),
        }
    }
}

impl Join {
    pub(in crate::shell) fn inside_first(&self) -> bool {
        self.page != Page::Welcome
    }

    pub(in crate::shell) fn first_back(&self, cx: &mut Context<Self>) -> bool {
        if !self.inside_first() {
            return false;
        }
        cx.emit(Page::Welcome);
        true
    }

    pub(super) fn set_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        let hint = page.placeholder(Tongue::of(cx));
        self.node
            .update(cx, |node, cx| node.set_placeholder(hint, window, cx));
        self.scroll.set_offset(Default::default());
    }

    pub(super) fn change_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown(cx) != Some(Step::Node) {
            return;
        }
        if self.reached(cx).is_some() {
            self.leave(cx);
        }
        window.blur(cx);
        self.clear_for(page, window, cx);
    }

    pub(super) fn computer(&self, cx: &Context<Self>) -> Div {
        let download = publisher::DOWNLOAD_PAGE.trim_start_matches("https://");
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let title = say!(t, start_on_computer);
        let steps = [
            ("1", say!(t, get_ducktape), Some(Words::as_is(download))),
            ("2", say!(t, open_and_start), None),
            (
                "3",
                say!(t, add_this_phone),
                Some(say!(t, scan_from_computer)),
            ),
        ];
        let rows = steps
            .into_iter()
            .enumerate()
            .map(|(index, (n, label, hint))| {
                let words = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        palette
                            .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                            .says(("start/step", index), label),
                    )
                    .children(hint.map(|hint| {
                        palette
                            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                            .says(("start/under", index), hint)
                    }));
                div()
                    .flex()
                    .gap(px(look::gap::SM))
                    .child(
                        palette
                            .text(look::BODY, FontWeight::MEDIUM, palette.muted())
                            .min_w(px(20.))
                            .child(n),
                    )
                    .child(words)
            });
        let copy = button(
            "start/copy",
            say!(t, copy_download_link),
            Kind::Primary,
            None,
            false,
            palette,
        )
        .on_press(cx.listener(|this, _, _, cx| {
            notice::copy(publisher::DOWNLOAD_PAGE.to_owned(), &this.shared.toast, cx)
        }));
        let body = look::scrolls("start", title.clone(), palette)
            .flex_grow(1.)
            .track_scroll(&self.scroll)
            .child(head(
                Some(title),
                Some(say!(t, runs_on_computer)),
                false,
                palette,
            ))
            .child(
                div()
                    .px(px(look::GUTTER))
                    .pb(px(look::GUTTER))
                    .flex()
                    .flex_col()
                    .gap(px(look::gap::BLOCK))
                    .children(rows)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(look::gap::LG))
                            .child(copy)
                            .child(scan(Kind::Secondary, palette, cx)),
                    ),
            );
        frame(true, palette, cx).child(body)
    }
}

pub(super) fn frame(back: bool, palette: Palette, cx: &Context<Join>) -> Div {
    div()
        .flex_grow(1.)
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .children(back.then(|| {
            look::header(
                "join/back",
                cx.listener(|this, _, _, cx| {
                    this.first_back(cx);
                }),
                palette,
                Tongue::of(cx),
            )
        }))
}

pub(super) fn head(
    title: Option<Words>,
    said: Option<Words>,
    raised: bool,
    palette: Palette,
) -> Div {
    div()
        .p(px(look::GUTTER))
        .flex()
        .flex_col()
        .gap(px(look::gap::LG))
        .children(title.map(|title| {
            palette
                .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                .when(raised, |text| text.mt(px(look::gap::XL)))
                .heads("join/title", 1, title)
        }))
        .children(said.map(|said| {
            palette
                .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .says("join/about", said)
        }))
}

pub(super) fn scan(kind: Kind, palette: Palette, cx: &Context<Join>) -> Stateful<Div> {
    button(
        "join/scan",
        SCAN.said(Tongue::of(cx)),
        kind,
        Some("icons/scan-qr-code.svg"),
        false,
        palette,
    )
    .on_press(cx.listener(|_, _, _, cx| cx.emit(Scans)))
}

pub(super) fn choices(first: bool, busy: bool, palette: Palette, cx: &Context<Join>) -> Div {
    let t = Tongue::of(cx);
    let (line, edge) = if first {
        (1.5, palette.foreground())
    } else {
        (1., palette.border_strong())
    };
    let choices = [
        (
            Page::Invite,
            "join/invite",
            "icons/mail-open.svg",
            say!(t, join_with_invite),
            say!(t, scan_or_paste_short),
        ),
        (
            Page::Computer,
            "join/start",
            "icons/plus.svg",
            say!(t, start_network),
            say!(t, takes_mac_or_linux),
        ),
    ];
    let stacked = palette.stacked();
    let cards = choices.into_iter().map(|(page, id, glyph, title, about)| {
        let marks = div()
            .flex()
            .items_center()
            .justify_between()
            .mb(px(look::gap::XL))
            .child(
                svg()
                    .path(glyph)
                    .size(px(look::ICON_SHEET))
                    .text_color(palette.foreground()),
            )
            .child(
                svg()
                    .path("icons/arrow-right.svg")
                    .size(px(look::ICON_ROW))
                    .text_color(palette.muted()),
            );
        let button = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .control(Role::Button, title.clone())
            .aria_description(SharedString::from(about.clone()))
            .min_w_0()
            .when(!stacked, |button| button.flex_1())
            .flex()
            .flex_col()
            .border(px(line))
            .border_color(edge)
            .p(px(look::gap::BLOCK - line))
            .active(|style| style.opacity(look::PRESSED))
            .child(marks)
            .child(
                palette
                    .text(look::BODY, FontWeight::MEDIUM, palette.foreground())
                    .child(title),
            )
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .mt(px(look::gap::XXS))
                    .child(about),
            );
        if busy {
            return Patch::default()
                .disabled()
                .on(button.opacity(look::PREPARING));
        }
        a11y::keyboard(button, palette.foreground())
            .on_press(cx.listener(move |_, _, _, cx| cx.emit(page)))
    });
    div()
        .mt(px(look::gap::XXS))
        .flex()
        .when(stacked, |row| row.flex_col())
        .gap(px(look::gap::LG))
        .children(cards)
}
