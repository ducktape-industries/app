//! The host-owned artifact launcher and its honest filename/source label.

use super::*;

fn label(link: &str) -> (String, String) {
    let address = link
        .split(['?', '#'])
        .next()
        .unwrap_or(link)
        .trim_end_matches('/');
    let Ok(link) = ducklink::Link::parse(address) else {
        return ("Artifact".into(), "Artifact".into());
    };
    let mut parts = link.tail.iter().rev();
    let name = parts.next().map(String::as_str).unwrap_or("Artifact");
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
        "Artifact"
    } else {
        name
    };
    (title.into(), format!("Artifact · {}", link.program))
}

pub(super) fn artifact_card(
    id: &wire::ElementIdWire,
    link: &str,
    author: Option<String>,
    path: AuthoredPath,
    cx: &mut Context<ViewTree>,
) -> AnyElement {
    let (title, source) = label(link);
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
    let opened = link.to_owned();
    let card = div()
        .id(native_id(id))
        .control(gpui_kit::Role::Button, format!("Open {title}, {source}"));
    let card = match author {
        Some(author) => card.accessibility_id(author),
        None => card,
    };
    let card = card
        .w_full()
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
                        .path("icons/file.svg")
                        .size(px(icon as f32))
                        .text_color(muted),
                ),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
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
        );
    #[cfg(feature = "web")]
    let card = {
        let offers_canvas = !touch && crate::runtime::artifact::serves(link);
        match offers_canvas {
            true => {
                let canvas = link.to_owned();
                let opens = cx.listener(move |_, _: &gpui_kit::ClickEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(Canvas(canvas.clone()));
                });
                let button = div()
                    .id("open-as-canvas")
                    .control(gpui_kit::Role::Button, "Open as canvas")
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(px(design::height::HIT as f32))
                    .min_h(px(design::height::HIT as f32))
                    .cursor_pointer()
                    .on_click(opens)
                    .child(
                        gpui_kit::component::Icon::default()
                            .path("icons/panel-right.svg")
                            .size(px(icon as f32))
                            .text_color(muted),
                    );
                card.child(crate::a11y::keyboard(button, crate::a11y::ink(cx)))
            }
            false => card,
        }
    };
    let card = card.on_click(cx.listener(move |tree, _: &gpui_kit::ClickEvent, _, cx| {
        let shown = shown_in_its_sheet(
            &opened,
            crate::contract::os().artifacts(),
            crate::runtime::artifact::serves,
        );
        if shown {
            return;
        }
        #[cfg(feature = "web")]
        {
            let key = (path.clone(), Some(opened.clone()));
            let served = crate::runtime::artifact::serves(&opened) && ducktape_web::loads(&opened);
            let available = tree.webs.pages.get(&key).is_none_or(|piece| {
                let page = piece.page.read(cx);
                shows_its_page(page.unavailable(), page.state())
            });
            let inline = served && available;
            if inline {
                tree.touch(&path, cx);
                tree.webs.open_inline(key);
                return;
            }
        }
        let _ = (tree, &path);
        cx.emit(Opened(opened.clone()));
    }));
    crate::a11y::keyboard(card, crate::a11y::ink(cx)).into_any_element()
}

#[cfg(test)]
mod tests;
