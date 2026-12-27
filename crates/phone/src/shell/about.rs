//! A program's page (the shell boards' 21, wasm-mobile SPEC §7.2): what it
//! does and what it may do, before or while it runs. Its glyph, name and
//! the description its manifest gives, Open, then each capability its
//! manifest declares, in the contract's words for it (`Capability::allows`),
//! and the narrowest pointer window it takes. A program without a view has no
//! manifest: its page says so, and has no Open, nor has that of a view that
//! only lays Spotlight out. A page pushed over the stack:
//! the header's back arrow (or Back) leaves it, its link icon copies the
//! program's link, and both stand whatever the network lists.

use super::look::{self, Labelled as _, Palette, Spoken as _};
use super::{Root, home, join};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::runtime::{Listing, RailRow, Ships};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _, SharedString, Stateful,
    Styled as _, div, px,
};

/// `program`'s page, by its `row` while the network lists it, its manifest `listing` once its seat
/// has read it.
pub fn page(
    (program, row): (&'static str, Option<RailRow>),
    listing: Option<Listing>,
    ends_above: gpui_kit::Pixels,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let name = home::name_in(row.as_ref(), program);
    let ships_a_view = row.as_ref().is_some_and(|row| row.ships != Ships::Nothing);
    let has_no_page = (listing.as_ref()).is_some_and(Listing::only_lays_spotlight_out);
    let opens = ships_a_view && !has_no_page;
    let back = cx.listener(|root, _, _, cx| root.pop_page(cx));
    let header = look::header("about/back", back, palette, t)
        .justify_between()
        .child(look::hit(
            "about/copy-link",
            t.says("Copy link", "링크 복사"),
            "icons/link.svg",
            cx.listener(move |root, _, _, cx| root.copy_link(program, cx)),
            palette,
        ));
    let description = match (&listing, &row) {
        (Some(listing), _) => Words::as_is(listing.description.clone()),
        (None, Some(_)) if !ships_a_view => t.says(
            "A program with no screen of its own.",
            "자기 화면이 없는 프로그램입니다.",
        ),
        (None, Some(row)) => Words::as_is(row.description.clone()),
        (None, None) => Words::as_is(""),
    };
    let mut words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(look::gap::XXS))
        .child(
            palette
                .text(look::HEADING, FontWeight::MEDIUM, palette.foreground())
                .heads("about/title", 1, Words::as_is(name.clone())),
        );
    if !description.as_str().is_empty() {
        words = words.child(
            palette
                .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .says("about/description", description),
        );
    }
    let hero = div()
        .flex()
        .items_center()
        .gap(px(look::gap::LG))
        .p(px(look::GUTTER))
        .children(row.map(|row| home::glyph(&row, 56., 28., palette)))
        .child(words);
    let open = opens.then(|| {
        join::button(
            "about/open",
            t.says("Open", "열기"),
            join::Kind::Primary,
            None,
            join::Stands::Ready,
            palette,
        )
        .mx(px(look::GUTTER))
        .mb(px(look::GUTTER))
        .on_press(cx.listener(move |root, _, _, cx| {
            root.pop_page(cx);
            root.open(program, cx);
        }))
    });
    let mut body = look::scrolls("about", Words::as_is(name), palette)
        .flex_1()
        .pb(ends_above)
        .child(hero)
        .children(open)
        .child(div().h(px(1.)).bg(palette.border()));
    if let Some(listing) = listing {
        let count = listing.capabilities.len();
        let counted = match count {
            1 => t.says("1 capability", "권한 1개"),
            count => t.says(format!("{count} capabilities"), format!("권한 {count}개")),
        };
        body = body
            .child(section(
                "about/capabilities",
                t.says("Capabilities", "권한"),
                Some(counted),
                palette,
            ))
            .children(listing.capabilities.iter().map(|capability| {
                let allows = capability.allows();
                fact(
                    format!("about/capability/{}", capability.as_str()),
                    Words::as_is(capability.as_str()),
                    t.says(allows.english, allows.korean),
                    false,
                    palette,
                )
            }));
        body = body
            .child(section(
                "about/facts",
                t.says("About", "정보"),
                None,
                palette,
            ))
            .child(fact(
                "about/min-width".to_owned(),
                t.says("Min width", "최소 너비"),
                Words::as_is(format!("{} px", listing.min_width)),
                false,
                palette,
            ));
    }
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(header)
        .child(body)
}

/// The heading of a part of a page, `id` its element's, and how many are in it.
pub(super) fn section(
    id: &'static str,
    label: Words,
    count: Option<Words>,
    palette: Palette,
) -> Div {
    let counted = count.map(|count| {
        palette
            .text(look::CAPTION, FontWeight::NORMAL, palette.muted())
            .says(SharedString::from(format!("{id}/count")), count)
    });
    div()
        .min_h(px(40.))
        .flex()
        .items_center()
        .justify_between()
        .pt(px(look::gap::LG))
        .pb(px(look::gap::XXS))
        .px(px(look::GUTTER))
        .child(
            palette
                .text(look::CAPTION, FontWeight::MEDIUM, palette.muted())
                .min_w_0()
                .heads(id, 2, label),
        )
        .children(counted)
}

fn fact(id: String, label: Words, value: Words, mono: bool, palette: Palette) -> Stateful<Div> {
    let mut shown = palette
        .text(look::SMALL, FontWeight::NORMAL, palette.foreground())
        .flex_1()
        .min_w_0();
    if mono {
        shown = shown.font_family(ducktape_host::fonts::FAMILY_MONO);
    }
    div()
        .id(SharedString::from(id))
        .label(Words::joined([label.clone(), value.clone()], ". "))
        .min_h(px(look::CONTROL))
        .flex()
        .map(|fact| match palette.stacked() {
            true => fact.flex_col().gap(px(look::gap::XXS)),
            false => fact.items_start().gap(px(look::gap::LG)),
        })
        .py(px(look::gap::MD))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
        .child(
            palette
                .text(look::SMALL, FontWeight::NORMAL, palette.muted())
                .when(!palette.stacked(), |label| label.w(px(96.)))
                .flex_none()
                .child(label),
        )
        .child(shown.child(value))
}
