//! The design canvas's vocabulary, one to one: its colors, and the handful
//! of elements every screen is built from, each with the canvas's own CSS
//! values (`font: 500 15px`, `height: 44px`, `border: 1.5px solid`). A
//! screen is ported from its board by reading the DOM and writing these.

use crate::a11y::Control as _;
use ducktape_host::locale::Words;
pub(super) use ducktape_host::motion::done_for_a_moment;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The canvas's colors for one appearance.
#[derive(Clone, Copy)]
pub(super) struct Ink {
    pub(super) bg: Hsla,
    /// text, the primary fill
    pub(super) ink: Hsla,
    /// what a person picked in Settings: the frame of the window with the keys
    pub(super) accent: Hsla,
    pub(super) muted: Hsla,
    /// hairlines
    pub(super) line: Hsla,
    /// the segmented row's frame, a window's frame on the desk
    pub(super) strong: Hsla,
    /// the border of what is found by its border alone, a text field, a switch
    /// off and a check box: 3:1 against the page and a chosen row
    /// (AX-121; owner, 2026-09-28)
    pub(super) field: Hsla,
    /// the figure's panel, a chosen row
    pub(super) surface: Hsla,
    /// a step above `surface`: the layout thumbnails' chosen row
    pub(super) raised: Hsla,
    /// quieter than `muted`, and no word nor mark: the layout thumbnails' idle rows
    pub(super) faint: Hsla,
    /// the drawing in characters
    pub(super) figure: Hsla,
    pub(super) danger: Hsla,
    /// the ground of a row that tells an error
    pub(super) danger_ground: Hsla,
    pub(super) warning: Hsla,
    /// the ground of a row that tells a warning
    pub(super) warning_ground: Hsla,
    pub(super) ok: Hsla,
    pub(super) agent_ground: Hsla,
    pub(super) card: Hsla,
}

impl Ink {
    /// The colour a control's focus ring and border take: ink, and on a
    /// control filled with ink the page's colour, so the ring stays seen.
    pub(super) fn ring(&self, filled: bool) -> Hsla {
        match filled {
            true => self.bg,
            false => self.ink,
        }
    }

    pub(super) fn of(look: design::Look, dark: bool) -> Self {
        let palette = look.palette(dark);
        let colour = ducktape_host::theme::hsla;
        let toward_page = |from: design::Color, share: f32| {
            colour(std::array::from_fn(|channel| {
                from[channel] + (palette.background[channel] - from[channel]) * share
            }))
        };
        Self {
            bg: colour(palette.background),
            ink: colour(palette.foreground),
            accent: colour(palette.accent),
            muted: colour(palette.muted),
            line: colour(palette.border),
            strong: colour(palette.border_strong),
            field: toward_page(palette.foreground, FIELD_SHARE_OF_PAGE),
            surface: colour(palette.surface),
            raised: colour(palette.surface_raised),
            faint: colour(palette.faint),
            figure: toward_page(palette.foreground, FIGURE_SHARE_OF_PAGE),
            danger: colour(palette.danger),
            danger_ground: colour(palette.danger_soft),
            warning: colour(palette.warning),
            warning_ground: colour(palette.warning_soft),
            ok: colour(palette.success),
            agent_ground: colour(palette.agent_soft),
            card: colour(match dark {
                true => palette.surface_raised,
                false => palette.background,
            }),
        }
    }
}

const FIELD_SHARE_OF_PAGE: f32 = 0.45;
const FIGURE_SHARE_OF_PAGE: f32 = 0.2;

/// The canvas is a board to present: its type reads large in a desktop
/// window. Every size in these ports is the canvas's own, put through this:
/// up to 13px it stands, above it the step is roughly halved (32 → 23,
/// 16 → 14.7, 15 → 14.1). The one knob for the whole shell's scale.
pub(super) fn fit(size: f32) -> f32 {
    match size <= 13. {
        true => size,
        false => 13. + (size - 13.) * 0.55,
    }
}

/// A control's height, shrunk with its type (44 → 36, 34 → 28, 56 → 46).
pub(super) fn tall(height: f32) -> f32 {
    (height * 0.82).round()
}

/// How far a press reaches past what is drawn, on each side it is given to: a line of type and a
/// segment are 21 pixels tall, and the least a pointer is given is `design::height::HIT`.
pub(super) const REACH: f32 = 2.;

/// `element`, pressed [`REACH`] above and below what it draws, and as tall in its row as before.
pub(super) fn reaching<E: Styled>(element: E) -> E {
    element.py(px(REACH)).my(px(-REACH))
}

/// `font: <weight> <size>px 'Instrument Sans'`.
pub(super) fn sans(weight: u16, size: f32) -> Div {
    div()
        .font_family(super::theme::FAMILY_UI)
        .font_weight(FontWeight(weight as f32))
        .text_size(px(fit(size)))
}

/// `font: <weight> <size>px 'IBM Plex Mono'`.
pub(super) fn mono(weight: u16, size: f32) -> Div {
    div()
        .font_family(super::theme::FAMILY_MONO)
        .font_weight(FontWeight(weight as f32))
        .text_size(px(fit(size)))
}

/// Words assistive technology reads: a `Label` whose value is `text`, as
/// gpui's own `Text` has it. `id` is explicit: the `text!` macro derives
/// one from its call site, and text mapped over a list would share it.
pub(super) fn words(id: impl Into<ElementId>, text: Words) -> crate::a11y::Words {
    crate::a11y::words(id, text)
}

/// `<h1>`: `400 32px/1.18`; the screen's one `Heading`, level 1, its words
/// its name and its value, as the presenter's headings carry them. One
/// node: a `Text` inside would be a second one reading the same words.
pub(super) fn h1(id: impl Into<ElementId>, text: Words, ink: &Ink) -> Stateful<Div> {
    let title = sans(400, 32.)
        .id(id)
        .control(Role::Heading, text.clone())
        .aria_value(SharedString::from(text.clone()));
    crate::a11y::at_level(title, 1)
        .line_height(px(fit(32.) * 1.18))
        .text_color(ink.ink)
        .child(text)
}

/// The heading of a part, drawn in capitals and said as it is written.
pub(super) fn capitals(id: impl Into<ElementId>, title: Words) -> Stateful<Div> {
    let heading = div()
        .id(id)
        .control(Role::Heading, title.clone())
        .aria_value(SharedString::from(title.clone()));
    crate::a11y::at_level(heading, 3).child(Words::as_is(title.to_uppercase()))
}

/// The lead under a headline: `400 16px/1.65`, in ink.
pub(super) fn lead(id: impl Into<ElementId>, text: Words, ink: &Ink) -> Div {
    sans(400, 16.)
        .line_height(px(fit(16.) * 1.65))
        .text_color(ink.ink)
        .child(words(id, text))
}

/// A small muted note: `400 13px/1.55`.
pub(super) fn note(id: impl Into<ElementId>, text: Words, color: Hsla) -> Div {
    note_text(color).child(words(id, text))
}

pub(super) fn note_text(color: Hsla) -> Div {
    sans(400, 13.).line_height(px(13. * 1.55)).text_color(color)
}

/// Words that change while they stand, said again as they do.
pub(super) fn status(id: impl Into<ElementId>, text: Words) -> Stateful<Div> {
    crate::a11y::live(
        div().id(id),
        Role::Status,
        accesskit::Live::Polite,
        text.clone(),
    )
    .child(text)
}

/// A step label or caption: `400 12px MONO`, muted.
pub(super) fn tag(id: impl Into<ElementId>, text: Words, ink: &Ink) -> Div {
    mono(400, 12.).text_color(ink.muted).child(words(id, text))
}

/// A field's `<label>`: `500 14px`.
pub(super) fn label(id: impl Into<ElementId>, text: Words, ink: &Ink) -> Div {
    sans(500, 14.).text_color(ink.ink).child(words(id, text))
}

/// `<label>` over its control, `gap: 8px`, and a line under it; `id` is
/// the label's.
pub(super) fn field(
    id: impl Into<ElementId>,
    text: Words,
    control: AnyElement,
    below: Option<AnyElement>,
    ink: &Ink,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(label(id, text, ink))
        .child(control)
        .children(below)
}

/// Whether a button takes a press: `Off` reads at 0.3, and `Busy` takes
/// none because the work it started is in flight, which the in-progress
/// mark beside its words shows and assistive technology hears. A `bool` is
/// whether it is off.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Press {
    Ready,
    Off,
    Busy,
}

impl Press {
    pub(super) fn busy(busy: bool) -> Self {
        match busy {
            true => Self::Busy,
            false => Self::Ready,
        }
    }
}

impl From<bool> for Press {
    fn from(off: bool) -> Self {
        match off {
            true => Self::Off,
            false => Self::Ready,
        }
    }
}

/// The canvas's button kinds: a filled ink block, an ink outline.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Primary,
    Secondary,
    /// the outline at `height: 34px; padding: 0 12px; font-size: 14px`
    Small,
    /// a filled danger block: an act that deletes
    Danger,
}

/// The tip under a control the pointer rests on, or one drawn as a mark alone: the control's own
/// name, so it is that control's to say.
pub(super) fn tip(name: Words) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    use gpui_kit::component::tooltip::Tooltip;
    move |window, cx| {
        let name = name.clone();
        let said = move |_: &mut Window, _: &mut App| {
            crate::a11y::said_otherwise(div()).child(name.clone())
        };
        Tooltip::element(said).build(window, cx)
    }
}

/// `<button>`: `height 44px; padding 0 18px; border 1.5px solid ink;
/// font 500 15px`, filled for [`Kind::Primary`]. Off, it reads at 0.3;
/// busy, the loading circle turns beside its words ([`Press`]). Pressed,
/// it runs `run`.
pub(super) fn button(
    id: impl Into<ElementId>,
    text: Words,
    kind: Kind,
    run: impl Fn(&mut App) + 'static,
    press: impl Into<Press>,
    ink: &Ink,
) -> AnyElement {
    button_on(id, text, kind, move |_, cx| run(cx), press, ink)
}

pub(super) fn button_on(
    id: impl Into<ElementId>,
    text: Words,
    kind: Kind,
    run: impl Fn(&ClickEvent, &mut App) + 'static,
    press: impl Into<Press>,
    ink: &Ink,
) -> AnyElement {
    let run = move |click: &ClickEvent, _: &mut Window, cx: &mut App| run(click, cx);
    drawn(id.into(), text.clone(), text, kind, run, press.into(), ink).into_any_element()
}

pub(super) fn button_named(
    id: impl Into<ElementId>,
    text: impl IntoElement,
    name: Words,
    kind: Kind,
    run: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> AnyElement {
    let run = move |_: &ClickEvent, _: &mut Window, cx: &mut App| run(cx);
    drawn(id.into(), text, name, kind, run, Press::Ready, ink).into_any_element()
}

pub(super) fn button_in_window(
    id: impl Into<ElementId>,
    text: Words,
    kind: Kind,
    run: impl Fn(&mut Window, &mut App) + 'static,
    press: impl Into<Press>,
    ink: &Ink,
) -> AnyElement {
    let run = move |_: &ClickEvent, window: &mut Window, cx: &mut App| run(window, cx);
    drawn(id.into(), text.clone(), text, kind, run, press.into(), ink).into_any_element()
}

pub(super) fn radio_mark(picked: bool) -> &'static str {
    match picked {
        true => "icons/circle-dot.svg",
        false => "icons/circle.svg",
    }
}

pub(super) fn radio_button(
    id: impl Into<ElementId>,
    text: Words,
    says: Words,
    picked: bool,
    pick: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> AnyElement {
    let (lit, weight) = match picked {
        true => (ink.ink, 600),
        false => (ink.muted, 500),
    };
    let told = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(sans(weight, 15.).text_color(ink.ink).child(text.clone()))
        .child(
            sans(400, 13.)
                .line_height(px(13. * 1.55))
                .text_color(ink.muted)
                .child(says.clone()),
        );
    let button = div()
        .id(id)
        .control(Role::RadioButton, text)
        .aria_description(says)
        .aria_toggled(picked.into())
        .flex()
        .items_baseline()
        .gap(px(10.))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            pick(cx)
        })
        .child(sans(500, 15.).child(on_the_line(icon(radio_mark(picked), lit))))
        .child(told);
    crate::a11y::keyboard(button, ink.ring(false)).into_any_element()
}

/// How often a control was pressed to copy, known for as long as the control is drawn.
#[derive(Clone)]
pub(super) struct Copies(Entity<u64>);

impl Copies {
    pub(super) fn of(id: &SharedString, window: &mut Window, cx: &mut App) -> Self {
        Self(window.use_keyed_state(id.clone(), cx, |_, _| 0))
    }

    pub(super) fn times(&self, cx: &App) -> u64 {
        *self.0.read(cx)
    }

    pub(super) fn copy(&self, text: String, cx: &mut App) {
        super::spoken::copy(text, cx);
        self.0.update(cx, |times, cx| {
            *times += 1;
            cx.notify()
        });
    }
}

/// `rests`, giving way to "Copied" for a moment at each copy, in room for either.
pub(super) fn copied_over(copies: &Copies, rests: Words, cx: &App) -> Div {
    let copied = ducktape_host::locale::says(cx, "Copied", "복사됨");
    let room = div().h_0().overflow_hidden().invisible();
    let done = crate::a11y::said_otherwise(div().flex().justify_center().child(copied.clone()));
    done_for_a_moment(copies.times(cx), div().child(done), div().child(rests))
        .flex()
        .flex_col()
        .items_center()
        .child(room.child(copied))
}

/// A button that copies a text made as it is pressed.
#[derive(IntoElement)]
pub(super) struct CopyButton {
    id: SharedString,
    label: Words,
    name: Option<Words>,
    among_links: bool,
    text: Box<dyn Fn(&App) -> String>,
    ink: Ink,
}

pub(super) fn copy_button_of(
    id: impl Into<SharedString>,
    label: Words,
    text: impl Fn(&App) -> String + 'static,
    ink: &Ink,
) -> CopyButton {
    CopyButton {
        id: id.into(),
        label,
        name: None,
        among_links: false,
        text: Box::new(text),
        ink: *ink,
    }
}

pub(super) fn copy_button(
    id: impl Into<SharedString>,
    label: Words,
    text: impl Into<SharedString>,
    ink: &Ink,
) -> CopyButton {
    let text = text.into();
    copy_button_of(id, label, move |_| text.to_string(), ink)
}

impl CopyButton {
    /// What it copies, for one whose label doesn't say.
    pub(super) fn named(self, name: Words) -> Self {
        Self {
            name: Some(name),
            ..self
        }
    }

    /// Drawn as the links it stands beside.
    pub(super) fn among_links(self) -> Self {
        Self {
            among_links: true,
            ..self
        }
    }
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let copies = Copies::of(&self.id, window, cx);
        let said = copied_over(&copies, self.label.clone(), cx);
        let name = self.name.unwrap_or(self.label);
        let text = self.text;
        let run = move |cx: &mut App| copies.copy(text(cx), cx);
        match self.among_links {
            true => link(
                self.id,
                said,
                name,
                move |_, cx| run(cx),
                true,
                Press::Ready,
                &self.ink,
            ),
            false => button_named(self.id, said, name, Kind::Small, run, &self.ink),
        }
    }
}

/// A value read where it stands and copied whole by a press on it, in the type around it.
#[derive(IntoElement)]
pub(super) struct Copyable {
    id: SharedString,
    shown: Words,
    name: Option<Words>,
    beside: Option<Words>,
    whole: bool,
    text: SharedString,
    ink: Ink,
}

pub(super) fn copyable(
    id: impl Into<SharedString>,
    shown: Words,
    text: impl Into<SharedString>,
    ink: &Ink,
) -> Copyable {
    Copyable {
        id: id.into(),
        shown,
        name: None,
        beside: None,
        whole: false,
        text: text.into(),
        ink: *ink,
    }
}

impl Copyable {
    pub(super) fn named(self, name: Words) -> Self {
        Self {
            name: Some(name),
            ..self
        }
    }

    pub(super) fn beside(self, said: Option<Words>) -> Self {
        Self {
            beside: said,
            ..self
        }
    }

    /// Over as many lines as it needs, as a path has to be read to its end.
    pub(super) fn whole(self) -> Self {
        Self {
            whole: true,
            ..self
        }
    }
}

impl RenderOnce for Copyable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            shown,
            name,
            beside,
            whole,
            text,
            ink,
        } = self;
        let copies = Copies::of(&id, window, cx);
        let name = name.unwrap_or_else(|| {
            ducktape_host::locale::says(cx, format!("Copy {shown}"), format!("{shown} 복사"))
        });
        let glyph = |path, lit| on_the_line(icon(path, lit).size(px(14.)));
        let mark = done_for_a_moment(
            copies.times(cx),
            glyph("icons/check.svg", ink.ok),
            glyph("icons/copy.svg", ink.muted),
        );
        let hover = ink.surface;
        let value = reaching(div())
            .id(id)
            .control(Role::Button, name)
            .when_some(beside.clone(), |value, said| value.aria_description(said))
            .min_w_0()
            .px(px(4.))
            .mx(px(-4.))
            .flex()
            .items_baseline()
            .gap(px(8.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                copies.copy(text.to_string(), cx)
            })
            .child(marked(
                (div().min_w_0().child(shown)).when(!whole, |shown| shown.truncate()),
                beside,
                &ink,
            ))
            .child(mark);
        crate::a11y::keyboard(value, ink.ring(false))
    }
}

pub(super) fn marked(name: impl IntoElement, mark: Option<impl IntoElement>, ink: &Ink) -> Div {
    let mark = mark.map(|mark| {
        sans(500, 12.)
            .text_color(ink.muted)
            .flex_shrink_0()
            .child(mark)
    });
    div()
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(px(8.))
        .child(name)
        .children(mark)
}

pub(super) fn drawn(
    id: ElementId,
    text: impl IntoElement,
    name: Words,
    kind: Kind,
    run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    press: Press,
    ink: &Ink,
) -> Stateful<Div> {
    let disabled = press != Press::Ready;
    let (bg, fg, edge) = match kind {
        Kind::Primary => (ink.ink, ink.bg, ink.ink),
        Kind::Danger => (ink.danger, ink.bg, ink.danger),
        Kind::Secondary | Kind::Small => (gpui_kit::transparent_black(), ink.ink, ink.ink),
    };
    let filled = matches!(kind, Kind::Primary | Kind::Danger);
    let (height, pad, size) = match kind {
        Kind::Small => (34., 12., 14.),
        _ => (44., 18., 15.),
    };
    let button = sans(500, size)
        .id(id)
        .control(Role::Button, name)
        .h(px(tall(height)))
        .px(px(pad))
        .flex()
        .flex_shrink_0()
        .items_center()
        .border(px(1.5))
        .border_color(edge)
        .bg(bg)
        .text_color(fg)
        .when(press == Press::Off, |button| button.opacity(0.3))
        .when(!disabled, |button| {
            button.cursor_pointer().on_click(move |click, window, cx| {
                cx.stop_propagation();
                run(click, window, cx)
            })
        })
        .child(text)
        .when(press == Press::Busy, |button| {
            button.gap(px(8.)).child(spinner("busy", fg))
        });
    crate::a11y::Patch {
        busy: matches!(press, Press::Busy),
        disabled,
        ..Default::default()
    }
    .on(crate::a11y::keyboard(button, ink.ring(filled)))
}

pub(super) fn switch(
    id: impl Into<ElementId>,
    name: Words,
    on: bool,
    flip: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> Stateful<Div> {
    let track = track(on, ink);
    crate::a11y::keyboard(
        div()
            .id(id)
            .control(Role::Switch, name)
            .aria_toggled(on.into())
            .flex_none()
            .p(px(REACH))
            .m(px(-REACH))
            .cursor_pointer()
            .rounded_full()
            .on_click(move |_, _, cx| flip(cx))
            .child(track),
        ink.ink,
    )
}

/// `<span role=alert>`: `400 13px/1.5` in danger, read out at once as it
/// shows.
pub(super) fn alert(id: &'static str, said: Words, ink: &Ink) -> AnyElement {
    let alert = sans(400, 13.).line_height(px(13. * 1.5));
    alerting(alert.text_color(ink.danger), id, said).into_any_element()
}

/// Why what was just pressed was not done, under its row in Settings: said as it comes.
pub(super) fn undone(id: &'static str, said: Words, color: Hsla) -> Div {
    div().py(px(8.)).child(alerting(note_text(color), id, said))
}

pub(super) fn alerting(drawn: Div, id: &'static str, said: Words) -> Stateful<Div> {
    let drawn = drawn.id(id);
    crate::a11y::live(drawn, Role::Alert, accesskit::Live::Assertive, said.clone()).child(said)
}

/// `<a>`: `400 15px`, underlined, in ink; `small` is the back link's
/// `13px` muted. Pressed, it runs `run`.
pub(super) fn link_running(
    id: &'static str,
    text: Words,
    run: impl Fn(&mut App) + 'static,
    small: bool,
    ink: &Ink,
) -> AnyElement {
    link_pressed(id, text, run, small, Press::Ready, ink)
}

/// [`link_running`] whose words say what it does only beside the ones around it.
pub(super) fn link_named(
    id: &'static str,
    text: Words,
    name: Words,
    run: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> AnyElement {
    link(
        id,
        text,
        name,
        move |_, cx| run(cx),
        true,
        Press::Ready,
        ink,
    )
}

/// [`link_named`] that needs the window it is in.
pub(super) fn link_in_window(
    id: impl Into<ElementId>,
    text: Words,
    name: Words,
    run: impl Fn(&mut Window, &mut App) + 'static,
    ink: &Ink,
) -> AnyElement {
    link(id, text, name, run, true, Press::Ready, ink)
}

/// [`link_running`] that is off or busy as [`Press`] says: off, it reads at
/// 0.3; busy, the loading circle turns after its words.
pub(super) fn link_pressed(
    id: &'static str,
    text: Words,
    run: impl Fn(&mut App) + 'static,
    small: bool,
    press: Press,
    ink: &Ink,
) -> AnyElement {
    link(
        id,
        text.clone(),
        text,
        move |_, cx| run(cx),
        small,
        press,
        ink,
    )
}

fn link(
    id: impl Into<ElementId>,
    text: impl IntoElement,
    name: Words,
    run: impl Fn(&mut Window, &mut App) + 'static,
    small: bool,
    press: Press,
    ink: &Ink,
) -> AnyElement {
    let disabled = press != Press::Ready;
    let (size, color) = match small {
        true => (13., ink.muted),
        false => (15., ink.ink),
    };
    let hover = ink.muted;
    let link = reaching(sans(400, size))
        .id(id)
        .control(Role::Button, name)
        .text_color(color)
        .underline()
        .when(press == Press::Off, |link| link.opacity(0.3))
        .when(!disabled, move |link| {
            link.cursor_pointer()
                .hover(move |style| style.text_color(hover))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    run(window, cx)
                })
        })
        .child(text)
        .when(press == Press::Busy, |link| {
            link.flex()
                .items_center()
                .gap(px(6.))
                .child(spinner("busy", color))
        });
    crate::a11y::Patch {
        busy: matches!(press, Press::Busy),
        disabled,
        ..Default::default()
    }
    .on(crate::a11y::keyboard(link, ink.ink))
    .into_any_element()
}

const SPINNER: f32 = 16.;
const ONE_LINE_OF_THE_TYPE_AROUND: &str = "\u{200B}";

pub(super) fn spinner(id: impl Into<ElementId>, lit: Hsla) -> AnyElement {
    div()
        .id(id)
        .flex_none()
        .size(px(SPINNER))
        .child(ducktape_host::motion::loading_circle(px(SPINNER), lit))
        .into_any_element()
}

pub(super) fn icon(path: &'static str, lit: Hsla) -> Svg {
    svg()
        .path(path)
        .flex_none()
        .size(px(SPINNER))
        .text_color(lit)
}

pub(super) fn on_the_line(mark: impl IntoElement) -> Div {
    div()
        .w(px(SPINNER))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(ONE_LINE_OF_THE_TYPE_AROUND)
        .child(mark)
}

/// `<input>`'s box around a bare field: `height 44px; padding 0 12px;
/// border 1px solid field; font 400 15px`, the border in danger's colour where
/// what was typed `is_refused`. While the field is `focused` the box wears its
/// ring, whose ink hides that colour: the note under the field still says it.
pub(super) fn field_box(
    field: AnyElement,
    focused: bool,
    is_refused: bool,
    height: f32,
    ink: &Ink,
) -> Div {
    let border = match is_refused {
        true => ink.danger,
        false => ink.field,
    };
    let field_box = sans(400, 15.)
        .h(px(tall(height)))
        .px(px(12.))
        .flex()
        .items_center()
        .border_1()
        .border_color(border)
        .bg(ink.bg)
        .text_color(ink.ink)
        .child(div().flex_1().min_w_0().child(field));
    crate::a11y::around_field(field_box, focused, ink.ring(false))
}

/// A check box's square.
pub(super) fn check_mark(on: bool, ink: &Ink) -> Div {
    div()
        .size(px(16.))
        .flex_shrink_0()
        .border(px(1.5))
        .border_color(ink.field)
        .when(on, |mark| mark.bg(ink.ink))
}

fn track(on: bool, ink: &Ink) -> Div {
    div()
        .w(px(36.))
        .h(px(20.))
        .p(px(3.))
        .flex()
        .items_center()
        .when(on, |track| track.justify_end())
        .rounded_full()
        .border_1()
        .border_color(match on {
            true => ink.ink,
            false => ink.field,
        })
        .when(on, |track| track.bg(ink.ink))
        .child(div().size(px(12.)).rounded_full().bg(match on {
            true => ink.bg,
            false => ink.muted,
        }))
}

#[cfg(test)]
mod tests {
    use super::{Ink, Words};
    use gpui_kit::{Hsla, IntoElement as _, Rgba, Styled as _};

    /// A focused field's box wears the field mark, its border in the ring's
    /// ink over an error's danger; unfocused, the box keeps its border colour.
    #[test]
    fn a_focused_fields_box_wears_the_field_mark() {
        let ink = Ink::of(design::Look::default(), false);
        let field = || gpui_kit::div().into_any_element();
        let mut on = super::field_box(field(), true, true, 44., &ink);
        assert_eq!(
            on.style().box_shadow,
            Some(vec![crate::a11y::field_mark(ink.ring(false))])
        );
        assert_eq!(on.style().border_color, Some(ink.ring(false)));
        let mut off = super::field_box(field(), false, true, 44., &ink);
        assert_eq!(off.style().box_shadow, None);
        assert_eq!(off.style().border_color, Some(ink.danger));
    }

    /// What is found by its border alone is drawn with the one that reads at 3:1.
    #[test]
    fn a_field_a_switch_off_and_a_check_box_have_the_field_border() {
        for dark in [false, true] {
            let ink = Ink::of(design::Look::default(), dark);
            let empty = gpui_kit::div().into_any_element();
            let marks = [
                super::field_box(empty, false, false, 44., &ink),
                super::track(false, &ink),
                super::check_mark(false, &ink),
            ];
            for mut mark in marks {
                assert_eq!(mark.style().border_color, Some(ink.field));
            }
        }
    }

    struct CopyButtons;

    impl gpui_kit::Render for CopyButtons {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            use gpui_kit::ParentElement as _;
            let ink = Ink::of(design::Look::default(), false);
            let button = |id: &'static str, label: &'static str, text: &'static str| {
                super::copy_button(id, Words::as_is(label), text, &ink)
            };
            gpui_kit::div()
                .flex()
                .flex_col()
                .child(button("socket", "Copy", "/run/ducktape.sock"))
                .child(button("guide", "Copy instructions", "Run the agent"))
        }
    }

    #[gpui_kit::test]
    fn a_copy_button_says_copied_for_a_moment_at_every_press(cx: &mut gpui_kit::TestAppContext) {
        use crate::shell::layers::tests::{frame, press};
        use ducktape_host::motion::{DONE_STANDS, FADE};
        cx.update(|cx| {
            gpui_kit::init(cx);
            ducktape_host::ax::natives::serve(cx);
        });
        let size = gpui_kit::size(gpui_kit::px(400.), gpui_kit::px(200.));
        let window = cx.open_window(size, |_, _| CopyButtons);
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let words = |native: &mut gpui_kit::VisualTestContext| -> Vec<String> {
            frame(native);
            frame(native);
            native.update(|window, _| {
                let words = window.painted_words().map(|(words, _)| words.to_string());
                words.collect()
            })
        };
        for less_motion in [false, true] {
            native.update(|_, cx| cx.set_reduce_motion(less_motion));
            assert_eq!(words(&mut native), ["Copy", "Copy instructions"]);
            for (pressed, text, says) in [
                (
                    "Copy",
                    "/run/ducktape.sock",
                    ["Copied", "Copy instructions"],
                ),
                ("Copy instructions", "Run the agent", ["Copy", "Copied"]),
                ("Copy instructions", "Run the agent", ["Copy", "Copied"]),
            ] {
                press(pressed, &mut native);
                let copied = native.read_from_clipboard().and_then(|item| item.text());
                assert_eq!(copied.as_deref(), Some(text));
                assert_eq!(words(&mut native), says);
                native.executor().advance_clock(DONE_STANDS);
                words(&mut native);
                native.executor().advance_clock(FADE.duration * 2);
                assert_eq!(words(&mut native), ["Copy", "Copy instructions"]);
            }
        }
    }

    /// WCAG 2.2's contrast ratio of two opaque colors.
    fn contrast(one: Hsla, other: Hsla) -> f32 {
        let luminance = |color: Hsla| {
            let Rgba { r, g, b, .. } = color.to_rgb();
            let linear = |v: f32| match v <= 0.04045 {
                true => v / 12.92,
                false => ((v + 0.055) / 1.055).powf(2.4),
            };
            0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
        };
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    /// Each pair, in every preset's light theme and dark, reads at `floor`:1.
    fn reach(floor: f32, pairs: fn(&Ink) -> Vec<(&'static str, Hsla, Hsla)>) {
        use design::look::Preset;
        for &preset in Preset::ALL {
            let look = design::Look {
                preset,
                ..design::Look::default()
            };
            for (theme, dark) in [("light", false), ("dark", true)] {
                for (what, fore, back) in pairs(&Ink::of(look, dark)) {
                    let ratio = contrast(fore, back);
                    let name = preset.name();
                    assert!(
                        ratio >= floor,
                        "{what}, {name} {theme}: {ratio:.2}:1, under {floor}:1"
                    );
                }
            }
        }
    }

    /// AX-121: the words the shell draws, on each ground it draws them on.
    #[test]
    fn text_reads_at_four_and_a_half_to_one() {
        reach(4.5, |ink| {
            vec![
                ("text", ink.ink, ink.bg),
                ("text on a chosen row", ink.ink, ink.surface),
                ("muted text", ink.muted, ink.bg),
                ("muted text on a chosen row", ink.muted, ink.surface),
                ("a filled button's words", ink.bg, ink.ink),
                ("an error", ink.danger, ink.bg),
                ("an error row", ink.ink, ink.danger_ground),
                ("a warning row", ink.ink, ink.warning_ground),
                ("an unread notification", ink.figure, ink.bg),
                ("the drawing in characters", ink.figure, ink.surface),
            ]
        });
    }

    /// AX-121: the focus ring over every fill it lands on, and the marks
    /// that say a state.
    #[test]
    fn the_focus_ring_and_state_marks_read_at_three_to_one() {
        reach(3., |ink| {
            let (ring, inverted) = (ink.ring(false), ink.ring(true));
            vec![
                ("the focus ring", ring, ink.bg),
                ("the focus ring on a chosen row", ring, ink.surface),
                ("the focus ring on a filled button", inverted, ink.ink),
                ("the frame of the window with the keys", ink.accent, ink.bg),
                ("a switch on", ink.ink, ink.bg),
                ("the node's dot, in sync", ink.ok, ink.bg),
                ("the node's dot, reconnecting", ink.muted, ink.bg),
                (
                    "the node's dot, disconnected; a failed tab",
                    ink.danger,
                    ink.bg,
                ),
                ("a warning row's edge", ink.warning, ink.bg),
            ]
        });
    }

    #[test]
    fn of_the_two_lines_round_a_views_control_one_is_seen_on_any_ground() {
        reach(9., |ink| vec![("ink beside the page", ink.ink, ink.bg)]);
    }

    /// The ring is the theme's ink, so a view's field and link wear the
    /// colour the shell's buttons do.
    #[gpui_kit::test]
    fn the_ring_is_the_themes_ink(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::component::{Theme, ThemeMode};
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::shell::theme::configure_native_theme(cx);
            for (mode, dark) in [(ThemeMode::Light, false), (ThemeMode::Dark, true)] {
                Theme::change(mode, None, cx);
                let look = ducktape_host::theme::chosen(cx);
                assert_eq!(crate::a11y::ink(cx), Ink::of(look, dark).ink);
            }
        });
    }

    /// What a keyboard-focused shell button (`ink::button`'s own)
    /// shows, and a mouse-moved one does not: a 2px ink ring and border on
    /// the outline button, the page's colour on the ink-filled Primary, and
    /// nothing once the last input was the mouse.
    #[gpui_kit::test]
    fn a_keyboard_focused_button_wears_an_ink_ring_that_inverts_on_ink(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use super::{Kind, Press, button};
        use gpui_kit::{
            BoxShadow, Context, Div, FocusHandle, InteractiveElement as _, IntoElement, Modifiers,
            Render, Stateful, Styled as _, VisualTestContext, Window, div, point, px, size,
        };
        use std::{cell::RefCell, rc::Rc};
        type Seen = Rc<RefCell<Vec<(Vec<BoxShadow>, Option<Hsla>)>>>;
        struct Buttons(Ink, [FocusHandle; 2], Seen);
        impl Render for Buttons {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let ink = self.0;
                let (focus, seen) = (self.1.clone(), self.2.clone());
                gpui_kit::canvas(
                    move |_, window, cx| {
                        let mut both = Vec::new();
                        for (nth, kind) in [Kind::Secondary, Kind::Primary].into_iter().enumerate()
                        {
                            let mut button =
                                button(nth, Words::as_is("Go"), kind, |_| {}, Press::Ready, &ink);
                            let button = button
                                .downcast_mut::<Stateful<Div>>()
                                .expect("a shell button is a Stateful<Div>");
                            // the handle a frame would give it
                            let mut button = std::mem::replace(button, div().id("taken"))
                                .track_focus(&focus[nth]);
                            let style =
                                button.interactivity().compute_style(None, None, window, cx);
                            both.push((style.box_shadow, style.border_color));
                        }
                        *seen.borrow_mut() = both;
                    },
                    |_, _, _, _| {},
                )
                .size_full()
            }
        }
        cx.update(gpui_kit::init);
        for dark in [false, true] {
            let ink = Ink::of(design::Look::default(), dark);
            let seen = Seen::default();
            let focus = cx.update(|cx| [cx.focus_handle(), cx.focus_handle()]);
            let window = cx.open_window(size(px(200.), px(200.)), {
                let (focus, seen) = (focus.clone(), seen.clone());
                move |_, _| Buttons(ink, focus, seen)
            });
            let mut native = VisualTestContext::from_window(window.into(), cx);
            let shown = |native: &mut VisualTestContext| {
                native.update(ducktape_host::render::draw_frame);
                seen.borrow().clone()
            };
            // both are drawn with an ink border
            let bare = (vec![], Some(ink.ink));
            assert_eq!(shown(&mut native), vec![bare.clone(), bare.clone()]);
            let ring = |color| {
                let ring = BoxShadow {
                    color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: true,
                };
                (vec![ring], Some(color))
            };
            // Tab lands on the outline button: ink
            native.update(|window, cx| focus[0].focus(window, cx));
            native.simulate_keystrokes("shift");
            assert_eq!(shown(&mut native), vec![ring(ink.ink), bare.clone()]);
            // and on the ink-filled one: the page's colour, over its border too
            native.update(|window, cx| focus[1].focus(window, cx));
            assert_eq!(shown(&mut native), vec![bare.clone(), ring(ink.bg)]);
            // a click moves the mouse: the focus stays, the ring goes
            native.simulate_click(point(px(5.), px(5.)), Modifiers::default());
            assert_eq!(shown(&mut native), vec![bare.clone(), bare]);
        }
    }

    /// AX-121's control boundary: a text field's border, on the page and
    /// on a chosen row.
    #[test]
    fn a_field_border_reads_at_three_to_one() {
        reach(3., |ink| {
            vec![
                ("a field's border", ink.field, ink.bg),
                ("a field's border on a chosen row", ink.field, ink.surface),
            ]
        });
    }
}
