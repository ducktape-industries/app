//! The host-owned launchers: an artifact's and a link's that no view opens in a frame, each
//! with its honest name/source label.

use super::*;

fn label(link: &str, t: Tongue) -> (Words, Words) {
    let address = link
        .split(['?', '#'])
        .next()
        .unwrap_or(link)
        .trim_end_matches('/');
    let Ok(link) = ducklink::Link::parse(address) else {
        return (
            t.says("Artifact", "아티팩트"),
            t.says("Artifact", "아티팩트"),
        );
    };
    let mut parts = link.tail.iter().rev();
    let Some(name) = parts.next().map(String::as_str) else {
        return (
            t.says("Artifact", "아티팩트"),
            said_source(&link.program, t),
        );
    };
    let name = if name.eq_ignore_ascii_case("index.html") {
        parts
            .next()
            .filter(|name| name.to_ascii_lowercase().ends_with(".zip"))
            .map(String::as_str)
            .unwrap_or(name)
    } else {
        name
    };
    let title = if link.program == "blobs" {
        t.says("Artifact", "아티팩트")
    } else {
        Words::as_is(name.to_owned())
    };
    (title, said_source(&link.program, t))
}

fn said_source(program: &str, t: Tongue) -> Words {
    Words::joined(
        [
            t.says("Artifact", "아티팩트"),
            Words::as_is(crate::runtime::name_as_read(program)),
        ],
        " · ",
    )
}

fn link_label(link: &str) -> (Words, Words) {
    let address = link.split(['?', '#']).next().unwrap_or(link);
    let address = address.trim_end_matches('/');
    if let Ok(parsed) = ducklink::Link::parse(address) {
        let program = crate::runtime::name_as_read(&parsed.program);
        let name = parsed.tail.last().cloned();
        let name = name.unwrap_or_else(|| program.clone());
        return (Words::as_is(name), Words::as_is(program));
    }
    let bare = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = bare.split('/').next().unwrap_or(bare);
    let name = bare.rsplit('/').next().filter(|name| !name.is_empty());
    (
        Words::as_is(name.unwrap_or(host).to_owned()),
        Words::as_is(host.to_owned()),
    )
}

pub(in crate::render) fn link_card(
    id: &wire::ElementIdWire,
    link: &str,
    author: Option<String>,
    cx: &mut Context<ViewTree>,
) -> AnyElement {
    let (title, source) = link_label(link);
    let opened = link.to_owned();
    let card = launcher(id, title, source, "icons/link.svg", author, cx);
    let card = card.on_press(
        cx.listener(move |_, _: &gpui_kit::ClickEvent, _, cx| cx.emit(Opened(opened.clone()))),
    );
    crate::a11y::keyboard(card, crate::a11y::ink(cx)).into_any_element()
}

pub(super) fn artifact_card(
    id: &wire::ElementIdWire,
    link: &str,
    author: Option<String>,
    cx: &mut Context<ViewTree>,
) -> AnyElement {
    let (title, source) = label(link, Tongue::of(cx));
    let opened = link.to_owned();
    let card = launcher(id, title, source, "icons/file.svg", author, cx);
    let card = card.on_press(cx.listener(move |_, _: &gpui_kit::ClickEvent, _, cx| {
        let shown = shown_in_its_sheet(
            &opened,
            crate::contract::os().artifacts(),
            crate::runtime::artifact::serves,
        );
        if shown {
            return;
        }
        let opens_in_its_window =
            crate::runtime::artifact::serves(&opened) && opens_in_a_window(&opened);
        match opens_in_its_window {
            true => cx.emit(OpenArtifact(opened.clone())),
            false => cx.emit(Opened(opened.clone())),
        }
    }));
    crate::a11y::keyboard(card, crate::a11y::ink(cx)).into_any_element()
}

fn launcher(
    id: &wire::ElementIdWire,
    title: Words,
    source: Words,
    icon_path: &'static str,
    author: Option<String>,
    cx: &mut Context<ViewTree>,
) -> gpui_kit::Stateful<Div> {
    let palette = crate::theme::palette(cx);
    let surface = crate::theme::hsla(palette.surface);
    let raised = crate::theme::hsla(palette.surface_raised);
    let border = crate::theme::hsla(palette.border);
    let ink = crate::theme::hsla(palette.foreground);
    let muted = crate::theme::hsla(palette.muted);
    let touch = crate::contract::os().facts().touch_first;
    let secondary = if touch {
        design::type_scale::touch::SECONDARY
    } else {
        design::type_scale::SECONDARY
    };
    let body = if touch {
        design::type_scale::touch::BODY
    } else {
        design::type_scale::BODY
    };
    let icon = if touch {
        design::height::touch::ICON
    } else {
        design::height::ICON
    };
    let card = div().id(native_id(id)).control(
        gpui_kit::Role::Button,
        Tongue::of(cx).says(
            format!("Open {title}, {source}"),
            format!("{title} 열기, {source}"),
        ),
    );
    let card = match author {
        Some(author) => card.accessibility_id(author),
        None => card,
    };
    card.max_w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(design::spacing::LG as f32))
        .p(px(design::spacing::BLOCK as f32))
        .rounded(px(design::radius::CARD as f32))
        .border_1()
        .border_color(border)
        .bg(surface)
        .text_color(ink)
        .text_size(px(body as f32))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, crate::render::ripple::takes_presses(cx))
        .hover(move |style| style.bg(raised))
        .active(move |style| style.bg(raised))
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .p(px(design::spacing::SM as f32))
                .bg(raised)
                .rounded(px(design::radius::CARD as f32))
                .child(
                    gpui_kit::component::Icon::default()
                        .path(icon_path)
                        .size(px(icon as f32))
                        .text_color(muted),
                ),
        )
        .child(
            div()
                .min_w_0()
                .flex_initial()
                .flex()
                .flex_col()
                .gap(px(design::spacing::XXS as f32))
                .child(
                    div()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(secondary as f32))
                        .text_color(muted)
                        .child(source),
                ),
        )
}

#[cfg(feature = "web")]
fn opens_in_a_window(link: &str) -> bool {
    ducktape_web::loads(link)
}

#[cfg(not(feature = "web"))]
fn opens_in_a_window(_: &str) -> bool {
    crate::contract::os().artifact_frames().is_some()
}

#[cfg(test)]
mod tests;
