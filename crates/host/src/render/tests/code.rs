use super::*;
use crate::code::{Read, Span};
use crate::runtime::code::{CodeReader, Sources};

struct Host {
    tree: Entity<ViewTree>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.tree.clone())
    }
}

type Asked = Arc<std::sync::Mutex<Vec<(String, String)>>>;

fn answering(
    answer: impl Fn(usize) -> Read + Send + Sync + 'static,
) -> (CodeReader, Sources, Asked) {
    let asked = Asked::default();
    let heard = asked.clone();
    let sources = Sources::default();
    let reader = CodeReader::of(sources.clone(), move |language, text| {
        let mut heard = heard.lock().unwrap();
        heard.push((language.to_string(), text.to_string()));
        Box::pin(futures::future::ready(answer(heard.len())))
    });
    (reader, sources, asked)
}

fn reading(spans: Vec<Span>) -> (CodeReader, Sources, Asked) {
    let answer: Arc<[Span]> = spans.into();
    answering(move |_| Read::Spans(answer.clone()))
}

fn code(text: &str, language: Option<&str>, code_line: Option<wire::CodeLine>) -> wire::Node {
    wire::Node::RichText {
        id: Some(named_id("code")),
        style: crate::render::plain_style(),
        text: text.into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
        code_line,
        language: language.map(Into::into),
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    }
}

fn drawn(
    tree: ViewTree,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    let window = cx.open_window(size(px(200.), px(40.)), |_, cx| Host {
        tree: cx.new(|_| tree),
    });
    let host = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    let tree = host.read_with(&native, |host, _| host.tree.clone());
    (tree, native)
}

fn span(range: std::ops::Range<usize>, capture: &str) -> Span {
    Span {
        range,
        capture: capture.into(),
    }
}

/// A field that holds a block of rust, one of sh and one that names no language.
fn fenced() -> wire::Node {
    let text = "```rust\nfn a\n```\n```sh\nls\n```\n```\nls\n```";
    let block = |range: std::ops::Range<usize>, language: &str| wire::TextMark {
        range: range.into(),
        mark: wire::Mark::CodeBlock {
            language: language.into(),
        },
    };
    let mut field = area("draft", None, text, div().w(px(200.)).style().clone());
    if let wire::Node::Field { marks, .. } = &mut field {
        *marks = vec![block(7..13, "rust"), block(22..26, "sh"), block(33..37, "")].into();
    }
    field
}

#[gpui_kit::test]
fn each_block_of_code_in_a_field_is_read_in_the_language_it_names(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (reader, _, asked) = reading(vec![span(1..3, "keyword")]);
    let (_tree, _native) = drawn(ViewTree::new(fenced()).with_code(reader), cx);
    assert_eq!(
        *asked.lock().unwrap(),
        [
            ("rust".into(), "\nfn a\n".into()),
            ("sh".into(), "\nls\n".into())
        ]
    );
}

#[gpui_kit::test]
fn a_block_in_a_language_not_known_yet_leaves_the_others_their_colours(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let reader = CodeReader::of(Sources::default(), |language, _| {
        let read = match &*language {
            "rust" => Read::Spans([span(1..3, "keyword")].into()),
            _ => Read::Unread,
        };
        Box::pin(futures::future::ready(read))
    });
    let (tree, native) = drawn(ViewTree::new(fenced()).with_code(reader), cx);
    native.run_until_parked();
    let colours = tree.read_with(&native, |tree, _| {
        let field = tree.fields.values().next().expect("the field");
        field.colours().to_vec()
    });
    assert_eq!(colours, [((8..10).into(), "keyword".into())]);
}

#[gpui_kit::test]
fn a_fence_is_read_once_in_its_language_and_drawn_in_its_colours(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let text = "fn main() {}";
    let (reader, _, asked) = reading(vec![span(0..2, "keyword"), span(3..7, "function")]);
    let tree = ViewTree::new(code(text, Some("rust"), None)).with_code(reader);
    let (tree, mut native) = drawn(tree, cx);
    native.update(crate::render::draw_frame);
    assert_eq!(*asked.lock().unwrap(), [("rust".into(), text.into())]);
    let (colours, keyword) = tree.update(&mut native, |tree, cx| {
        let colours = tree.code_colours(Some("rust"), None, text, cx);
        let keyword = crate::code::palette::style("keyword", &crate::theme::palette(cx));
        (colours, keyword)
    });
    assert_eq!(colours, [(0..2, keyword.expect("keywords are tinted"))]);
}

#[gpui_kit::test]
fn code_that_scrolls_sideways_draws_each_of_its_lines(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut height = |text: &str, language: Option<&str>| {
        let (reader, _, _) = reading(vec![span(0..2, "keyword")]);
        let lines = container_with_style(
            "lines",
            div().whitespace_nowrap().style().clone(),
            [code(text, language, None)],
        );
        let mut sideways = div().flex().flex_col().items_start().style().clone();
        sideways.overflow.x = Some(gpui_kit::Overflow::Scroll);
        let scroller = container_with_style("scroller", sideways, [lines]);
        let (_, mut native) = drawn(ViewTree::new(scroller).with_code(reader), cx);
        native.update(|window, _| {
            let lines = window.find(crate::render::view_id("lines"));
            lines.bounds().size.height
        })
    };
    for language in [None, Some("rust")] {
        let one = height("fn main() {", language);
        let three = height("fn main() {\n    run();\n}", language);
        assert!(one > px(0.));
        assert_eq!(three, one * 3., "a line of its own for each, {language:?}");
    }
}

#[gpui_kit::test]
fn a_row_of_an_opened_text_reads_the_whole_text_once_and_draws_its_own_line(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let whole = "a /* b\nc */ d\n";
    let (reader, sources, asked) = reading(vec![span(2..11, "comment")]);
    let source = sources.open(wire::methods::CodeSource {
        text: whole.into(),
        language: "rust".into(),
    });
    let row = |line| Some(wire::CodeLine { source, line });
    let tree = ViewTree::new(code("c */ d", None, row(1))).with_code(reader);
    let (tree, mut native) = drawn(tree, cx);
    native.update(crate::render::draw_frame);
    assert_eq!(*asked.lock().unwrap(), [("rust".into(), whole.into())]);
    let (first, second, comment) = tree.update(&mut native, |tree, cx| {
        let first = tree.code_colours(None, row(0), "a /* b", cx);
        let second = tree.code_colours(None, row(1), "c */ d", cx);
        let comment = crate::code::palette::style("comment", &crate::theme::palette(cx));
        (first, second, comment.expect("comments are muted"))
    });
    assert_eq!(first, [(2..6, comment)]);
    assert_eq!(second, [(0..4, comment)]);
    assert_eq!(asked.lock().unwrap().len(), 1, "a row read its text again");
}

#[gpui_kit::test]
fn a_text_no_node_answered_for_is_read_again_and_a_plain_one_is_not(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let (reader, _, asked) = answering(|asks| match asks {
        1 => Read::Unread,
        _ => Read::Plain,
    });
    let tree = ViewTree::new(code("plain", None, None)).with_code(reader);
    let (tree, mut native) = drawn(tree, cx);
    for _ in 0..3 {
        let colours = tree.update(&mut native, |tree, cx| {
            tree.code_colours(Some("rust"), None, "fn main() {}", cx)
        });
        assert!(colours.is_empty());
        native.run_until_parked();
    }
    assert_eq!(
        asked.lock().unwrap().len(),
        2,
        "read once unreached, once plain, and not again"
    );
}

#[test]
fn a_span_over_lines_colours_each_row_it_covers() {
    let spans = [span(2..11, "comment"), span(12..13, "variable")];
    let rows = crate::render::code::by_row(&spans, &[0, 7, 14], 14);
    assert_eq!(
        rows,
        [
            vec![span(2..7, "comment")],
            vec![span(0..4, "comment"), span(5..6, "variable")],
            vec![],
        ]
    );
}
