//! The consent card, the same on every device: what a yes does first, what follows from it, whose words those are,
//! the facts, the exact values behind them, folded, then the no (Cancel, unless the card words it) and the verb, in the
//! danger fill where it takes something away. The words scroll when they outgrow the room, with a bar that says so; the
//! two buttons stay. Each shell docks it in its own dialog or sheet.
use super::{Card, Fact};
use crate::a11y::Control as _;
use crate::fonts::{FAMILY_MONO, FAMILY_UI};
use crate::haptics::Pressed as _;
use crate::locale::{InEach, Tongue, Words};
use crate::theme::hsla as color;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, ScrollHandle, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, relative, svg,
};

/// A size and its line height.
#[derive(Clone, Copy)]
struct Type(f64, f64);

impl Type {
    fn grown(self, by: f64) -> Self {
        Self(self.0 * by, self.1 * by)
    }
}

/// What a person answers the card with.
#[derive(Clone, Copy)]
pub enum Hand {
    Pointer,
    /// `letters`: the text size chosen, as a multiple of the default.
    Finger {
        letters: f32,
    },
}

/// The card's measures: a pointer's, or a finger's.
#[derive(Clone, Copy)]
struct Sizes {
    inset: f64,
    head: Type,
    body: Type,
    small: Type,
    fact: Type,
    /// Above and below a fact.
    row: f64,
    button: f64,
    /// The two buttons fill the card's width.
    spread: bool,
    /// What stands side by side stands one under another, for letters this large.
    stacked: bool,
}

const POINTER: Sizes = Sizes {
    inset: design::spacing::XL,
    head: Type(design::type_scale::TITLE, 22.),
    body: Type(design::type_scale::BODY, 20.),
    small: Type(design::type_scale::SECONDARY, 17.),
    fact: Type(design::type_scale::BODY, 18.),
    row: design::spacing::SM,
    button: design::height::CONTROL,
    spread: false,
    stacked: false,
};

const FINGER: Sizes = {
    use design::type_scale::touch;
    Sizes {
        inset: design::spacing::BLOCK,
        head: Type(touch::TITLE, 24.),
        body: Type(touch::BODY, touch::BODY_LINE),
        small: Type(touch::SECONDARY, touch::SECONDARY_LINE),
        fact: Type(touch::SMALL, touch::SMALL_LINE),
        row: design::spacing::LG,
        button: design::height::touch::CONTROL,
        spread: true,
        stacked: false,
    }
};

impl Sizes {
    fn of(hand: Hand) -> Self {
        let Hand::Finger { letters } = hand else {
            return POINTER;
        };
        let by = f64::from(letters).max(1.);
        Self {
            head: FINGER.head.grown(by),
            body: FINGER.body.grown(by),
            small: FINGER.small.grown(by),
            fact: FINGER.fact.grown(by),
            stacked: crate::session::stacked(letters),
            ..FINGER
        }
    }
}

/// What is asked, as tall as its words or as the room left them, its scrollbar over its edge.
#[derive(IntoElement)]
struct Asked(Stateful<Div>);

impl RenderOnce for Asked {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = window.use_keyed_state("consent-scroll", cx, |_, _| ScrollHandle::default());
        let scroll = scroll.read(cx).clone();
        let bar = crate::render::bar(&scroll, gpui_base::ScrollbarAxis::Vertical);
        div()
            .relative()
            .flex_grow(1.)
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.0.track_scroll(&scroll))
            .child(bar)
    }
}

/// What nobody reads by eye, under the one line that opens it.
#[derive(IntoElement)]
struct Exact {
    called: Words,
    values: Vec<Fact>,
    sizes: Sizes,
    palette: design::Palette,
}

impl RenderOnce for Exact {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            called,
            values,
            sizes,
            palette,
        } = self;
        let open = window.use_keyed_state("consent-exact-open", cx, |_, _| false);
        let is_open = *open.read(cx);
        let icon = match is_open {
            true => "icons/chevron-down.svg",
            false => "icons/chevron-right.svg",
        };
        let muted = color(palette.muted);
        let line = face(sizes.fact, design::weight::MEDIUM, false)
            .id("consent-exact")
            .control(Role::Button, called.clone())
            .aria_expanded(is_open)
            .flex()
            .items_center()
            .gap(px(design::spacing::XS as f32))
            .py(px(sizes.row as f32))
            .border_t_1()
            .border_color(color(palette.border))
            .text_color(muted)
            .cursor_pointer()
            .on_press(move |_, _, cx| {
                cx.stop_propagation();
                open.update(cx, |open, cx| {
                    *open = !*open;
                    cx.notify();
                });
            })
            .child(called)
            .child(
                svg()
                    .path(icon)
                    .flex_none()
                    .size(px(sizes.fact.0 as f32))
                    .text_color(muted),
            );
        let values = (values.into_iter().enumerate()).filter(|_| is_open);
        let row = |(at, fact)| row("consent-exact-value", at, fact, &sizes, palette);
        div()
            .flex()
            .flex_col()
            .child(crate::a11y::keyboard(line, color(palette.foreground)))
            .children(values.map(row))
    }
}

pub fn counts(click: &ClickEvent) -> bool {
    click.click_count() == 1
}

/// The card for `said`: Cancel answers no (`answer(false)`), the verb `approved`. Said in each language the app brings,
/// it holds no network's words.
pub fn card(
    said: &InEach<Card>,
    hand: Hand,
    palette: design::Palette,
    t: Tongue,
    approved: impl Fn(&mut App) + 'static,
    answer: impl Fn(bool, &mut App) + 'static,
) -> Stateful<Div> {
    let (said, t) = (said.said(t).clone(), t.asking());
    let sizes = Sizes::of(hand);
    let inset = px(sizes.inset as f32);
    let line = |id: &'static str, size: Type, tone: design::Color, text: Words| {
        face(size, design::weight::REGULAR, false)
            .text_color(color(tone))
            .child(crate::a11y::words(id, text))
    };
    let said_in = crate::a11y::scrolls(
        div().id("consent-said").overflow_y_scroll(),
        Role::Group,
        say!(t, what_is_asked),
        color(palette.foreground),
    );
    let head = face(sizes.head, design::weight::STRONG, false)
        .id("consent-head")
        .text_color(color(palette.foreground));
    let words = div()
        .flex()
        .flex_col()
        .gap(px(design::spacing::SM as f32))
        .child(crate::a11y::heading(head, 1, said.head))
        .child(line(
            "consent-body",
            sizes.body,
            palette.foreground,
            said.body,
        ))
        .children(
            said.source
                .map(|source| line("consent-source", sizes.small, palette.muted, source)),
        );
    let facts = (said.facts.into_iter().enumerate())
        .map(|(at, fact)| row("consent-fact", at, fact, &sizes, palette));
    let exact = (!said.exact.is_empty()).then(|| Exact {
        called: say!(t, exact_values),
        values: said.exact,
        sizes,
        palette,
    });
    let cancel = button(
        "consent-cancel",
        said.refuse.unwrap_or_else(|| say!(t, cancel)),
        &sizes,
        palette,
        None,
        move |_, cx| answer(false, cx),
    );
    let ground = match said.danger {
        true => palette.danger,
        false => palette.primary,
    };
    let verb = button(
        "consent-approve",
        said.verb,
        &sizes,
        palette,
        Some(ground),
        move |click, cx| {
            if counts(click) {
                approved(cx)
            }
        },
    );
    let mut buttons = div()
        .flex_none()
        .flex()
        .gap(px(design::spacing::SM as f32))
        .p(inset);
    buttons = match (sizes.stacked, sizes.spread) {
        (true, _) => buttons.flex_col().child(verb).child(cancel),
        (false, true) => buttons
            .child(cancel.w(relative(1. / 3.)).flex_none())
            .child(verb.flex_1()),
        (false, false) => buttons.justify_end().child(cancel).child(verb),
    };
    div()
        .id("consent-card")
        .min_h_0()
        .flex()
        .flex_col()
        .child(Asked(
            said_in
                .flex_grow(1.)
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(design::spacing::BLOCK as f32))
                .px(inset)
                .when(!sizes.spread, |said| said.pt(inset))
                .child(words)
                .child(div().flex().flex_col().children(facts).children(exact)),
        ))
        .child(buttons)
}

fn face(Type(size, line): Type, weight: f64, mono: bool) -> Div {
    div()
        .font_family(match mono {
            true => FAMILY_MONO,
            false => FAMILY_UI,
        })
        .font_weight(FontWeight(weight as f32))
        .text_size(px(size as f32))
        .line_height(px(line as f32))
}

/// A fact, read as one: its value next to its label.
fn row(id: &str, at: usize, fact: Fact, sizes: &Sizes, palette: design::Palette) -> Stateful<Div> {
    let regular = design::weight::REGULAR;
    let said = Words::joined([fact.label.clone(), fact.value.clone()], ": ");
    let row = div()
        .id(gpui_kit::SharedString::from(format!("{id}-{at}")))
        .flex()
        .map(|fact| match sizes.stacked {
            true => fact.flex_col(),
            false => fact.items_start().gap(px(design::spacing::LG as f32)),
        })
        .py(px(sizes.row as f32))
        .border_t_1()
        .border_color(color(palette.border))
        .child(
            face(sizes.fact, regular, false)
                .when(!sizes.stacked, |label| {
                    label.w(px(design::width::LABEL as f32))
                })
                .flex_none()
                .text_color(color(palette.muted))
                .child(fact.label),
        )
        .child(
            face(sizes.fact, regular, fact.mono)
                .flex_1()
                .min_w_0()
                .text_color(color(palette.foreground))
                .child(fact.value),
        );
    crate::a11y::read_as(row, said)
}

/// A button filled with `ground`, or an outline.
fn button(
    id: &'static str,
    label: Words,
    sizes: &Sizes,
    palette: design::Palette,
    ground: Option<design::Color>,
    run: impl Fn(&ClickEvent, &mut App) + 'static,
) -> Stateful<Div> {
    let (edge, ink) = match ground {
        Some(ground) => (ground, palette.background),
        None => (palette.border_strong, palette.foreground),
    };
    let button = face(sizes.body, design::weight::MEDIUM, false)
        .id(id)
        .control(Role::Button, label.clone())
        .min_h(px(sizes.button as f32))
        .min_w(px(design::width::NUMBER as f32))
        .px(px(design::spacing::BLOCK as f32))
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(color(edge))
        .when_some(ground, |button, ground| button.bg(color(ground)))
        .text_color(color(ink))
        .cursor_pointer()
        .on_press(move |click, _, cx| {
            cx.stop_propagation();
            run(click, cx)
        })
        .child(
            div()
                .min_w_0()
                .when(!sizes.stacked, |label| label.truncate())
                .child(label),
        );
    crate::a11y::keyboard(button, color(palette.foreground))
}
