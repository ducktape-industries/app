use super::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{InputEvent as _, Keystroke};
use std::{cell::RefCell, rc::Rc};

pub(super) fn named_id(key: &str) -> wire::ElementIdWire {
    wire::ElementIdWire::Name(key.into())
}

fn fill() -> gpui_kit::Length {
    gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Fraction(1.0))
}

fn fixed(value: f32) -> gpui_kit::Length {
    gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Absolute(
        gpui_kit::AbsoluteLength::Pixels(px(value)),
    ))
}

fn sized_style(
    width: Option<gpui_kit::Length>,
    height: Option<gpui_kit::Length>,
) -> gpui_kit::StyleRefinement {
    let mut style = gpui_kit::StyleRefinement::default();
    style.size.width = width;
    style.size.height = height;
    if let Some(width) = width {
        style.min_size.width = Some(match width {
            gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Fraction(_)) => px(0.).into(),
            width => width,
        });
    }
    if let Some(height) = height {
        style.min_size.height = Some(match height {
            gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Fraction(_)) => px(0.).into(),
            height => height,
        });
    }
    style
}

fn container(key: &str, children: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    container_with_style(key, gpui_kit::StyleRefinement::default(), children)
}

fn container_with_style(
    key: &str,
    style: gpui_kit::StyleRefinement,
    children: impl IntoIterator<Item = wire::Node>,
) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(style),
        interactivity: Default::default(),
        children: children.into_iter().collect(),
    })
}

fn ring_over(
    ground: gpui_kit::Background,
    native: &mut gpui_kit::VisualTestContext,
) -> Vec<gpui_kit::Hsla> {
    native.update(|window, _| {
        let quads = window.painted_quads();
        let ground = quads.iter().find(|quad| quad.background == ground);
        let ground = ground.expect("the ground is painted").order;
        let lines = window.painted_shadows().into_iter();
        let over = lines.filter(|line| line.order > ground);
        over.map(|line| line.color).collect()
    })
}

fn ink_beside_its_opposite(cx: &gpui_kit::TestAppContext) -> [gpui_kit::Hsla; 2] {
    cx.read(|cx| {
        let ink = gpui_kit::base::Theme::global(cx).tokens.colors.ring;
        match ink.l < 0.5 {
            true => [gpui_kit::white(), ink],
            false => [gpui_kit::black(), ink],
        }
    })
}

fn moves_by_itself(key: &str) -> wire::Node {
    let timing = wire::Timing {
        duration_ms: 200,
        delay_ms: 0,
        curve: Default::default(),
    };
    let motion = wire::Motion {
        moves: Some(wire::Moves {
            timing: timing.clone(),
            slides: true,
            ..Default::default()
        }),
        exit: Some(wire::Exit {
            timing,
            ..Default::default()
        }),
        ..Default::default()
    };
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(div().w_full().h(px(40.)).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

fn sized(
    key: &str,
    child: wire::Node,
    width: Option<gpui_kit::Length>,
    height: Option<gpui_kit::Length>,
) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(sized_style(width, height)),
        interactivity: Default::default(),
        children: vec![child],
    })
}

/// Which way a test's flex container or rule runs.
#[derive(Clone, Copy)]
enum Axis {
    Column,
    Row,
}

/// A one-pixel line across `axis`: a sized, filled container with nothing in it.
fn rule(key: &str, axis: Axis) -> wire::Node {
    let mut element = div().bg(gpui_kit::Rgba {
        r: 0.4,
        g: 0.4,
        b: 0.4,
        a: 1.0,
    });
    element = match axis {
        Axis::Row => element.h(px(1.)),
        Axis::Column => element.w(px(1.)),
    };
    container_with_style(key, element.style().clone(), [])
}

fn text(key: &str, content: impl Into<String>) -> wire::Node {
    wire::Node::Text(view_wire::TextNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
        content: content.into(),
        transform: None,
    })
}

fn axis_container(
    key: &str,
    axis: Axis,
    children: impl IntoIterator<Item = wire::Node>,
) -> wire::Node {
    let mut element = div().flex().w_full().min_w_0().gap(px(8.));
    element = match axis {
        Axis::Column => element.flex_col(),
        Axis::Row => element.flex_row(),
    };
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(element.style().clone()),
        interactivity: Default::default(),
        children: children.into_iter().collect(),
    })
}

/// A one-line field holding "hunter2", its caret at the end, as the view's
/// `TextField::new` leaves one.
fn input(label: &str, secure: bool, disabled: bool) -> wire::Node {
    wire::Node::Field {
        options: Box::new(wire::InputOptions {
            label: label.into(),
            description: Some("Shown to members".into()),
            disabled,
            ..Default::default()
        }),
        id: wire::ElementIdWire::Name("i".into()),
        multiline: false,
        value: "hunter2".into(),
        cursor: wire::TextRange::caret("hunter2".len()),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        placeholder: "Type here".into(),
        secure,
        on_change: Some(1),
        on_key: None,
        on_submit: None,
        style: crate::render::plain_style(),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    }
}

/// A growing field holding `value`, its caret at the end: what a composer
/// or a comment box mounts. It hears changes on 1 and claimed keys on 2.
fn area(
    key: &str,
    label: Option<&str>,
    value: &str,
    style: gpui_kit::StyleRefinement,
) -> wire::Node {
    wire::Node::Field {
        id: named_id(key),
        multiline: true,
        value: value.into(),
        cursor: wire::TextRange::caret(value.len()),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        options: Box::new(wire::InputOptions {
            label: label.map(str::to_owned).unwrap_or_default(),
            ..Default::default()
        }),
        placeholder: String::new(),
        secure: false,
        on_change: Some(1),
        on_key: Some(2),
        on_submit: None,
        style: crate::render::test_style(style),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    }
}

/// A focusable button Tab reaches.
fn button(key: &str, name: &str) -> wire::Node {
    let mut node = container_with_style(key, div().w(px(80.)).h(px(24.)).style().clone(), []);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.role = Some(gpui_kit::Role::Button);
        interactivity.aria.label = Some(name.into());
        interactivity.focusable = true;
        interactivity.tab_stop = Some(true);
    }
    node
}

/// "Read the docs or the code", its two links ("the docs", "the code")
/// pressing handler 72.
fn rich() -> wire::Node {
    wire::Node::RichText {
        id: Some(named_id("rich")),
        style: crate::render::plain_style(),
        text: "Read the docs or the code".into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: vec![5..13, 17..25],
        on_click: Some(72),
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    }
}

/// A view mounted the way a program seat mounts a view: a cached view under
/// a full-size div, not as the window root (which gpui stretches).
pub(super) struct Seat(pub(super) Entity<ViewTree>);

impl Render for Seat {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            self.0
                .clone()
                .cached(gpui_kit::StyleRefinement::default().size_full()),
        )
    }
}

fn drawn_by_new_code(
    tree: &Entity<ViewTree>,
    root: wire::Node,
    native: &mut gpui_kit::VisualTestContext,
) -> Entity<ViewTree> {
    native.update(|window, cx| {
        let left = tree.update(cx, |tree, _| tree.take_presentation());
        let tree = window.replace_root(cx, |_, _| ViewTree::new(root).with_presentation(left));
        crate::render::draw_frame(window, cx);
        tree
    })
}

/// Every event `tree` emits while the subscription lives.
pub(super) fn emitted(
    tree: &Entity<ViewTree>,
    native: &mut impl gpui_kit::AppContext,
) -> (Rc<RefCell<Vec<wire::Event>>>, Subscription) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let observed = events.clone();
    let subscription = native.update_entity(tree, |_, cx| {
        let app: &mut gpui_kit::App = cx;
        app.subscribe(tree, move |_, event: &wire::Event, _| {
            observed.borrow_mut().push(event.clone());
        })
    });
    (events, subscription)
}

pub(crate) fn keys_at(tree: &ViewTree, window: &Window) -> Option<String> {
    tree.focus_targets
        .iter()
        .find(|(_, (_, handle))| handle.is_focused(window))
        .map(|(path, _)| crate::render::inspect::address(path))
}

pub(super) fn routed(pane: impl IntoElement) -> Div {
    div()
        .size_full()
        .child(crate::render::pointer::Layer)
        .child(pane)
}

mod alone;
mod asks;
mod aux_words;
mod axis_lock;
mod boundary;
mod carried;
mod changed_while_drawn;
mod code;
mod consumed_keys;
mod detents;
mod dialog_focus;
mod drawn_ranges;
mod element_cost;
mod embedded;
#[cfg(target_os = "linux")]
mod faces;
mod field_height;
mod field_reveal;
mod file_drop;
mod floats;
mod follow;
mod gpui_activation;
mod gpui_clip;
mod gpui_reuse;
mod grip;
mod heard;
mod heirs;
mod held_keys;
mod home_bar;
mod host_ids;
mod inputs;
mod inspect;
#[cfg(target_os = "linux")]
mod intro_pixels;
mod kept_trees;
mod keys;
mod layout;
mod leaving;
mod links;
mod long_page;
mod long_press;
#[cfg(target_os = "linux")]
mod look;
#[cfg(target_os = "linux")]
mod measure;
mod motion;
mod moves;
mod moving_pictures;
mod named_scroller;
mod nested_scroll;
mod opened_aside;
mod out_of_sight;
mod overlay;
mod own_keys;
mod page_motion;
mod pans;
mod picture_memory;
#[cfg(target_os = "linux")]
pub(super) mod picture_pixels;
mod picture_presentation;
mod picture_touch;
mod plays;
mod pointer;
mod press_release;
mod primitives;
mod reached;
mod reader_scroll;
mod redraw;
mod rich_tooltip;
mod selection;
mod send_trace;
mod sheet;
mod shown_through;
mod side_buttons;
#[cfg(target_os = "linux")]
mod snap;
mod stays;
mod stood;
mod taps;
mod title_row;
mod told_by_focus;
mod told_walk;
mod tooltip_containment;
mod touch_editing;
mod typed;
mod unfolds;
mod uniform_list;
mod variable_list;
mod widths;

#[test]
fn zoom_scales_typography_spacing_and_control_dimensions_together() {
    use gpui_kit::{AbsoluteLength, DefiniteLength};
    let set = Arc::new(
        div()
            .w(px(80.))
            .p(px(4.))
            .text_size(px(14.))
            .line_height(px(20.))
            .style()
            .clone(),
    );
    let by = 19. / 17.;
    let drawn = super::scaled(set.clone(), Some(by));
    assert_eq!(
        drawn.text.font_size,
        Some(AbsoluteLength::Pixels(px(14. * by)))
    );
    assert_eq!(
        drawn.text.line_height,
        Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(px(
            20. * by
        ))))
    );
    assert_eq!(drawn.size.width, Some(px(80. * by).into()));
    assert_eq!(drawn.padding.top, Some(px(4. * by).into()));
    assert!(
        Arc::ptr_eq(&super::scaled(set.clone(), None), &set),
        "the default draws as sent"
    );
    let relative = Arc::new(div().line_height(gpui_kit::relative(1.5)).style().clone());
    assert!(Arc::ptr_eq(
        &super::scaled(relative.clone(), Some(by)),
        &relative
    ));
    let rems = Arc::new(div().text_size(gpui_kit::rems(1.)).style().clone());
    assert_eq!(
        super::scaled(rems, Some(2.)).text.font_size,
        Some(AbsoluteLength::Rems(gpui_kit::rems(2.)))
    );
}

#[gpui_kit::test]
fn zoom_renders_text_line_height_and_control_padding_proportionally(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let label = wire::Node::Text(view_wire::TextNode {
        id: Some(named_id("label")),
        style: crate::render::test_style(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .style()
                .clone(),
        ),
        content: "Zoom".into(),
        transform: None,
    });
    let root = container_with_style(
        "control",
        div().w(px(80.)).p(px(4.)).bg(rgb(0xff0000)).style().clone(),
        [label],
    );
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    for points in [19, 17] {
        native.update(|window, cx| {
            cx.set_global(crate::session::TextSize::of_points(Some(points)));
            crate::render::refresh_and_draw(window, cx);
            let quad = window
                .painted_quads()
                .into_iter()
                .find(|q| q.background.as_solid() == Some(rgb(0xff0000).into()))
                .unwrap();
            let by = points as f32 / 17. * window.scale_factor();
            assert_eq!(quad.bounds.size.width.0, (80. * by).round());
            assert_eq!(quad.bounds.size.height.0, (28. * by).round());
        });
    }
}

#[gpui_kit::test]
fn a_trees_own_text_size_draws_whatever_every_windows_size_is(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_global(crate::session::TextSize::of_points(Some(21))));
    let label = wire::Node::Text(view_wire::TextNode {
        id: Some(named_id("label")),
        style: crate::render::test_style(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .style()
                .clone(),
        ),
        content: "Zoom".into(),
        transform: None,
    });
    let root = container_with_style(
        "control",
        div().w(px(80.)).p(px(4.)).bg(rgb(0xff0000)).style().clone(),
        [label],
    );
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    for (own, points) in [(Some(15), 15.), (Some(17), 17.), (None, 21.)] {
        let own = own.map(|points| crate::session::TextSize::of_points(Some(points)));
        cx.update(|cx| window.update(cx, |tree, _, cx| tree.set_text_size(own, cx)))
            .unwrap();
        native.update(|window, cx| {
            crate::render::refresh_and_draw(window, cx);
            let quad = window
                .painted_quads()
                .into_iter()
                .find(|q| q.background.as_solid() == Some(rgb(0xff0000).into()))
                .unwrap();
            let by = points / 17. * window.scale_factor();
            assert_eq!(quad.bounds.size.width.0, (80. * by).round(), "{own:?}");
            assert_eq!(quad.bounds.size.height.0, (28. * by).round(), "{own:?}");
        });
    }
}

#[gpui_kit::test]
fn zoom_uses_one_rem_base_below_an_already_zoomed_parent(cx: &mut gpui_kit::TestAppContext) {
    struct Host(Entity<ViewTree>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .text_size(gpui_kit::rems(19. / 17.))
                .line_height(gpui_kit::relative(1.))
                .child(self.0.clone())
        }
    }
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_global(crate::session::TextSize::of_points(Some(19))));
    let root = container_with_style(
        "control",
        div().w(px(80.)).p(px(4.)).bg(rgb(0xff0000)).style().clone(),
        [text("label", "Zoom")],
    );
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| {
        Host(cx.new(|_| ViewTree::new(root)))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let quad = window
            .painted_quads()
            .into_iter()
            .find(|q| q.background.as_solid() == Some(rgb(0xff0000).into()))
            .unwrap();
        let by = 19. / 17. * window.scale_factor();
        let height = (f32::from(window.rem_size()) + 8.) * by;
        assert_eq!(quad.bounds.size.height.0, height.round());
    });
}
