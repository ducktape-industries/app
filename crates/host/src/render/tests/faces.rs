//! The faces a view's text is drawn in, through the Linux text system the
//! app ships with its bundled faces and none of the machine's.
use super::*;
use gpui_kit::HeadlessAppContext;

const WORDS: &str = "iiiiiiii";

fn paragraph(key: &str, family: Option<&'static str>) -> wire::Node {
    let mut style = div();
    if let Some(family) = family {
        style = style.font_family(family);
    }
    container(
        key,
        [wire::Node::RichText {
            id: None,
            style: crate::render::test_style(style.style().clone()),
            text: WORDS.into(),
            runs: wire::RichTextRuns::Highlights(Vec::new()),
            font_family_overrides: Vec::new(),
            clickable_ranges: Vec::new(),
            on_click: None,
            on_hover: None,
            tooltip: None,
            code_line: None,
            language: None,
            marks: Default::default(),
        }],
    )
}

fn sensed(key: &str, family: &'static str) -> wire::Node {
    wire::Node::Sensor {
        id: named_id("sensor"),
        on_bounds: None,
        child: Box::new(wire::Node::Text(view_wire::TextNode {
            id: Some(named_id(key)),
            style: crate::render::plain_style(),
            content: WORDS.into(),
            transform: None,
        })),
        style: crate::render::test_style(div().flex().font_family(family).style().clone()),
    }
}

#[test]
fn a_view_naming_the_design_crates_mono_is_drawn_in_the_apps() {
    let mut cx = HeadlessAppContext::new(Arc::new(crate::fonts::font_fallback::text_system()));
    cx.update(gpui_kit::init);
    let root = container_with_style(
        "page",
        div()
            .flex()
            .flex_col()
            .items_start()
            .size_full()
            .style()
            .clone(),
        [
            paragraph("design-mono", Some(design::fonts::FAMILY_MONO)),
            paragraph("app-mono", Some(crate::fonts::FAMILY_MONO)),
            paragraph("sans", None),
            sensed("sensed-design-mono", design::fonts::FAMILY_MONO),
        ],
    );
    let window = cx
        .open_window(size(px(400.), px(200.)), |_, cx| {
            cx.new(|_| ViewTree::new(root))
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        crate::render::draw_frame(window, cx);
        let width =
            |key: &'static str| window.find(crate::render::view_id(key)).bounds().size.width;
        assert_ne!(
            width("app-mono"),
            width("sans"),
            "the words must tell the mono from the sans"
        );
        assert_eq!(width("design-mono"), width("app-mono"), "a paragraph");
        assert_eq!(width("sensed-design-mono"), width("app-mono"), "a sensor");
    })
    .unwrap();
}

fn spaced(key: &str, spacing: Option<f32>) -> wire::Node {
    use view_wire::gpui::Styled as _;
    let mut style = view_wire::gpui::StyleRefinement::default();
    if let Some(spacing) = spacing {
        style = style.letter_spacing(view_wire::gpui::px(spacing));
    }
    wire::Node::Text(view_wire::TextNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(style.style().clone()),
        content: "abcdef".into(),
        transform: None,
    })
}

#[test]
fn a_views_letter_spacing_is_drawn_as_none() {
    use view_wire::gpui::Styled as _;
    let mut cx = HeadlessAppContext::new(Arc::new(crate::fonts::font_fallback::text_system()));
    cx.update(gpui_kit::init);
    let mut rich = paragraph("rich", None);
    let wire::Node::Container(view_wire::ContainerNode { style, .. }) = &mut rich else {
        unreachable!()
    };
    *style = crate::render::test_style(
        view_wire::gpui::StyleRefinement::default().letter_spacing(view_wire::gpui::px(2.)),
    );
    let root = container_with_style(
        "page",
        div()
            .flex()
            .flex_col()
            .items_start()
            .size_full()
            .style()
            .clone(),
        [
            spaced("plain", None),
            spaced("wide", Some(2.)),
            spaced("tight", Some(-0.5)),
            spaced("max", Some(f32::MAX)),
            spaced("min", Some(f32::MIN)),
            paragraph("rich-plain", None),
            rich,
        ],
    );
    let window = cx
        .open_window(size(px(400.), px(200.)), |_, cx| {
            cx.new(|_| ViewTree::new(root))
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        crate::render::draw_frame(window, cx);
        let width =
            |key: &'static str| window.find(crate::render::view_id(key)).bounds().size.width;
        for key in ["wide", "tight", "max", "min"] {
            assert_eq!(width(key), width("plain"), "{key}");
        }
        assert_eq!(width("rich"), width("rich-plain"));
    })
    .unwrap();
}

#[test]
fn a_field_wraps_a_row_at_the_width_its_marks_draw_it_at() {
    let mut cx = HeadlessAppContext::new(Arc::new(crate::fonts::font_fallback::text_system()));
    cx.update(gpui_kit::init);
    let value = "see ducktape-industries/profile now";
    let code = value.find("ducktape").unwrap()..value.find(" now").unwrap();
    let measuring = cx
        .open_window(size(px(400.), px(100.)), |_, cx| {
            cx.new(|_| ViewTree::new(container("empty", Vec::new())))
        })
        .unwrap();
    let drawn = cx
        .update_window(measuring.into(), |_, window, _| {
            let sans = gpui_kit::font(crate::fonts::FAMILY_UI);
            let mono = gpui_kit::Font {
                family: crate::fonts::FAMILY_MONO.into(),
                ..sans.clone()
            };
            let run = |len: usize, font: gpui_kit::Font| gpui_kit::TextRun {
                len,
                font,
                color: gpui_kit::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let runs = [
                run(code.start, sans.clone()),
                run(code.len(), mono),
                run(value.len() - code.end, sans),
            ];
            let pads = px(2. * design::spacing::XS as f32);
            let line = window
                .text_system()
                .shape_line(value.into(), px(16.), &runs, None);
            line.width + pads
        })
        .unwrap();
    let rows_at = |cx: &mut HeadlessAppContext, width: gpui_kit::Pixels| {
        let mut style = div()
            .w(width)
            .font_family(crate::fonts::FAMILY_UI)
            .text_size(px(16.))
            .line_height(px(24.));
        let mut field = area("note", None, value, style.style().clone());
        if let wire::Node::Field { marks, .. } = &mut field {
            *marks = vec![wire::TextMark {
                range: wire::TextRange {
                    start: code.start as u32,
                    end: code.end as u32,
                },
                mark: wire::Mark::Code,
            }]
            .into();
        }
        let window = cx
            .open_window(size(width * 3., px(400.)), |_, cx| {
                cx.new(|_| ViewTree::new(container("page", [field])))
            })
            .unwrap();
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            crate::render::draw_frame(window, cx)
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            crate::render::draw_frame(window, cx);
            let height = window
                .find(crate::render::host_id("words"))
                .bounds()
                .size
                .height;
            (height / px(24.)).round()
        })
        .unwrap()
    };
    assert_eq!(rows_at(&mut cx, drawn * 2.), 1., "room for the whole line");
    assert_eq!(
        rows_at(&mut cx, drawn),
        2.,
        "the line as its marks draw it does not fit"
    );
}
