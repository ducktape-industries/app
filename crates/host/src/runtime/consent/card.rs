//! The consent card, the same on every device: what a yes does first, what follows from it, whose words those are,
//! the facts, the exact values behind them, folded, then the no (Cancel, unless the card words it) and the verb, in the
//! danger fill where it takes something away. A card with ways has a row for each in place of the verb. The words scroll
//! when they outgrow the room, with a bar that says so; the two buttons stay. Each shell docks it in its own dialog or
//! sheet.
use super::{Answer, Card, Fact, Way};
use crate::a11y::Control as _;
use crate::fonts::{FAMILY_MONO, FAMILY_UI};
use crate::haptics::Pressed as _;
use crate::letters::Lettered as _;
use crate::locale::{InEach, Tongue, Words};
use crate::theme::hsla as color;
use design::type_scale::{Set, Step};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AccessibleAction, App, Bounds, Canvas, ClickEvent, Div, ElementId, Entity, FontWeight,
    InteractiveElement as _, IntoElement, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    ParentElement as _, Pixels, Point, RenderOnce, Role, ScrollHandle, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px, relative, svg,
};
use std::rc::Rc;

/// What a person answers the card with.
#[derive(Clone, Copy)]
pub enum Hand {
    Pointer,
    /// `letters`: the text size chosen, as a multiple of the default.
    Finger {
        letters: f32,
    },
}

/// Which question the card holds: nothing one kept, the keys among it, goes over to the next.
pub struct Question {
    pub known_as: ElementId,
    pub is_in_sight: bool,
}

/// The card's measures: a pointer's, or a finger's.
#[derive(Clone, Copy)]
struct Sizes {
    inset: f64,
    head: Set,
    body: Set,
    small: Set,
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
    head: Step::Title.pointer(),
    body: Step::Body.pointer(),
    small: Step::Secondary.pointer(),
    row: design::spacing::SM,
    button: design::height::CONTROL,
    spread: false,
    stacked: false,
};

const FINGER: Sizes = Sizes {
    inset: design::spacing::BLOCK,
    head: Step::Title.touch(),
    body: Step::Body.touch(),
    small: Step::Secondary.touch(),
    row: design::spacing::LG,
    button: design::height::touch::CONTROL,
    spread: true,
    stacked: false,
};

impl Sizes {
    fn of(hand: Hand) -> Self {
        let Hand::Finger { letters } = hand else {
            return POINTER;
        };
        let by = f64::from(letters).max(1.);
        Self {
            head: FINGER.head.times(by),
            body: FINGER.body.times(by),
            small: FINGER.small.times(by),
            stacked: crate::session::stacked(letters),
            ..FINGER
        }
    }
}

/// What is asked, as tall as its words or as the room left them, its scrollbar over its edge.
#[derive(IntoElement)]
struct Said(Stateful<Div>);

impl RenderOnce for Said {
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
        let line = face(sizes.body, design::weight::MEDIUM, false)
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
                    .size(px(sizes.body.size as f32))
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

/// How a hand came to the verb since it stands where it does.
#[derive(Default)]
struct Came {
    at: Option<Bounds<Pixels>>,
    is_in_sight: bool,
    knows_the_pointer: bool,
    by_hand: bool,
    brought_in_sight: bool,
}

impl Came {
    fn takes_a_press(&self) -> bool {
        self.at.is_none() | self.by_hand
    }

    fn stands(&mut self, at: Bounds<Pixels>, is_in_sight: bool, window: &Window) {
        let has_moved = self.at.replace(at) != Some(at);
        let turned = std::mem::replace(&mut self.is_in_sight, is_in_sight) != is_in_sight;
        if !(has_moved | turned) {
            return;
        }
        let was_brought = std::mem::take(&mut self.brought_in_sight) & is_in_sight & !has_moved;
        if !was_brought {
            self.by_hand = !at.contains(&window.mouse_position());
        }
        self.knows_the_pointer =
            was_brought | (has_moved & is_in_sight & window.is_window_hovered());
    }

    fn sees(&mut self, pointer: Point<Pixels>, is_a_finger: bool) {
        let is_on_it = self.at.is_some_and(|at| at.contains(&pointer));
        let came_up_under_it = is_on_it & !self.knows_the_pointer & !is_a_finger;
        self.by_hand = (self.by_hand | !is_on_it) & !came_up_under_it;
        self.knows_the_pointer = true;
    }

    fn is_pressed(&mut self, is_a_finger: bool) {
        if !self.is_in_sight {
            self.by_hand |= is_a_finger;
            self.brought_in_sight = self.by_hand;
        }
    }

    fn is_left(&mut self) {
        self.knows_the_pointer &= self.is_in_sight;
    }

    fn counts(&mut self, click: &ClickEvent, is_a_finger: bool) -> bool {
        let is_a_key = matches!(click, ClickEvent::Keyboard(_));
        let came = self.by_hand | is_a_key;
        self.by_hand |= is_a_finger;
        came & (click.click_count() == 1)
    }
}

fn told(came: &Entity<Came>, cx: &mut App, of: impl FnOnce(&mut Came)) {
    came.update(cx, |came, cx| {
        let took = came.takes_a_press();
        of(came);
        if took != came.takes_a_press() {
            cx.notify();
        }
    });
}

fn follows(came: &Entity<Came>, is_in_sight: bool) -> Canvas<()> {
    let [stands, moved, pressed, left] = std::array::from_fn(|_| came.clone());
    canvas(
        move |at, window, cx| {
            let took = stands.read(cx).takes_a_press();
            let takes = stands.update(cx, |came, _| {
                came.stands(at, is_in_sight, window);
                came.takes_a_press()
            });
            if took != takes {
                cx.defer(move |cx| stands.update(cx, |_, cx| cx.notify()));
            }
        },
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    let is_a_finger = window.last_input_was_touch();
                    told(&moved, cx, |came| came.sees(event.position, is_a_finger));
                }
            });
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.capture() {
                    let is_a_finger = window.last_input_was_touch();
                    told(&pressed, cx, |came| {
                        came.sees(event.position, is_a_finger);
                        came.is_pressed(is_a_finger);
                    });
                }
            });
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase.capture() {
                    told(&left, cx, Came::is_left);
                }
            });
        },
    )
    .absolute()
    .inset(px(-1.))
}

/// The verb, an outline until a hand came to it: a view chooses when its question comes up under one.
#[derive(IntoElement)]
struct Yes {
    verb: Words,
    tone: design::Color,
    is_in_sight: bool,
    sizes: Sizes,
    palette: design::Palette,
    approved: Rc<dyn Fn(&mut App)>,
}

impl RenderOnce for Yes {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let came = window.use_keyed_state("consent-came", cx, |_, _| Came::default());
        let paint = match came.read(cx).takes_a_press() {
            true => Paint::Filled(self.tone),
            false => Paint::Outline(self.tone),
        };
        let follows = follows(&came, self.is_in_sight);
        let (pressed, read) = (self.approved.clone(), self.approved);
        let fills = self.sizes.spread & !self.sizes.stacked;
        let run = move |click: &ClickEvent, window: &mut Window, cx: &mut App| {
            let is_a_finger = window.last_input_was_touch();
            let mut counts = false;
            told(&came, cx, |came| counts = came.counts(click, is_a_finger));
            if counts {
                pressed(cx)
            }
        };
        let (id, sizes) = ("consent-approve", &self.sizes);
        button(id, self.verb, sizes, self.palette, paint, run)
            .relative()
            .when(fills, |verb| verb.flex_1())
            .on_a11y_action(AccessibleAction::Click, move |_, _, cx| read(cx))
            .child(follows)
    }
}

/// The card for `said`: Cancel answers no and a way itself (`answer`), the verb `approved`. Said in each language the app
/// brings, it holds no network's words.
pub fn card(
    question: Question,
    said: &InEach<Card>,
    hand: Hand,
    palette: design::Palette,
    t: Tongue,
    approved: impl Fn(&mut App) + 'static,
    answer: impl Fn(Answer, &mut App) + 'static,
) -> Stateful<Div> {
    let answer = Rc::new(answer);
    let (said, t) = (said.said(t).clone(), t.asking());
    let sizes = Sizes::of(hand);
    let inset = px(sizes.inset as f32);
    let line = |id: &'static str, set: Set, tone: design::Color, text: Words| {
        face(set, design::weight::REGULAR, false)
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
        .children(
            (!said.body.is_empty())
                .then(|| line("consent-body", sizes.body, palette.foreground, said.body)),
        )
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
        Paint::Cancel,
        {
            let answer = answer.clone();
            move |_, _, cx| answer(Answer::No, cx)
        },
    );
    let picks = !said.ways.is_empty();
    let ways = (said.ways.into_iter().enumerate()).map(|(at, way)| {
        let answer = answer.clone();
        way_row(at, way, &sizes, palette, move |cx| {
            answer(Answer::Way(at), cx)
        })
    });
    let ways = div().flex().flex_col().children(ways);
    let tone = match said.danger {
        true => palette.danger,
        false => palette.primary,
    };
    let verb = Yes {
        verb: said.verb,
        tone,
        is_in_sight: question.is_in_sight,
        sizes,
        palette,
        approved: Rc::new(approved),
    };
    let mut buttons = div()
        .flex_none()
        .flex()
        .gap(px(design::spacing::SM as f32))
        .p(inset);
    buttons = match (sizes.stacked, sizes.spread) {
        (_, true) if picks => buttons.child(cancel.flex_1()),
        (_, false) if picks => buttons.justify_end().child(cancel),
        (true, _) => buttons.flex_col().child(verb).child(cancel),
        (false, true) => buttons
            .child(cancel.w(relative(1. / 3.)).flex_none())
            .child(verb),
        (false, false) => buttons.justify_end().child(cancel).child(verb),
    };
    div()
        .id(question.known_as)
        .min_h_0()
        .flex()
        .flex_col()
        .child(Said(
            said_in
                .flex_grow(1.)
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(design::spacing::BLOCK as f32))
                .px(inset)
                .when(!sizes.spread, |said| said.pt(inset))
                .child(words)
                .child(div().flex().flex_col().children(facts).children(exact))
                .when(picks, |said| said.child(ways)),
        ))
        .child(buttons)
}

fn face(set: Set, weight: f64, mono: bool) -> Div {
    div()
        .font_family(match mono {
            true => FAMILY_MONO,
            false => FAMILY_UI,
        })
        .font_weight(FontWeight(weight as f32))
        .set_in(set)
}

/// A way to go on, and what comes of it.
fn way_row(
    at: usize,
    way: Way,
    sizes: &Sizes,
    palette: design::Palette,
    run: impl Fn(&mut App) + 'static,
) -> Stateful<Div> {
    let sign = |path: &'static str, size: f64| {
        svg()
            .path(path)
            .flex_none()
            .size(px(size as f32))
            .text_color(color(palette.muted))
    };
    let Way { icon, name, about } = way;
    let about = about.map(|about| {
        face(sizes.small, design::weight::REGULAR, false)
            .text_color(color(palette.muted))
            .child(about)
    });
    let row = div()
        .id(("consent-way", at))
        .control(Role::Button, name.clone())
        .min_h(px(sizes.button as f32))
        .py(px(design::spacing::LG as f32))
        .flex()
        .items_center()
        .gap(px(design::spacing::LG as f32))
        .border_t_1()
        .border_color(color(palette.border))
        .cursor_pointer()
        .on_press(move |_, _, cx| {
            cx.stop_propagation();
            run(cx)
        })
        .child(sign(icon, sizes.body.line.unwrap_or(sizes.body.size)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    face(sizes.body, design::weight::MEDIUM, false)
                        .text_color(color(palette.foreground))
                        .child(name),
                )
                .children(about),
        )
        .child(sign("icons/chevron-right.svg", sizes.body.size));
    crate::a11y::keyboard(row, color(palette.foreground))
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
            face(sizes.body, regular, false)
                .when(!sizes.stacked, |label| {
                    label.w(px(design::width::LABEL as f32))
                })
                .flex_none()
                .text_color(color(palette.muted))
                .child(fact.label),
        )
        .child(
            face(sizes.body, regular, fact.mono)
                .flex_1()
                .min_w_0()
                .text_color(color(palette.foreground))
                .child(fact.value),
        );
    crate::a11y::read_as(row, said)
}

enum Paint {
    Cancel,
    Outline(design::Color),
    Filled(design::Color),
}

fn button(
    id: &'static str,
    label: Words,
    sizes: &Sizes,
    palette: design::Palette,
    paint: Paint,
    run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (edge, ink, ground) = match paint {
        Paint::Cancel => (palette.border_strong, palette.foreground, None),
        Paint::Outline(tone) => (tone, tone, None),
        Paint::Filled(tone) => (tone, palette.background, Some(tone)),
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
        .on_press(move |click, window, cx| {
            cx.stop_propagation();
            run(click, window, cx)
        })
        .child(
            div()
                .min_w_0()
                .when(!sizes.stacked, |label| label.truncate())
                .child(label),
        );
    crate::a11y::keyboard(button, color(palette.foreground))
}
