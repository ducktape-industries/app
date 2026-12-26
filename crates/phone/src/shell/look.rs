//! The Expo build's look, for the chrome the host draws on a phone: its type
//! roles, fixed sizes and palette (mobile `src/design/theme.ts`,
//! `src/design/tokens.gen.ts`, dev 6f23151; the palette is the `design`
//! crate's, which the Expo tokens are generated from). Screens the Expo app
//! has are ported to these numbers exactly; screens it lacks (Home, Open,
//! a program's title row) are drawn with them (design `fidelity/TARGET.md`).

use ducktape_host::a11y::Control as _;
use ducktape_host::fonts::FAMILY_UI;
use ducktape_host::haptics::Pressed as _;
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::{
    App, ClickEvent, Div, ElementId, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Rgba, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, Window, canvas, div, px, svg,
};
use view_wire::manifest::Tint;

/// A text role: size and line height in points (theme.ts `type`).
#[derive(Clone, Copy)]
pub struct Role {
    size: f32,
    line: f32,
}

impl Role {
    /// Its size in points.
    pub fn size(self) -> f32 {
        self.size
    }

    /// The height of one of its lines in points.
    pub fn line(self) -> f32 {
        self.line
    }
}

/// body 15 / 21
pub const BODY: Role = Role {
    size: 15.,
    line: 21.,
};
/// secondary 13 / 18
pub const SECONDARY: Role = Role {
    size: 13.,
    line: 18.,
};
/// small 14 / 19: a notice's words
pub const SMALL: Role = Role {
    size: 14.,
    line: 19.,
};
/// caption 12 / 16
pub const CAPTION: Role = Role {
    size: 12.,
    line: 16.,
};
/// tiny 11 / 14: tab labels
pub const TINY: Role = Role {
    size: 11.,
    line: 14.,
};
/// a detail head's name, 20 / 24
pub const HEADING: Role = Role {
    size: 20.,
    line: 24.,
};
/// a module root's header, 22 / 27
pub const BIG_TITLE: Role = Role {
    size: 22.,
    line: 27.,
};
/// a header's title, 17 / 21
pub const TITLE: Role = Role {
    size: 17.,
    line: 21.,
};
/// eyebrow 11 / 14, mono, upper case: the code box's label
pub const EYEBROW: Role = Role {
    size: 11.,
    line: 14.,
};
/// the join code, 36 / 44, mono
pub const DISPLAY: Role = Role {
    size: 36.,
    line: 44.,
};

/// The header (theme.ts `size.header`).
pub const HEADER: f32 = 56.;
/// A press target's side (`size.hit`).
pub const HIT: f32 = 44.;
/// A field, a button (`size.control`).
pub const CONTROL: f32 = 44.;
/// A small button (`size.small`).
pub const SMALL_BUTTON: f32 = 36.;
/// A row (`size.row`).
pub const ROW: f32 = 48.;
/// A row with a caption (`size.rowTall`).
pub const ROW_TALL: f32 = 56.;
/// A badge's height (`size.badge`).
pub const BADGE: f32 = 20.;
/// A row's lead icon (`size.icon.row`).
pub const ICON_ROW: f32 = 18.;
/// The tab bar, over the bottom inset (`size.tabBar`).
pub const TAB_BAR: f32 = 56.;
/// The side inset of a screen and of a sheet (`size.gutter` = spacing `block`).
pub const GUTTER: f32 = 16.;
/// The icon in a 44 hit (`size.icon.hit`).
pub const ICON_HIT: f32 = 22.;
/// A sheet row (`size.sheetRow`).
pub const SHEET_ROW: f32 = 52.;
/// The icon in a sheet row (`size.icon.sheet`).
pub const ICON_SHEET: f32 = 20.;
/// A pressable while it is held (Expo `platform.pressed`, the boards'
/// `.press`): dimmed to this opacity.
pub const PRESSED: f32 = 0.6;
/// A tile's glyph while its program is on its way: dimmed to this opacity
/// (inside its ring while a loader prepares it).
pub const PREPARING: f32 = 0.4;

/// The design crate's spacing ladder (`spacing`).
pub mod gap {
    /// `xxs`
    pub const XXS: f32 = 4.;
    /// `xs`
    pub const XS: f32 = 6.;
    /// `sm`
    pub const SM: f32 = 8.;
    /// `md`
    pub const MD: f32 = 10.;
    /// `lg`
    pub const LG: f32 = 12.;
    /// `block`
    pub const BLOCK: f32 = 16.;
    /// `xl`
    pub const XL: f32 = 24.;
}

/// Words that stand on a page by themselves, as a screen reader meets them: a string drawn in an
/// element says nothing. Words inside a named control are the control's to say instead.
pub trait Spoken: Sized {
    /// `words` drawn in this, read as one label under the id `id`: none where there are none.
    fn says(self, id: impl Into<ElementId>, words: Words) -> Self;

    /// `words` drawn in this as the heading of a page (`level` 1, one a page) or of a part of it (2).
    fn heads(self, id: impl Into<ElementId>, level: usize, words: Words) -> Stateful<Div>;
}

impl Spoken for Div {
    fn says(self, id: impl Into<ElementId>, words: Words) -> Self {
        match words.is_empty() {
            true => self.child(words),
            false => self.child(ducktape_host::a11y::words(id, words)),
        }
    }

    fn heads(self, id: impl Into<ElementId>, level: usize, words: Words) -> Stateful<Div> {
        ducktape_host::a11y::heading(self.id(id), level, words)
    }
}

/// `drawn`, whatever it draws, read as the one label `words`.
pub trait Labelled {
    fn label(self, words: Words) -> Self;
}

impl Labelled for Stateful<Div> {
    fn label(self, words: Words) -> Self {
        ducktape_host::a11y::read_as(self, words)
    }
}

/// A code as it is spelt: each letter by itself, a pause where the code has a space.
pub fn spelled(code: &str) -> SharedString {
    let spelt = |part: &str| {
        let letters: Vec<String> = part.chars().map(String::from).collect();
        letters.join(" ")
    };
    let parts: Vec<String> = code.split_whitespace().map(spelt).collect();
    parts.join(", ").into()
}

/// `row`, its two things at its ends, one under another once the letters are large: words beside
/// words push them past the window's edge.
pub fn apart<E: Styled>(row: E, palette: Palette) -> E {
    let row = row.flex().gap(px(gap::SM));
    match palette.stacked() {
        true => row.flex_col(),
        false => row.items_center().justify_between(),
    }
}

/// The Expo `Header` of a page that is not a root (kit `Header.tsx`): 56
/// tall, the back hit `id` at the left, then what the page adds (its
/// title block, its right hits), on the background, a hairline under.
pub fn header(
    id: &'static str,
    back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    palette: Palette,
    t: Tongue,
) -> Div {
    bar(palette).child(hit(
        id,
        t.says("Back", "뒤로"),
        "icons/arrow-left.svg",
        back,
        palette,
    ))
}

/// A title row, empty: [`header`]'s, and the one over a view that has none.
pub fn bar(palette: Palette) -> Div {
    div()
        .h(px(HEADER))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(gap::XXS))
        .px(px(gap::SM))
        .border_b_1()
        .border_color(palette.border())
        .bg(palette.background())
}

/// The part of a page called `name` that scrolls: by a finger, and by the keys from any stop in it,
/// or from itself where it holds none.
pub fn scrolls(id: &'static str, name: Words, palette: Palette) -> Stateful<Div> {
    let page = div().id(id).min_h_0().overflow_y_scroll();
    ducktape_host::a11y::scrolls(page, gpui_kit::Role::Group, name, palette.foreground())
}

pub fn brings_the_typed_field_into_sight(page: &ScrollHandle) -> impl IntoElement + use<> {
    let page = page.clone();
    let after_the_page = canvas(
        move |_, window, cx| {
            let Some(asked) = window.take_autoscroll() else {
                return;
            };
            let (page, view) = (page.clone(), window.current_view());
            cx.defer(move |cx| {
                let seen = page.bounds();
                let over_the_top = (seen.top() - asked.top()).max(px(0.));
                let under_the_bottom = (asked.bottom() - seen.bottom()).max(px(0.));
                let mut offset = page.offset();
                offset.y += match over_the_top > px(0.) {
                    true => over_the_top,
                    false => -under_the_bottom,
                };
                page.set_offset(offset);
                cx.notify(view);
            });
        },
        |_, _, _, _| {},
    );
    after_the_page.absolute().size_0()
}

pub fn asks_for_the_whole_of_its_box() -> impl IntoElement {
    let after_the_field = canvas(
        |bounds, window, _| {
            if window.take_autoscroll().is_some() {
                window.request_autoscroll(bounds.dilate(px(gap::XS)));
            }
        },
        |_, _, _, _| {},
    );
    after_the_field.absolute().inset_0()
}

/// A control in a title row: its icon in the 44 a finger takes.
pub fn hit(
    id: &'static str,
    name: Words,
    icon: &'static str,
    press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    palette: Palette,
) -> Stateful<Div> {
    let hit = div()
        .id(id)
        .control(gpui_kit::Role::Button, name)
        .debug_selector(move || id.to_owned())
        .size(px(HIT))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .active(|style| style.opacity(PRESSED))
        .child(
            svg()
                .path(icon)
                .size(px(ICON_HIT))
                .text_color(palette.foreground()),
        )
        .on_press(press);
    ducktape_host::a11y::keyboard(hit, palette.foreground())
}

/// The palette of the kit theme's mode: the appearance the Account tab chose,
/// or under System the system's (`shell::sync_appearance` sets the theme,
/// which the views and the host's own chrome read too), and the text size
/// chosen there, which the views take too.
pub fn palette(cx: &App) -> Palette {
    Palette {
        colours: ducktape_host::theme::palette(cx),
        dark: gpui_kit::component::Theme::global(cx).is_dark(),
        letters: Letters::chosen(cx),
    }
}

/// How large the shell's words are drawn: the text size chosen, as a multiple of the default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letters {
    by: f32,
    /// Whether they stand where nothing grows for them: a header, a mark.
    held: bool,
}

/// The least a word shrinks to, in points: the least iOS's text styles go to.
const LEAST: f32 = 11.;
/// The most words grow in a header: its two lines, 27 and 16, are 56 there.
const IN_A_BAR: f32 = 1.3;

impl Letters {
    #[cfg(not(target_arch = "wasm32"))]
    const DEFAULT: Self = Self {
        by: 1.,
        held: false,
    };

    pub fn chosen(cx: &App) -> Self {
        Self {
            by: ducktape_host::session::text_scale(None, cx).unwrap_or(1.),
            held: false,
        }
    }

    pub fn by(self) -> f32 {
        self.by
    }

    /// `role`'s size and the height of its lines.
    pub fn of(self, role: Role) -> [Pixels; 2] {
        let by = self.by.max(LEAST / role.size);
        [px(role.size * by), px(role.line * by)]
    }
}

/// One appearance: its colours as gpui takes them, and the letters its words are drawn in.
#[derive(Clone, Copy)]
pub struct Palette {
    colours: design::Palette,
    dark: bool,
    letters: Letters,
}

impl Palette {
    #[cfg(not(target_arch = "wasm32"))]
    const DARK: Self = Self {
        colours: design::DARK,
        dark: true,
        letters: Letters::DEFAULT,
    };

    /// The dark appearance, whatever is chosen: what stands over the camera's picture.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn over_a_picture(cx: &App) -> Self {
        Self {
            letters: Letters::chosen(cx),
            ..Self::DARK
        }
    }

    /// Words in `role`, `weight`, `ink`, in the app's face and at the text size chosen.
    pub fn text(self, role: Role, weight: FontWeight, ink: Hsla) -> Div {
        let [size, line] = self.letters.of(role);
        div()
            .font_family(FAMILY_UI)
            .text_size(size)
            .line_height(line)
            .font_weight(weight)
            .text_color(ink)
    }

    /// [`Self::text`] for a name in a place one line high. Larger letters go on to a line under it
    /// instead of being cut, except where nothing grows for them.
    pub fn line(self, role: Role, weight: FontWeight, ink: Hsla) -> Div {
        let line = self.text(role, weight, ink);
        match self.larger() {
            true => line,
            false => line.truncate(),
        }
    }

    pub fn letters(self) -> Letters {
        self.letters
    }

    /// Whether the words are larger than the default, where the place they are in grows for them.
    pub fn larger(self) -> bool {
        !self.letters.held && self.letters.by > 1.
    }

    /// Whether they are so large that what stands side by side stands one under another, and an
    /// icon gives its room to the words.
    pub fn stacked(self) -> bool {
        !self.letters.held && ducktape_host::session::stacked(self.letters.by)
    }

    /// In a header, whose height is one at every text size.
    pub fn in_a_bar(self) -> Self {
        self.held_to(IN_A_BAR)
    }

    /// In a mark or a tab, whose words are one size.
    pub fn in_a_mark(self) -> Self {
        self.held_to(1.)
    }

    fn held_to(self, most: f32) -> Self {
        let letters = Letters {
            by: self.letters.by.min(most),
            held: true,
        };
        Self { letters, ..self }
    }

    /// Whether it is the dark appearance's.
    #[cfg(test)]
    pub fn dark(self) -> bool {
        self.dark
    }

    /// A program's tile in the tint its view's manifest names (SPEC §7.7): its ground and its
    /// glyph's ink, as the design crate gives them to this shell and to every view.
    pub fn tint(self, tint: Tint) -> (Hsla, Hsla) {
        let [ground, ink] = design::tile(tint.as_str(), self.dark, &self.colours)
            .map(|[r, g, b, a]| Rgba { r, g, b, a }.into());
        (ground, ink)
    }

    /// The colour and the width of a field's edge, which nothing but the edge shows while it is empty.
    pub fn field_edge(self, refused: bool, focused: bool) -> (Hsla, f32) {
        match (refused, focused) {
            (true, _) => (self.danger(), 2.),
            (false, true) => (self.foreground(), 2.),
            (false, false) => (self.faint(), 1.),
        }
    }

    /// The scrim under a sheet (theme.ts: black at 0.4, 0.55 in the dark).
    pub fn scrim(self) -> Hsla {
        let alpha = if self.dark { 0.55 } else { 0.4 };
        Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: alpha,
        }
        .into()
    }
}

macro_rules! colours {
    ($($name:ident),*) => {
        impl Palette {
            $(
                #[doc = concat!("`", stringify!($name), "`")]
                pub fn $name(self) -> Hsla {
                    let [r, g, b, a] = self.colours.$name;
                    Rgba { r, g, b, a }.into()
                }
            )*
        }
    };
}

colours!(
    background,
    sidebar,
    accent_soft,
    surface_raised,
    border,
    border_strong,
    foreground,
    muted,
    faint,
    accent,
    primary,
    primary_foreground,
    success,
    success_soft,
    danger,
    danger_soft,
    agent_soft
);

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::rgb;

    #[test]
    fn a_code_is_spelt_a_letter_at_a_time() {
        assert_eq!(spelled("BEAD 09C2"), "B E A D, 0 9 C 2");
    }

    const LIGHT: Palette = Palette {
        colours: design::LIGHT,
        dark: false,
        letters: Letters::DEFAULT,
    };
    const DARK: Palette = Palette::DARK;

    #[test]
    fn a_header_holds_its_two_lines_at_every_text_size() {
        let largest = Palette {
            letters: Letters {
                by: 53. / 17.,
                held: false,
            },
            ..LIGHT
        };
        let [_, title] = largest.in_a_bar().letters().of(BIG_TITLE);
        let [_, caption] = largest.in_a_bar().letters().of(CAPTION);
        assert!(title + caption <= px(HEADER), "{title:?} and {caption:?}");
        assert!(largest.stacked());
        assert!(!largest.in_a_bar().larger());
    }

    #[test]
    fn a_smaller_text_size_leaves_every_word_eleven_points() {
        let smallest = Letters {
            by: 14. / 17.,
            held: false,
        };
        for role in [BODY, SECONDARY, CAPTION, TINY] {
            assert!(smallest.of(role)[0] >= px(LEAST));
        }
        assert_eq!(smallest.of(TINY), Letters::DEFAULT.of(TINY));
    }

    #[test]
    fn a_tint_is_its_pair_and_none_is_the_neutral_tile() {
        assert_eq!(
            LIGHT.tint(Tint::Blue),
            (rgb(0xD8EDFF).into(), rgb(0x1762B6).into())
        );
        assert_eq!(
            DARK.tint(Tint::Blue),
            (rgb(0x182E4B).into(), rgb(0x99CEFF).into())
        );
        assert_eq!(
            DARK.tint(Tint::Green),
            (DARK.success_soft(), DARK.success())
        );
        for palette in [LIGHT, DARK] {
            assert_eq!(
                palette.tint(Tint::None),
                (palette.surface_raised(), palette.foreground())
            );
        }
    }

    fn contrast(one: Hsla, other: Hsla) -> f32 {
        let [one, other] = [one, other].map(|colour| {
            let Rgba { r, g, b, a } = colour.to_rgb();
            [r, g, b, a]
        });
        design::look::contrast_of(one, other)
    }

    #[test]
    fn every_glyph_reads_on_its_ground() {
        for palette in [LIGHT, DARK] {
            for tint in Tint::ALL {
                let (ground, ink) = palette.tint(tint);
                let ratio = contrast(ground, ink);
                assert!(ratio >= 3., "{tint:?} dark={}: {ratio:.2}", palette.dark);
            }
        }
    }

    #[test]
    fn a_field_and_a_switch_that_is_off_are_seen_on_the_page() {
        use crate::shell::row::toggle;
        for palette in [LIGHT, DARK] {
            let (edge, _) = palette.field_edge(false, false);
            let off = toggle(false, palette).style().background.clone();
            assert_eq!(off, Some(edge.into()));
            let ratio = contrast(edge, palette.background());
            assert!(ratio >= 3., "dark={}: {ratio:.2}", palette.dark);
        }
    }
}
