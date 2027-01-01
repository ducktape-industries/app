//! A row of the phone's pages, and what a screen reader hears of it: its title is its name, and what
//! it shows under and beside the title is its description, so no row shows what it does not say. A
//! row that only says something is one label, its title and the rest in the order they are read.

use super::Root;
use super::look::{self, Labelled as _, Palette};
use ducktape_host::a11y::{self, Control as _, Patch};
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::runtime::intern;
use ducktape_host::runtime::menus::ProgramRow;
use gpui_kit::accesskit::{HasPopup, Live};
use gpui_kit::{
    Context, Div, FocusHandle, FontWeight, Hsla, InteractiveElement as _, ParentElement as _, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Svg, div, px, svg,
};

/// How wide the column of a row's icon is.
pub const LEAD: f32 = 24.;

pub struct Row {
    id: &'static str,
    lead: Div,
    title: Words,
    weight: FontWeight,
    ink: Hsla,
    under: Vec<Line>,
    badge: Option<Words>,
    palette: Palette,
}

/// A line of words under a row's title.
pub struct Line {
    words: Words,
    ink: Hsla,
    selector: Option<String>,
    alert: bool,
}

impl Root {
    pub(super) fn open_row(
        &mut self,
        program: &'static str,
        route: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let placed = self.shared.rail.read(cx).placed();
        if placed.opens_as_card(program, route) {
            return self.open_card(program, route.map(str::to_owned), cx);
        }
        match route {
            Some(route) => self.open_at(program, route, cx),
            None => _ = self.open(program, cx),
        }
    }
}

/// A row a program of the network puts in the app's own places, which opens its page.
pub fn of_a_program(its: &ProgramRow, palette: Palette, cx: &Context<Root>) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let (program, route) = (its.program, its.row.route.clone());
    let id = intern(&format!("program/{}", its.id()));
    let about = its.row.about.as_ref().map(|about| about.said(t));
    Row::new(id, intern(&its.row.icon), its.row.name.said(t), palette)
        .under(about)
        .opens()
        .on_press(cx.listener(move |root, _, _, cx| root.open_row(program, route.as_deref(), cx)))
}

impl Line {
    pub fn new(words: Words, ink: Hsla) -> Self {
        Self {
            words,
            ink,
            selector: None,
            alert: false,
        }
    }

    /// Where a test finds it.
    pub fn at(self, selector: String) -> Self {
        Self {
            selector: Some(selector),
            ..self
        }
    }

    /// What went wrong, announced as it comes.
    pub fn alert(self) -> Self {
        Self {
            alert: true,
            ..self
        }
    }

    fn drawn(self, id: &'static str, palette: Palette) -> Div {
        let words = self.words.clone();
        let line = palette.text(look::SECONDARY, FontWeight::NORMAL, self.ink);
        let line = match self.selector {
            Some(selector) => line.debug_selector(move || selector.clone()),
            None => line,
        };
        match self.alert {
            true => {
                let alert = div().id(SharedString::from(format!("{id}/alert")));
                line.child(
                    a11y::live(alert, Role::Alert, Live::Assertive, words.clone()).child(words),
                )
            }
            false => line.child(words),
        }
    }
}

impl Row {
    pub fn new(id: &'static str, icon: &'static str, title: Words, palette: Palette) -> Self {
        Self::led(id, lead(icon, LEAD, palette.muted()), title, palette)
    }

    /// A row with `lead` before its title.
    pub fn led(id: &'static str, lead: Div, title: Words, palette: Palette) -> Self {
        Self {
            id,
            lead,
            title,
            weight: FontWeight::NORMAL,
            ink: palette.foreground(),
            under: Vec::new(),
            badge: None,
            palette,
        }
    }

    pub fn title_in(self, weight: FontWeight, ink: Hsla) -> Self {
        Self {
            weight,
            ink,
            ..self
        }
    }

    pub fn under(self, words: impl Into<Option<Words>>) -> Self {
        let ink = self.palette.muted();
        self.lines(words.into().map(|words| Line::new(words, ink)))
    }

    pub fn lines(mut self, lines: impl IntoIterator<Item = Line>) -> Self {
        self.under.extend(lines);
        self
    }

    pub fn badge(self, badge: impl Into<Option<Words>>) -> Self {
        Self {
            badge: badge.into(),
            ..self
        }
    }

    fn beside_the_title(&self) -> Vec<Words> {
        let under = self.under.iter().map(|line| line.words.clone());
        under.chain(self.badge.clone()).collect()
    }

    fn whole(&self) -> Words {
        let title = std::iter::once(self.title.clone());
        Words::joined(title.chain(self.beside_the_title()), ". ")
    }

    /// The row as words alone.
    pub fn words(self) -> Stateful<Div> {
        let whole = self.whole();
        self.drawn().label(whole)
    }

    /// The row as words that change by themselves, announced as they do.
    pub fn status(self) -> Stateful<Div> {
        let whole = self.whole();
        a11y::live(self.drawn(), Role::Status, Live::Polite, whole)
    }

    pub fn button(self) -> Stateful<Div> {
        self.pressed(Role::Button)
    }

    /// A button that opens a page.
    pub fn opens(self) -> Stateful<Div> {
        let chevron = chevron(self.palette);
        self.button().child(chevron)
    }

    /// A button that opens a menu.
    pub fn menu(self) -> Stateful<Div> {
        let more = at_the_end("icons/ellipsis.svg", self.palette);
        let button = self.button().child(more);
        Patch::default().has_popup(HasPopup::Menu).on(button)
    }

    /// A button that copies what the row shows ([`super::Root::copy`]).
    pub fn copies(self, t: Tongue) -> Stateful<Div> {
        let title = &self.title;
        let name = say!(t, copy_title, title);
        let copy = at_the_end("icons/copy.svg", self.palette);
        self.named(Role::Button, name).child(copy)
    }

    pub fn switch(self, on: bool) -> Stateful<Div> {
        let toggle = toggle(on, self.palette);
        self.pressed(Role::Switch)
            .aria_toggled(on.into())
            .child(toggle)
    }

    /// One of several that stand below each other, which does what it says as it is pressed, marked where it is the one
    /// that is on.
    pub fn one_of(self, is_on: bool) -> Stateful<Div> {
        let (row, ring) = self.marked(Role::Button, is_on);
        a11y::keyboard(row, ring)
    }

    /// One of an [`a11y::roving`] group's, picked by its arrows: `stop` is the group's where the keys are on this one.
    pub fn choice(self, is_on: bool, stop: Option<&FocusHandle>) -> Stateful<Div> {
        let (row, ring) = self.marked(Role::RadioButton, is_on);
        a11y::roving_item(row, stop, ring)
    }

    fn marked(self, role: Role, is_on: bool) -> (Stateful<Div>, Hsla) {
        let ring = self.palette.foreground();
        let mark = at_the_end("icons/check.svg", self.palette).text_color(ring);
        let title = self.title.clone();
        let row = self.said_as(role, title).aria_toggled(is_on.into());
        (row.children(is_on.then_some(mark)), ring)
    }

    fn pressed(self, role: Role) -> Stateful<Div> {
        let title = self.title.clone();
        self.named(role, title)
    }

    fn named(self, role: Role, name: Words) -> Stateful<Div> {
        let ring = self.palette.foreground();
        a11y::keyboard(self.said_as(role, name), ring)
    }

    fn said_as(self, role: Role, name: Words) -> Stateful<Div> {
        let beside = self.beside_the_title();
        let row = self.drawn().control(role, name);
        let row = match beside.is_empty() {
            true => row,
            false => row.aria_description(SharedString::from(Words::joined(beside, ". "))),
        };
        row.active(|style| style.opacity(look::PRESSED))
    }

    fn drawn(self) -> Stateful<Div> {
        let (id, palette) = (self.id, self.palette);
        let (tall, stacked) = (!self.under.is_empty(), palette.stacked());
        let badge = self.badge.map(|badge| self::badge(badge, palette));
        let (badge_under, badge_beside) = match stacked {
            true => (badge.map(|badge| div().flex().child(badge)), None),
            false => (None, badge),
        };
        let title = palette
            .line(look::BODY, self.weight, self.ink)
            .child(self.title);
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .debug_selector(move || format!("{id}/title"))
            .child(title)
            .children(self.under.into_iter().map(|line| line.drawn(id, palette)))
            .children(badge_under);
        let row = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .min_h(px(if tall { look::ROW_TALL } else { look::ROW }))
            .flex()
            .items_center()
            .gap(px(look::gap::LG))
            .py(px(look::gap::XS))
            .px(px(look::GUTTER))
            .border_b_1()
            .border_color(palette.border())
            .children((!stacked).then_some(self.lead))
            .child(words)
            .children(badge_beside);
        ducktape_host::render::detent(row)
    }
}

/// `icon` in the middle of a column `width` wide, so the titles of rows with one width start together.
pub fn lead(icon: &'static str, width: f32, ink: Hsla) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .flex()
        .justify_center()
        .child(
            svg()
                .path(icon)
                .size(px(look::ICON_ROW))
                .flex_none()
                .text_color(ink),
        )
}

/// The words of a badge, drawn; what it stands by says them.
pub fn badge(label: Words, palette: Palette) -> Div {
    div()
        .min_h(px(look::BADGE))
        .flex_none()
        .px(px(look::gap::XS))
        .flex()
        .items_center()
        .bg(palette.success_soft())
        .child(
            palette
                .text(look::SECONDARY, FontWeight::MEDIUM, palette.success())
                .child(label),
        )
}

fn at_the_end(icon: &'static str, palette: Palette) -> Svg {
    svg()
        .path(icon)
        .size(px(look::ICON_ROW))
        .flex_none()
        .text_color(palette.muted())
}

fn chevron(palette: Palette) -> Svg {
    svg()
        .path("icons/chevron-right.svg")
        .size(px(look::ICON_ROW))
        .flex_none()
        .text_color(palette.faint())
}

pub fn toggle(on: bool, palette: Palette) -> Div {
    let ground = match on {
        true => palette.primary(),
        false => palette.faint(),
    };
    div()
        .relative()
        .w(px(40.))
        .h(px(24.))
        .flex_none()
        .rounded(px(12.))
        .bg(ground)
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(if on { 19. } else { 3. }))
                .size(px(18.))
                .rounded(px(9.))
                .bg(palette.background()),
        )
}
