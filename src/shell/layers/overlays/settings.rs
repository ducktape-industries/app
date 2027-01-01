//! Settings, in a window of its own: the app's own pages, one flat list. What
//! is the account's on a network is the account menu's (`chrome/menus.rs`).

use super::super::super::ink::{self, BODY, Ink, SECONDARY, TITLE, mono, sans, words};
use super::super::Inset;
use super::super::fields::TextField;
use super::{DIALOG_EDGE, OverlayLayer, dialog_fit, scrim};
use crate::a11y::{Control as _, Named as _};
use crate::shell::entities::{
    DialogShown, DialogStates, Overlay, Overlays, Prefs, SettingsPage, Slice,
};
use ducktape_host::contract;
use ducktape_host::letters::Lettered as _;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::runtime::devices;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Context, Window};
use std::cell::Cell;
use std::rc::Rc;

mod checking;
mod halo;
mod networks;
mod node;
mod shortcuts;
mod spotlight;
mod text_size;
pub(super) use checking::Checking;
pub(super) use shortcuts::Listening;

type Pick = Rc<dyn Fn(&mut App)>;

#[derive(Default)]
pub(super) struct Page {
    scroll: gpui_kit::ScrollHandle,
    rows: Vec<gpui_kit::FocusHandle>,
    held: Rc<Cell<Option<usize>>>,
    strip: gpui_kit::ScrollHandle,
    strip_at: Rc<Cell<Option<(usize, f32)>>>,
}

const WIDE: f32 = 760.;
const NAV: f32 = 180.;
const TALL: f32 = 680.;
const HANG: f32 = 74.;
const STRIP: f32 = 34.;

pub(super) const SIZE: (f32, f32) = (WIDE, TALL - STRIP);

#[derive(Default)]
pub(super) struct Moved {
    by: (f32, f32),
    held: Option<((f32, f32), (f32, f32))>,
}

fn placed(size: (f32, f32), inset: Inset, by: (f32, f32)) -> (f32, f32, (f32, f32)) {
    let (top, tall) = dialog_fit(size.1, inset, TALL, HANG);
    let room = size.0 - inset.left - 2. * DIALOG_EDGE;
    let side = ((room - WIDE.min(room)) / 2.).max(0.);
    let (up, down) = (DIALOG_EDGE - top, tall - TALL.min(tall));
    (top, tall, (by.0.clamp(-side, side), by.1.clamp(up, down)))
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Kept {
    app: crate::shell::entities::Entities,
    prefs: Option<serde_json::Value>,
    asking: std::collections::BTreeSet<(String, String)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Kept {
    pub(crate) fn of(window: &Window, cx: &gpui_kit::App) -> Option<Self> {
        let root = window.root::<gpui_kit::component::Root>().flatten()?;
        let view = root
            .read(cx)
            .view()
            .clone()
            .downcast::<super::super::WindowRoot>();
        let app = view.ok()?.read(cx).app.clone();
        Some(Self {
            prefs: crate::backend::read_prefs().ok(),
            asking: app.notifications.read(cx).center().lock().asking.clone(),
            app,
        })
    }

    pub(crate) fn restore(self, cx: &mut gpui_kit::App) {
        if let Some(prefs) = self.prefs {
            crate::backend::edit_prefs(move |now| *now = prefs.clone());
        }
        self.app.prefs.update(cx, |prefs, cx| prefs.reload(cx));
        self.app.notifications.update(cx, |notifications, cx| {
            notifications.restore_asking(self.asking, cx)
        });
    }
}

/// What a reader may choose: the system's languages, each the app brings and each a network has, and the one chosen though
/// nothing has it any more.
fn languages(states: &DialogStates) -> Vec<(Option<String>, Phrase)> {
    let brought = ducktape_host::locale::BRINGS.iter().rev().map(|tag| {
        let name = say!(Tongue::brought(tag), this_language);
        ((*tag).to_owned(), name.to_string())
    });
    let put = match &states.shown {
        DialogShown::Languages(languages) => languages.as_slice(),
        _ => &[],
    };
    let mut listed: Vec<(String, String)> = brought.chain(put.iter().cloned()).collect();
    if let Some(chosen) = &states.prefs.language
        && listed.iter().all(|(tag, _)| tag != chosen)
    {
        listed.push((chosen.clone(), chosen.clone()));
    }
    let named = listed
        .into_iter()
        .map(|(tag, name)| (Some(tag), Phrase::as_is(name)));
    std::iter::once((None, phrase!(system)))
        .chain(named)
        .collect()
}

impl OverlayLayer {
    pub(super) fn settings(
        &mut self,
        shown: SettingsPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        use gpui_kit::*;
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let t = Tongue::of(cx);
        let lists_devices = (self.states(cx)).is_some_and(|states| states.lists_devices);
        let pages = pages(t, lists_devices);
        let at = pages
            .iter()
            .position(|(_, _, page)| *page == shown)
            .unwrap_or_default();
        let stop = self.stop("settings-nav", cx);
        let inset = self.inset(window, cx);
        let room = self.room(window);
        let wide = match inset.alone {
            true => room.0,
            false => WIDE.min(room.0 - inset.left - 2. * DIALOG_EDGE),
        };
        let narrow = wide < NAV + crate::ui::layout::MIN_WIDTH;
        let mut nav: Vec<AnyElement> = Vec::new();
        for (id, label, page) in pages.iter().cloned() {
            let overlays = self.overlays.clone();
            let on = shown == page;
            nav.push(
                crate::a11y::roving_item(
                    sans(400, BODY)
                        .id(id)
                        .control(Role::Tab, label.clone())
                        .aria_selected(on)
                        .flex_shrink_0()
                        .px(px(14.))
                        .py(px(8.))
                        .cursor_pointer()
                        .text_color(match on {
                            true => ink.ink,
                            false => ink.muted,
                        })
                        .when(on, |row| row.bg(ink.surface))
                        .on_click(move |_, _, cx| Overlays::open_page(&overlays, page, cx))
                        .child(label),
                    on.then_some(&stop),
                    ink.ink,
                )
                .into_any_element(),
            );
        }
        let rows = match shown {
            SettingsPage::Appearance => self.appearance_page(&ink, window, cx),
            SettingsPage::Notifications => self.notifications_page(&ink, cx),
            SettingsPage::Spotlight => self.spotlight_page(&ink, cx),
            SettingsPage::Shortcuts => self.shortcuts_page(&ink, cx),
            SettingsPage::Check => self.check_page(&ink, cx),
            SettingsPage::Networks => self.networks_page(&ink, cx),
            #[cfg(not(target_arch = "wasm32"))]
            SettingsPage::Updates => self.updates_page(&ink, cx),
            #[cfg(target_arch = "wasm32")]
            SettingsPage::Updates => Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            SettingsPage::Sessions => self.sessions_page(&ink, cx),
            SettingsPage::Devices => self.devices_page(&ink, cx),
            SettingsPage::About => self.about_page(&ink, cx),
        };
        let asks = self.asks_to_use(&ink, cx);
        let page = &mut self.settings_rows;
        while page.rows.len() < rows.len() {
            page.rows.push(cx.focus_handle().tab_stop(false));
        }
        let held = {
            let (handles, held) = (page.rows[..rows.len()].to_vec(), page.held.clone());
            let scroll = page.scroll.clone();
            let (strip, strip_at) = (page.strip.clone(), page.strip_at.clone());
            let in_strip = narrow.then_some((at, wide));
            canvas(
                move |_, window, cx| {
                    let now = handles
                        .iter()
                        .position(|row| row.contains_focused(window, cx));
                    if now != held.replace(now)
                        && let Some(row) = now
                    {
                        scroll.scroll_to_item(row);
                    }
                    if in_strip != strip_at.replace(in_strip)
                        && let Some((tab, _)) = in_strip
                    {
                        strip.scroll_to_item(tab);
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_0()
        };
        let rows = rows.into_iter().zip(&page.rows).map(|(row, handle)| {
            row.flex_shrink_0()
                .track_focus(handle)
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        });
        let picked = self.overlays.clone();
        let page_name = pages[at].1.clone();
        let tabs = crate::a11y::roving(
            div()
                .id("settings-nav")
                .debug_selector(|| "settings-nav".into())
                .scroller_named(Role::TabList, say!(t, settings_pages)),
            &stop,
            match narrow {
                true => accesskit::Orientation::Horizontal,
                false => accesskit::Orientation::Vertical,
            },
            [at, pages.len()],
            move |to, _, cx| Overlays::open_page(&picked, pages[to].2, cx),
        )
        .flex_shrink_0()
        .px(px(8.))
        .flex()
        .gap(px(2.))
        .border_color(ink.line)
        .children(nav);
        let tabs = match narrow {
            true => (tabs.w_full().py(px(4.)).border_b_1())
                .overflow_x_scroll()
                .track_scroll(&page.strip),
            false => (tabs.w(px(NAV)).h_full().py(px(12.)).border_r_1()).flex_col(),
        };
        let (sides, ends) = match narrow {
            true => (16., 12.),
            false => (32., 24.),
        };
        let body = div()
            .id("settings-body")
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .when(narrow, |body| body.flex_col())
            .set_in(BODY.pointer())
            .child(held)
            .child(tabs)
            .child(
                crate::a11y::scrolls(
                    div()
                        .id("settings-page")
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .track_scroll(&page.scroll),
                    Role::TabPanel,
                    page_name,
                    ink.ink,
                )
                .px(px(sides))
                .py(px(ends))
                .children(rows),
            )
            .children(asks);
        if self.alone {
            return div()
                .id("settings-window")
                .debug_selector(|| "settings-window".to_owned())
                .track_focus(&self.modal)
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .bg(ink.bg)
                .text_color(ink.ink)
                .child(body)
                .into_any_element();
        }
        let shut = self.overlays.clone();
        let surface = ink.surface;
        let (top, tall, by) = placed(room, inset, self.settings_moved.by);
        let grip = crate::shell::pane_drag::grip(
            cx.entity(),
            self.settings_moved.held.map(|_| CursorStyle::ClosedHand),
            |this, to, window, cx| {
                let Some((from, start)) = this.settings_moved.held else {
                    return;
                };
                let Some(to) = to else {
                    this.settings_moved.held = None;
                    cx.notify();
                    return;
                };
                let by = (start.0 + to.0 - from.0, start.1 + to.1 - from.1);
                let (.., by) = placed(this.room(window), this.inset(window, cx), by);
                if by != this.settings_moved.by {
                    this.settings_moved.by = by;
                    cx.notify();
                }
            },
        );
        let title = div()
            .relative()
            .h(px(STRIP))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(14.))
            .pr(px(6.))
            .border_b_1()
            .border_color(ink.line)
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.prevent_default();
                    let at = (event.position.x.into(), event.position.y.into());
                    let (.., by) = placed(
                        this.room(window),
                        this.inset(window, cx),
                        this.settings_moved.by,
                    );
                    this.settings_moved = Moved {
                        by,
                        held: Some((at, by)),
                    };
                    cx.notify();
                }),
            )
            .child(grip)
            .child(sans(500, BODY).child(say!(t, settings)))
            .child(crate::a11y::keyboard(
                div()
                    .id("settings-close")
                    .control(Role::Button, say!(t, close_settings))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(ink.muted)
                    .hover(move |style| style.bg(surface))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        shut.update(cx, |overlays, cx| {
                            overlays.close(Overlay::Settings(shown), cx)
                        })
                    })
                    .child(
                        gpui_kit::component::Icon::new(gpui_kit::assets::IconName::X).size(px(16.)),
                    ),
                ink.ink,
            ));
        scrim(
            "settings-window",
            Role::Dialog,
            say!(t, settings),
            Overlay::Settings(shown),
            &self.overlays,
            &self.modal,
            inset,
            &ink,
            |card| match inset.alone {
                true => card.size_full().child(body).into_any_element(),
                false => card
                    .mt(px(top))
                    .w(px(WIDE))
                    .h(px(TALL))
                    .max_w_full()
                    .max_h(px(tall))
                    .self_start()
                    .left(px(by.0))
                    .top(px(by.1))
                    .child(title)
                    .child(body)
                    .into_any_element(),
            },
        )
    }

    fn on_prefs(
        &self,
        call: impl Fn(&mut Slice<Prefs>, &mut Context<Slice<Prefs>>) + 'static,
    ) -> Pick {
        let prefs = self.prefs.clone();
        Rc::new(move |cx| prefs.update(cx, |prefs, cx| call(prefs, cx)))
    }

    fn pick_look(&self, look: design::Look) -> Pick {
        self.on_prefs(move |prefs, cx| prefs.set_look(look, cx))
    }

    fn look_rows(
        &mut self,
        look: design::Look,
        drawn: design::Look,
        ink: &Ink,
        cx: &gpui_kit::App,
    ) -> Vec<gpui_kit::Div> {
        use design::look::{Accent, Contrast, Emphasis, Greys, Highlight, Preset};
        use ducktape_host::theme::hsla;
        let dark = gpui_kit::component::Theme::global(cx).is_dark();
        let t = Tongue::of(cx);
        let presets = [
            Preset::Original,
            Preset::Quiet,
            Preset::Paper,
            Preset::Console,
            Preset::Tiles,
        ];
        let preset_choices = presets.map(|preset| {
            (
                preset_name(preset, t),
                look.preset == preset,
                self.pick_look(design::Look { preset, ..look }),
            )
        });
        let preset_swatches = presets.map(|preset| Some(hsla(preset.palette(dark).accent)));
        let colours = self.segmented_with(
            "look/preset",
            say!(t, colours),
            preset_choices.into_iter().zip(preset_swatches).collect(),
            ink,
            cx,
        );
        let accents = [
            (say!(t, default), Accent::Preset),
            (say!(t, ink), Accent::Ink),
            (say!(t, indigo), Accent::Indigo),
            (say!(t, terracotta), Accent::Terracotta),
            (say!(t, green), Accent::Green),
            (say!(t, blue), Accent::Blue),
            (say!(t, purple), Accent::Purple),
        ];
        let preset_accent = look.preset.palette(dark).accent;
        let ink_accent = look.palette(dark).foreground;
        let accent_swatches = accents.each_ref().map(|(_, accent)| {
            let colour = match accent {
                Accent::Preset => preset_accent,
                Accent::Ink => ink_accent,
                _ => accent.color(dark).unwrap_or(preset_accent),
            };
            Some(hsla(colour))
        });
        let accent_choices = accents.map(|(label, accent)| {
            (
                label,
                look.accent == accent,
                self.pick_look(design::Look { accent, ..look }),
            )
        });
        let accent = self.segmented_with(
            "look/accent",
            say!(t, accent),
            accent_choices.into_iter().zip(accent_swatches).collect(),
            ink,
            cx,
        );
        let highlights = [
            (say!(t, blue), Highlight::Blue),
            (say!(t, purple), Highlight::Purple),
            (say!(t, pink), Highlight::Pink),
            (say!(t, cyan), Highlight::Cyan),
        ]
        .map(|(label, highlight)| {
            let choice = (
                label,
                look.highlight == highlight,
                self.pick_look(design::Look { highlight, ..look }),
            );
            (choice, Some(hsla(highlight.color(dark))))
        });
        let highlight = self.segmented_with(
            "look/highlight",
            say!(t, highlight),
            highlights.into(),
            ink,
            cx,
        );
        let greys = [
            (say!(t, warm), Greys::Warm),
            (say!(t, neutral), Greys::Neutral),
            (say!(t, cool), Greys::Cool),
        ]
        .map(|(label, greys)| {
            (
                label,
                look.greys == greys,
                self.pick_look(design::Look { greys, ..look }),
            )
        });
        let greys = self.segmented("look/greys", say!(t, greys), greys, ink, cx);
        let contrast = [
            (say!(t, soft), Contrast::Soft),
            (say!(t, standard), Contrast::Standard),
            (say!(t, crisp), Contrast::Crisp),
        ]
        .map(|(label, contrast)| {
            (
                label,
                look.contrast == contrast,
                self.pick_look(design::Look { contrast, ..look }),
            )
        });
        let contrast = self.segmented("look/contrast", say!(t, contrast), contrast, ink, cx);
        let emphasis = [
            (say!(t, regular), Emphasis::Regular),
            (say!(t, medium), Emphasis::Medium),
        ]
        .map(|(label, emphasis)| {
            (
                label,
                look.emphasis == emphasis,
                self.pick_look(design::Look { emphasis, ..look }),
            )
        });
        let emphasis = self.segmented("look/emphasis", say!(t, emphasis), emphasis, ink, cx);
        let is_original = look == design::Look::default();
        let reset = self.pick_look(design::Look::default());
        let to_original = say!(t, reset_to_original);
        let reset = ink::drawn(
            "look/reset".into(),
            to_original.clone(),
            to_original,
            ink::Kind::Small,
            move |_, _, cx| reset(cx),
            is_original.into(),
            ink,
        );
        vec![
            setting_below(
                say!(t, colours),
                say!(t, colour_scheme_for_every_window),
                colours,
                ink,
            ),
            setting_below(
                say!(t, accent),
                say!(t, colour_of_selected_items_links),
                accent,
                ink,
            ),
            setting_below(
                say!(t, highlight),
                say!(t, colour_of_tags_charts_and),
                highlight,
                ink,
            ),
            setting(
                say!(t, greys),
                say!(t, whether_backgrounds_lines_and_text),
                greys,
                ink,
            ),
            setting(
                say!(t, contrast),
                match drawn.contrast == look.contrast {
                    true => say!(t, how_strongly_faint_text_and),
                    false => say!(t, your_computer_asks_for_more),
                },
                contrast,
                ink,
            ),
            setting(
                say!(t, emphasis),
                say!(t, how_bold_unread_rooms_and),
                emphasis,
                ink,
            ),
            setting(say!(t, reset), say!(t, back_to_original_look), reset, ink),
        ]
    }

    fn kept_setting(&self, said: Phrase, cx: &mut App) {
        self.app.toast.update(cx, |toast, cx| toast.done(said, cx));
    }

    pub(super) fn set_view_memory(&mut self, cx: &mut App) {
        let typed = self.view_memory.state.read(cx).value().to_string();
        match ducktape_host::session::view_bytes_typed(&typed) {
            Ok(bytes) => {
                self.view_memory_refused = None;
                let changed = self.prefs.read(cx).get().view_bytes != bytes;
                if changed {
                    self.prefs
                        .update(cx, |prefs, cx| prefs.set_view_bytes(bytes, cx));
                    let most = ducktape_host::backend::view_bytes();
                    let most = ducktape_host::session::view_mib(most);
                    self.kept_setting(phrase!(program_opened_from_now_on, most), cx);
                }
            }
            Err(refused) => self.view_memory_refused = Some(refused),
        }
    }

    fn view_memory_field(
        &self,
        hint: Words,
        ink: &Ink,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Div {
        use gpui_kit::*;
        let refused = self.view_memory_refused.as_ref();
        let input = self.view_memory.input(
            "view-memory",
            TextField {
                label: say!(Tongue::of(cx), program_memory_mib),
                private: false,
                hint: Some(hint),
                error: refused.map(|refused| refused.said(Tongue::of(cx))),
                step: ink::BODY,
            },
            cx,
        );
        let focused = self.view_memory.focused(window, cx);
        div()
            .w(px(220.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                ink::field_box(input, focused, refused.is_some(), 32., ink)
                    .font_family(super::super::super::theme::FAMILY_MONO),
            )
            .children(refused.map(|refused| {
                ink::alert("view-memory-refused", refused.said(Tongue::of(cx)), ink)
            }))
    }

    fn appearance_page(
        &mut self,
        ink: &Ink,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<gpui_kit::Div> {
        use crate::backend::Appearance;
        let Some(states) = self.states(cx) else {
            return Vec::new();
        };
        let (appearance, layout, motion, haptics, look, drawn_look) = {
            let prefs = &states.prefs;
            (
                prefs.appearance,
                prefs.layout_or_default(),
                prefs.motion,
                prefs.haptics,
                prefs.look,
                prefs.drawn_look(),
            )
        };
        let tune = self.look_rows(look, drawn_look, ink, cx);
        let t = Tongue::of(cx);
        let languages = languages(&states);
        let languages = languages.into_iter().map(|(tag, name)| {
            let is_chosen = states.prefs.language == tag;
            let pick = self.on_prefs(move |prefs, cx| prefs.set_language(tag.clone(), cx));
            (name.said(t), is_chosen, pick)
        });
        let languages: Vec<_> = languages.collect();
        let language = self.segmented("language", say!(t, language), languages, ink, cx);
        let layout_hint = crate::shell::layouts::shows(layout.into(), Tongue::of(cx));
        let theme = self.segmented(
            "theme",
            say!(t, theme),
            [
                (say!(t, light), Appearance::Light),
                (say!(t, dark), Appearance::Dark),
                (say!(t, system), Appearance::System),
            ]
            .map(|(label, mode)| {
                (
                    label,
                    appearance == mode,
                    self.on_prefs(move |prefs, cx| prefs.set_appearance(mode, cx)),
                )
            }),
            ink,
            cx,
        );
        let offered = crate::backend::layouts();
        let layout = (offered.len() > 1).then(|| {
            let picks = offered.iter().map(|&pick| {
                (
                    crate::shell::layouts::name(pick, Tongue::of(cx)),
                    layout == pick,
                    self.on_prefs(move |prefs, cx| prefs.set_layout(pick, cx)),
                )
            });
            let picks: Vec<_> = picks.collect();
            let picker = self.segmented("layout", say!(t, layout), picks, ink, cx);
            setting(say!(t, layout), layout_hint, picker, ink)
        });
        let motion = self.switch(
            "motion",
            say!(t, animations),
            motion,
            self.on_prefs(move |prefs, cx| prefs.set_motion(!motion, cx)),
            ink,
        );
        let mut page = vec![
            gpui_kit::ParentElement::child(
                heading(say!(t, appearance), ink),
                ducktape_host::theme::Keeps,
            ),
            setting(
                say!(t, theme),
                say!(t, light_or_dark_system_follows),
                theme,
                ink,
            ),
        ];
        page.push(setting(
            say!(t, language),
            say!(t, language_of_ducktapes_own_screens),
            language,
            ink,
        ));
        page.push(self.text_size_row(ink, window, cx));
        page.extend(tune);
        page.extend(layout);
        page.extend([setting(
            say!(t, animations),
            match cx.accessibility_preferences().reduce_motion {
                true => say!(t, your_computer_asks_for_less),
                false => say!(t, lets_small_pictures_in_app),
            },
            motion,
            ink,
        )]);
        if ducktape_host::contract::os().feels(view_wire::methods::Haptic::Catch) {
            let turned = ducktape_host::haptics::Haptics {
                on: !haptics.on,
                ..haptics
            };
            page.push(setting(
                say!(t, haptics),
                say!(t, trackpad_clicks_under_your_finger),
                self.switch(
                    "haptics",
                    say!(t, haptics),
                    haptics.on,
                    self.on_prefs(move |prefs, cx| prefs.set_haptics(turned, cx)),
                    ink,
                ),
                ink,
            ));
        }
        let device_most =
            ducktape_host::session::view_mib(ducktape_host::backend::device_view_bytes());
        let tongue = Tongue::of(cx);
        let hint = say!(tongue, most_memory_one_program_may, device_most);
        let field = self.view_memory_field(hint.clone(), ink, window, cx);
        page.push(beside(say!(tongue, program_memory), hint, field, ink));
        page
    }

    fn notifications_page(&mut self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use crate::runtime::notify::{OpensIn, Permission};
        use gpui_kit::*;
        let ink = *ink;
        let Some(DialogStates {
            prefs,
            shown: DialogShown::Notifications(listed),
            ..
        }) = self.states(cx)
        else {
            return Vec::new();
        };
        let t = Tongue::of(cx);
        let opens_apart = cfg!(not(target_arch = "wasm32"));
        let in_a_console = prefs.layout_or_default() != crate::backend::Layout::Headless;
        let settings = prefs.notify;
        let banners = self.switch(
            "notify/banners",
            say!(t, desktop_banners),
            settings.banners,
            self.on_prefs({
                let on = settings.banners;
                move |prefs, cx| prefs.set_notify_banners(!on, cx)
            }),
            &ink,
        );
        let front = self.segmented(
            "notify/front",
            say!(t, while_ducktape_is_in_front),
            [(say!(t, show), true), (say!(t, hide), false)].map(|(label, show)| {
                (
                    label,
                    settings.in_front == show,
                    self.on_prefs(move |prefs, cx| prefs.set_notify_in_front(show, cx)),
                )
            }),
            &ink,
            cx,
        );
        let other_network = (opens_apart & in_a_console).then(|| {
            let name = say!(t, when_you_click_another_networks);
            let control = self.segmented(
                "notify/other-network",
                name.clone(),
                OpensIn::ALL.map(|place| {
                    (
                        place.said(t),
                        settings.other_network == place,
                        self.on_prefs(move |prefs, cx| prefs.set_notify_other_network(place, cx)),
                    )
                }),
                &ink,
                cx,
            );
            setting(name, say!(t, whether_that_network_opens_in), control, &ink)
        });
        let views: Vec<_> = listed
            .into_iter()
            .map(|(row, week, chosen)| {
                let program = row.program;
                let at = crate::runtime::slug(program);
                let name = row.label.said(t);
                let heard = match week {
                    0 => say!(t, none_yet),
                    week => say!(t, heard_this_week, week),
                };
                let hint = match chosen {
                    Some(_) => heard,
                    None => say!(t, heard_and_only_calls_pop_up, heard),
                };
                let control = self.segmented(
                    &format!("notify/view/{at}"),
                    say!(t, name_notifications, name),
                    Permission::ALL.map(|permission| {
                        let (notifications, prefs) =
                            (self.notifications.clone(), self.prefs.clone());
                        let pick: Pick = Rc::new(move |cx| {
                            crate::shell::entities::permission(
                                &notifications,
                                &prefs,
                                program,
                                permission,
                                cx,
                            )
                        });
                        (permission.said(t), chosen == Some(permission), pick)
                    }),
                    &ink,
                    cx,
                );
                parted()
                    .py(px(10.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(labelled(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(12.))
                            .child(sans(500, BODY).child(words(
                                SharedString::from(format!("notify/view/{at}/name")),
                                name,
                            )))
                            .child(sans(400, SECONDARY).text_color(ink.muted).child(words(
                                SharedString::from(format!("notify/view/{at}/week")),
                                hint,
                            ))),
                    ))
                    .child(kept(control))
            })
            .collect();
        let (mut refusals, mut while_closed) = (Vec::new(), Vec::new());
        if let Some(registrar) = push::Registered::of(cx) {
            let registrar = registrar.read(cx);
            for refused in registrar.refused(t) {
                let press = refused.press.map(|(label, press)| {
                    let run = move |_: &mut App| press();
                    ink::button("notify/allow", label, ink::Kind::Small, run, false, &ink)
                });
                refusals.push(beside(
                    refused.title,
                    refused.body,
                    div().children(press),
                    &ink,
                ));
            }
            for said in registrar.said(cx) {
                let network = Words::as_is(said.network);
                while_closed.push(beside(network, said.notices.says(t), div(), &ink));
            }
        }
        let while_closed = (!while_closed.is_empty())
            .then(|| networks::eyebrow(say!(t, while_ducktape_is_closed), &ink))
            .into_iter()
            .chain(while_closed);
        [
            heading(say!(t, notifications), &ink),
            ink::note(
                "notifications-intro",
                say!(t, which_notifications_this_device_shows),
                ink.muted,
            )
            .pb(px(12.))
            .border_b_1()
            .border_color(ink.line),
        ]
        .into_iter()
        .chain(refusals)
        .chain([
            setting(
                say!(t, desktop_banners),
                say!(t, pop_ups_on_your_desktop),
                banners,
                &ink,
            ),
            setting(
                say!(t, while_ducktape_is_in_front),
                say!(t, whether_pop_ups_show_while),
                front,
                &ink,
            ),
        ])
        .chain(other_network)
        .chain(while_closed)
        .chain([networks::eyebrow(say!(t, programs), &ink)])
        .chain(views)
        .collect()
    }

    fn switch(
        &self,
        id: &'static str,
        name: Words,
        on: bool,
        flip: Pick,
        ink: &Ink,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        ink::switch(id, name, on, move |cx| flip(cx), ink)
    }

    fn segmented(
        &mut self,
        id: &str,
        name: Words,
        choices: impl IntoIterator<Item = (Words, bool, Pick)>,
        ink: &Ink,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let choices = choices.into_iter().map(|choice| (choice, None)).collect();
        self.segmented_with(id, name, choices, ink, cx)
    }

    fn segmented_with(
        &mut self,
        id: &str,
        name: Words,
        choices: Vec<((Words, bool, Pick), Option<gpui_kit::Hsla>)>,
        ink: &Ink,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        use gpui_kit::*;
        let line = ink.strong;
        let stop = self.stop(id, cx);
        let chosen = choices
            .iter()
            .position(|((_, on, _), _)| *on)
            .unwrap_or_default();
        let chips = choices.iter().any(|(_, swatch)| swatch.is_some());
        let (choices, swatches): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
        let (choices, picks): (Vec<_>, Vec<_>) = choices
            .into_iter()
            .map(|(label, on, pick)| ((label, on), pick))
            .unzip();
        let picks = Rc::new(picks);
        let arrows = picks.clone();
        crate::a11y::roving(
            div()
                .id(SharedString::from(id.to_owned()))
                .control(Role::RadioGroup, name),
            &stop,
            accesskit::Orientation::Horizontal,
            [chosen, choices.len()],
            move |to, _, cx| arrows[to](cx),
        )
        .flex()
        .when(chips, |group| group.w_full().flex_wrap().gap(px(6.)))
        .when(!chips, |group| {
            group.flex_wrap().border_1().border_color(line)
        })
        .children(choices.into_iter().zip(swatches).enumerate().map(
            |(nth, ((label, on), swatch))| {
                let picks = picks.clone();
                let drawn = sans(if on { 500 } else { 400 }, BODY)
                    .h(px(ink::tall(26.)))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .text_color(match on {
                        true => ink.ink,
                        false => ink.muted,
                    })
                    .when(chips, |cell| cell.border_1().border_color(line))
                    .when(!chips && nth > 0, |cell| {
                        cell.border_l_1().border_color(line)
                    })
                    .when(on, |cell| cell.bg(ink.surface))
                    .when_some(swatch, |cell, colour| {
                        cell.gap(px(6.))
                            .child(div().size(px(10.)).rounded_full().bg(colour))
                    })
                    .child(label.clone());
                crate::a11y::roving_item(
                    ink::reaching(div())
                        .id(SharedString::from(format!("{id}/{nth}")))
                        .control(Role::RadioButton, label)
                        .aria_toggled(on.into())
                        .cursor_pointer()
                        .on_click(move |_, _, cx| picks[nth](cx))
                        .child(drawn),
                    (nth == chosen).then_some(&stop),
                    ink.ink,
                )
            },
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn updates_page(&mut self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use crate::update::{Channel, Updates};
        use gpui_kit::*;
        let t = Tongue::of(cx);
        let mut rows = vec![
            heading(say!(t, updates), ink),
            copied_line(say!(t, version), crate::update::version(), ink),
        ];
        let status = |said: Words, bar: Option<(f32, Words)>, waits: bool| {
            parted()
                .py(px(16.))
                .border_b_1()
                .border_color(ink.line)
                .child(labelled(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(sans(500, BODY).child(words("Status", say!(t, status))))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    sans(400, SECONDARY)
                                        .text_color(ink.muted)
                                        .child(ink::status("Status/value", said)),
                                )
                                .when(waits, |line| {
                                    line.child(ink::spinner("updates/waiting", ink.muted))
                                }),
                        )
                        .when_some(bar, |column, (fraction, said)| {
                            let track = div()
                                .id("Status/bar")
                                .control(Role::ProgressIndicator, say!(t, download))
                                .aria_min_numeric_value(0.)
                                .aria_max_numeric_value(1.)
                                .aria_numeric_value(f64::from(fraction.clamp(0., 1.)))
                                .aria_value(said.to_string());
                            column
                                .child(
                                    track.mt(px(4.)).h(px(4.)).w_full().bg(ink.line).child(
                                        div()
                                            .h_full()
                                            .w(relative(fraction.clamp(0., 1.)))
                                            .bg(ink.ink),
                                    ),
                                )
                                .child(
                                    sans(400, SECONDARY)
                                        .text_color(ink.muted)
                                        .child(words("Status/progress", said)),
                                )
                        }),
                ))
        };
        let Some(DialogShown::Updates(updates)) = self.states(cx).map(|states| states.shown) else {
            return rows;
        };
        let shown = match *updates {
            Updates::Here(shown) => shown,
            Updates::Off => {
                rows.push(status(say!(t, off_this_copy_is_not), None, false));
                return rows;
            }
            Updates::Stopped(said) => {
                rows.push(status(said, None, false));
                return rows;
            }
            Updates::Elsewhere => {
                rows.push(status(
                    say!(t, another_running_ducktape_updates_this),
                    None,
                    false,
                ));
                return rows;
            }
        };
        let channel = self.segmented(
            "updates/channel",
            say!(t, channel),
            Channel::ALL.map(|channel| {
                let label = match channel {
                    Channel::Stable => say!(t, stable),
                    Channel::Development => say!(t, development),
                };
                let pick: Pick = Rc::new(move |_| crate::update::choose(channel));
                (label, shown.channel == channel, pick)
            }),
            ink,
            cx,
        );
        let on = shown.automatic;
        let automatic = self.switch(
            "updates/automatic",
            say!(t, update_automatically),
            on,
            Rc::new(move |_| crate::update::automate(!on)),
            ink,
        );
        let button = |id: &'static str, label: Words| {
            sans(500, BODY)
                .id(id)
                .control(Role::Button, label.clone())
                .px(px(12.))
                .py(px(6.))
                .border_1()
                .border_color(ink.ink)
                .cursor_pointer()
                .child(label)
        };
        let (windows, toast) = (self.app.windows.clone(), self.app.toast.clone());
        let restart = crate::a11y::keyboard(
            button("updates/restart", say!(t, restart_to_update)).on_click(move |_, _, cx| {
                match crate::update::restart() {
                    Ok(()) => windows.update(cx, |windows, cx| windows.quit(cx)),
                    Err(why) => toast.update(cx, |toast, cx| toast.failed(unrestarted(&why), cx)),
                }
            }),
            ink.ink,
        );
        let update_now = crate::a11y::keyboard(
            button("updates/now", say!(t, update_now))
                .on_click(|_, _, _| crate::update::update_now()),
            ink.ink,
        );
        let check = match shown.checking {
            true => crate::a11y::Patch::default()
                .busy()
                .disabled()
                .on(crate::a11y::keyboard(
                    button("updates/check", say!(t, checking))
                        .cursor_default()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(ink::spinner("updates/checking", ink.ink)),
                    ink.ink,
                )),
            false => crate::a11y::keyboard(
                button("updates/check", say!(t, check_now))
                    .on_click(|_, _, _| crate::update::check_now()),
                ink.ink,
            ),
        };
        let said = match shown.checked {
            Some(checked) => Words::as_is(format!("{} · {checked}", shown.status)),
            None => shown.status,
        };
        let bar = shown.progress.as_ref().map(|progress| {
            (
                progress.have as f32 / progress.size.max(1) as f32,
                progress.said.clone(),
            )
        });
        let downloading = bar.is_some();
        rows.push(
            status(said, bar, shown.switching)
                .when(!downloading, |row| row.child(kept(check)))
                .when(shown.restart, |row| row.child(kept(restart)))
                .when(shown.update_now, |row| row.child(kept(update_now))),
        );
        rows.push(setting(
            say!(t, channel),
            say!(t, stable_gets_each_release_development),
            channel,
            ink,
        ));
        rows.push(setting(
            say!(t, update_automatically),
            say!(t, install_new_versions_by_itself),
            automatic,
            ink,
        ));
        if let Some(size) = shown.download_size {
            rows.push(line(say!(t, download_size), Words::as_is(size), ink));
        }
        rows
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn unrestarted(why: &str) -> Phrase {
    phrase!(ducktape_couldnt_restart_itself_why, why)
}

fn preset_name(preset: design::look::Preset, t: Tongue) -> Words {
    use design::look::Preset;
    match preset {
        Preset::Original => say!(t, original),
        Preset::Quiet => say!(t, quiet),
        Preset::Paper => say!(t, paper),
        Preset::Console => say!(t, console),
        Preset::Tiles => say!(t, tiles),
    }
}

fn heading(text: Words, ink: &Ink) -> gpui_kit::Div {
    use gpui_kit::*;
    let id = SharedString::from(text.clone());
    let title = sans(600, TITLE).id(id).text_color(ink.ink).pb(px(8.));
    div().child(crate::a11y::heading(title, 2, text))
}

#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
fn shell_word(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    let plain = text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+".contains(c));
    match plain {
        true => text.into_owned(),
        false => format!("'{}'", text.replace('\'', r"'\''")),
    }
}

/// A desktop's own keyboard settings can open the launcher too.
#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
fn key_binder(ink: &Ink, t: Tongue) -> gpui_kit::Div {
    below(
        say!(t, your_own_key_binder),
        say!(t, or_make_shortcut_for_this),
        launch_command(ink, t),
        ink,
    )
}

#[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
fn launch_command(ink: &Ink, t: Tongue) -> gpui_kit::Div {
    use gpui_kit::*;
    static COMMAND: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();
    let command = COMMAND
        .get_or_init(|| shell_word(&crate::update::Layout::launch_command()).into())
        .clone();
    let copied = command.clone();
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            mono(400, SECONDARY)
                .flex_1()
                .min_w_0()
                .text_color(ink.ink)
                .child(words("launch-command", Words::as_is(command.to_string()))),
        )
        .child(
            ink::copy_button("launch-command-copy", say!(t, copy), copied, ink)
                .named(say!(t, copy_command)),
        )
}

fn subheading(text: Words, ink: &Ink) -> gpui_kit::Div {
    use gpui_kit::*;
    let id = SharedString::from(text.clone());
    let title = sans(600, BODY).id(id).text_color(ink.ink);
    div()
        .pt(px(8.))
        .pb(px(4.))
        .child(crate::a11y::heading(title, 3, text))
}

#[cfg(not(target_arch = "wasm32"))]
fn copyable(id: &'static str, text: String, label: Words, name: Words, ink: &Ink) -> gpui_kit::Div {
    use gpui_kit::*;
    let copied = text.clone();
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .child(
            mono(400, SECONDARY)
                .flex_1()
                .min_w_0()
                .px(px(12.))
                .py(px(8.))
                .bg(ink.surface)
                .text_color(ink.ink)
                .child(words(
                    SharedString::from(format!("{id}/text")),
                    Words::as_is(text),
                )),
        )
        .child(ink::copy_button(format!("{id}/copy"), label, copied, ink).named(name))
}

fn pages(t: Tongue, lists_devices: bool) -> Vec<(gpui_kit::SharedString, Words, SettingsPage)> {
    SettingsPage::every()
        .filter(|page| lists_devices | (*page != SettingsPage::Devices))
        .map(|page| {
            let id = format!("settings/{}", page.slug()).into();
            (id, page.name().said(t), page)
        })
        .collect()
}

/// A setting's name and hint beside its control, which says the hint as its description.
fn setting(
    label: Words,
    hint: Words,
    control: gpui_kit::Stateful<gpui_kit::Div>,
    ink: &Ink,
) -> gpui_kit::Div {
    let control = gpui_kit::StatefulInteractiveElement::aria_description(control, hint.clone());
    beside(label, hint, control, ink)
}

/// [`setting`] with its control below it.
fn setting_below(
    label: Words,
    hint: Words,
    control: gpui_kit::Stateful<gpui_kit::Div>,
    ink: &Ink,
) -> gpui_kit::Div {
    let control = gpui_kit::StatefulInteractiveElement::aria_description(control, hint.clone());
    below(label, hint, control, ink)
}

const LABEL: f32 = 120.;

fn labelled(words: gpui_kit::Div) -> gpui_kit::Div {
    use gpui_kit::*;
    words.flex_1().min_w(px(LABEL))
}

fn parted() -> gpui_kit::Div {
    use gpui_kit::*;
    (div().flex().flex_wrap().items_center())
        .gap_x(px(24.))
        .gap_y(px(12.))
}

fn kept(control: impl gpui_kit::IntoElement) -> gpui_kit::Div {
    use gpui_kit::*;
    div().flex_shrink_0().max_w_full().child(control)
}

fn beside(
    label: Words,
    hint: Words,
    control: impl gpui_kit::IntoElement,
    ink: &Ink,
) -> gpui_kit::Div {
    use gpui_kit::*;
    abreast(label, hint, control, ink)
        .py(px(16.))
        .border_b_1()
        .border_color(ink.line)
}

fn abreast(
    label: Words,
    hint: Words,
    control: impl gpui_kit::IntoElement,
    ink: &Ink,
) -> gpui_kit::Div {
    use gpui_kit::*;
    parted()
        .child(labelled(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    sans(500, BODY).child(words(SharedString::from(label.clone()), label.clone())),
                )
                .children((!hint.is_empty()).then(|| {
                    sans(400, SECONDARY)
                        .text_color(ink.muted)
                        .child(words(SharedString::from(format!("{label}/hint")), hint))
                })),
        ))
        .child(kept(control))
}

fn below(
    label: Words,
    hint: Words,
    control: impl gpui_kit::IntoElement,
    ink: &Ink,
) -> gpui_kit::Div {
    use gpui_kit::*;
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .py(px(16.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    sans(500, BODY).child(words(SharedString::from(label.clone()), label.clone())),
                )
                .child(
                    sans(400, SECONDARY)
                        .text_color(ink.muted)
                        .child(words(SharedString::from(format!("{label}/hint")), hint)),
                ),
        )
        .child(div().w_full().child(control))
}

fn line(key: Words, value: Words, ink: &Ink) -> gpui_kit::Div {
    let id = gpui_kit::SharedString::from(format!("{key}/value"));
    line_of(key, words(id, value), ink)
}

/// A [`line`] whose value a press copies.
fn copied_line(key: Words, value: impl Into<gpui_kit::SharedString>, ink: &Ink) -> gpui_kit::Div {
    let value = value.into();
    let copyable = ink::copyable(
        format!("{key}/value"),
        Words::as_is(value.to_string()),
        value,
        ink,
    );
    line_of(key, copyable.whole(), ink)
}

fn line_of(key: Words, value: impl gpui_kit::IntoElement, ink: &Ink) -> gpui_kit::Div {
    use gpui_kit::*;
    (div().flex().flex_wrap().gap_x(px(16.)).gap_y(px(4.)))
        .py(px(8.))
        .child(
            sans(400, BODY)
                .w(px(120.))
                .text_color(ink.muted)
                .child(words(SharedString::from(key.clone()), key.clone())),
        )
        .child(labelled(
            mono(400, SECONDARY)
                .text_color(ink.muted)
                .flex()
                .child(value),
        ))
}

impl OverlayLayer {
    /// Settings › About: the product, its version and log; and on a
    /// machine whose H.264 is Cisco's OpenH264 binary, the switch
    /// that fetches and uses it, with Cisco's line (its licence's terms).
    #[cfg(not(target_arch = "wasm32"))]
    fn sessions_page(&self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use gpui_kit::*;
        let ink = *ink;
        let (muted, danger) = (ink.muted, ink.danger);
        let t = Tongue::of(cx);
        let sessions = self.app.sessions.clone();
        let Some(DialogShown::Sessions(granted)) = self.states(cx).map(|states| states.shown)
        else {
            return Vec::new();
        };
        let rows = (granted.into_iter())
            .map(|grant| {
                let (entity, id) = (sessions.clone(), grant.id);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(12.))
                            .child(sans(500, BODY).flex_1().min_w_0().truncate().child(words(
                                SharedString::from(format!("settings/session/{id}")),
                                Words::as_is(grant.session.clone()),
                            )))
                            .child(crate::a11y::keyboard(
                                sans(400, BODY)
                                    .id(SharedString::from(format!("settings/revoke/{id}")))
                                    .control(
                                        Role::Button,
                                        say!(t, revoke_session, session = grant.session),
                                    )
                                    .underline()
                                    .cursor_pointer()
                                    .text_color(muted)
                                    .hover(move |style| style.text_color(danger))
                                    .on_click(move |_, _, cx| entity.read(cx).revoke(id))
                                    .child(say!(t, revoke)),
                                ink.ink,
                            )),
                    )
            })
            .collect::<Vec<_>>();
        let read = sessions.read(cx);
        let connect = match read.connect() {
            Ok(connect) => vec![
                below(
                    say!(t, gateway_socket),
                    say!(t, where_agent_reaches_app_it),
                    copyable(
                        "sessions/socket",
                        connect.socket,
                        say!(t, copy),
                        say!(t, copy_gateway_socket),
                        &ink,
                    ),
                    &ink,
                ),
                below(
                    say!(t, tell_agent),
                    say!(t, paste_this_to_agent_where),
                    copyable(
                        "sessions/guide",
                        connect.guide,
                        say!(t, copy_instructions),
                        say!(t, copy_instructions_for_agent),
                        &ink,
                    ),
                    &ink,
                ),
            ],
            Err(error) => vec![ink::note(
                "sessions/socket",
                say!(t, app_could_not_name_its, why = error),
                muted,
            )],
        };
        let (name, said) = read.right(t);
        let id = |part: &str| SharedString::from(format!("{name}{part}"));
        let (named, said_under) = (id(""), id("/said"));
        let offered = {
            (div().flex().flex_wrap().gap_x(px(16.)).gap_y(px(4.)))
                .py(px(6.))
                .child(
                    sans(500, BODY)
                        .w(px(160.))
                        .flex_shrink_0()
                        .child(words(named, name)),
                )
                .child(labelled(
                    sans(400, SECONDARY)
                        .text_color(muted)
                        .child(words(said_under, said)),
                ))
        };
        let allowed = match rows.is_empty() {
            true => vec![ink::note(
                "sessions-none",
                say!(t, no_session_is_allowed_yet),
                muted,
            )],
            false => rows,
        };
        [
            heading(say!(t, outside_sessions), &ink),
            ink::note("sessions-intro", say!(t, agent_or_script_on_this), muted).pb(px(12.)),
            subheading(say!(t, connect_agent), &ink),
        ]
        .into_iter()
        .chain(connect)
        .chain([subheading(say!(t, what_session_is_allowed), &ink).pt(px(24.))])
        .chain([offered])
        .chain([ink::note("sessions-card", say!(t, its_card_names_session_and), muted).pt(px(8.))])
        .chain([subheading(say!(t, allowed_sessions), &ink).pt(px(24.))])
        .chain(allowed)
        .collect()
    }

    fn devices_page(&self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use gpui_kit::*;
        let t = Tongue::of(cx);
        let Some(DialogShown::Devices(network, allowed)) =
            self.states(cx).map(|states| states.shown)
        else {
            return Vec::new();
        };
        let about = match allowed.is_empty() {
            true => say!(t, no_screen_from_network_may, network),
            false => say!(t, screens_from_network_you_have, network),
        };
        let row = |(view, held): devices::Allowed| {
            let screen = view.screen();
            let id = |part: &str| SharedString::from(format!("devices/{}{part}", view.program));
            let (named, uses, remove) = (id(""), id("/uses"), id("/remove"));
            let label = say!(t, remove_screen, screen);
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .py(px(12.))
                .border_b_1()
                .border_color(ink.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            sans(500, BODY)
                                .truncate()
                                .child(words(named, Words::as_is(screen))),
                        )
                        .child(ink::note(uses, devices::titled(&held).said(t), ink.muted)),
                )
                .child(ink::button_named(
                    remove,
                    say!(t, remove),
                    label,
                    ink::Kind::Small,
                    move |_| devices::grants().remove(&view),
                    ink,
                ))
        };
        let head = [
            heading(say!(t, camera_and_microphone), ink),
            ink::note("devices/about", about, ink.muted).pb(px(12.)),
        ];
        head.into_iter()
            .chain(allowed.into_iter().map(row))
            .collect()
    }

    fn about_page(&self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use gpui_kit::*;
        let t = Tongue::of(cx);
        let log = say!(t, log);
        #[cfg(not(target_arch = "wasm32"))]
        let log = crate::backend::app_log_path()
            .map(|path| copied_line(log, path.display().to_string(), ink));
        #[cfg(target_arch = "wasm32")]
        let log = Some(line(log, say!(t, browsers_console), ink));
        let mut rows = vec![
            heading(say!(t, about), ink),
            sans(400, TITLE)
                .pb(px(12.))
                .child(words("product", Words::as_is("Ducktape"))),
            div().py(px(8.)).child(ink::link_running(
                "about/privacy",
                say!(t, privacy_policy),
                |cx| contract::open_web_page(contract::PRIVACY_POLICY, cx),
                false,
                ink,
            )),
            copied_line(say!(t, version), crate::version(), ink),
            line(
                say!(t, node_contract),
                Words::as_is(format!("v{}", noded_client::wire::NODE_CONTRACT)),
                ink,
            ),
        ];
        rows.extend(log);
        let debug = self.states(cx).is_some_and(|states| states.prefs.debug);
        let switch = self.switch(
            "about/debug",
            say!(t, debug_mode),
            debug,
            self.on_prefs(move |prefs, cx| prefs.set_debug(!debug, cx)),
            ink,
        );
        rows.push(setting(
            say!(t, debug_mode),
            say!(t, shows_performance_counters_and_adds),
            switch,
            ink,
        ));
        rows.extend(debug.then(|| {
            let windows = self.app.windows.clone();
            let name = say!(t, memory);
            let open = ink::button_named(
                "about/memory",
                say!(t, open),
                say!(t, open_name, name),
                ink::Kind::Small,
                move |cx| windows.update(cx, |windows, cx| windows.open_memory(cx)),
                ink,
            );
            beside(name, say!(t, how_much_memory_each_part), open, ink)
        }));
        #[cfg(all(feature = "call", target_os = "linux"))]
        let rows = {
            use crate::backend::openh264;
            let on = self.states(cx).is_some_and(|states| states.prefs.openh264);
            let switch = self.switch(
                "about/openh264",
                say!(t, h_264_video),
                on,
                self.on_prefs(move |prefs, cx| prefs.set_openh264(!on, cx)),
                ink,
            );
            rows.push(setting(
                say!(t, h_264_video),
                Words::as_is(openh264::ATTRIBUTION),
                switch,
                ink,
            ));
            rows.push(
                sans(400, SECONDARY)
                    .pt(px(8.))
                    .text_color(ink.muted)
                    .child(words(
                        "about/openh264/hint",
                        say!(t, video_in_calls_and_most),
                    )),
            );
            rows.push(copied_line(
                say!(t, h_264_licence),
                openh264::license_path(),
                ink,
            ));
            rows
        };
        rows
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use crate::shell::entities::{Overlay, SettingsPage};
    use ducktape_host::backend::RecentEndpoint;
    use ducktape_host::session::{KnownState, Shared};
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[cfg(target_os = "linux")]
    #[test]
    fn the_key_binders_command_is_one_shell_word() {
        let word = |path: &str| super::shell_word(std::path::Path::new(path));
        assert_eq!(
            word("/home/o/.local/share/ducktape/current/ducktape-app"),
            "/home/o/.local/share/ducktape/current/ducktape-app"
        );
        assert_eq!(
            word("/home/o r/it's/ducktape-app"),
            r"'/home/o r/it'\''s/ducktape-app'"
        );
    }

    pub(super) fn settings_window(
        app: &crate::shell::entities::Entities,
        page: SettingsPage,
        native: &mut VisualTestContext,
    ) -> (crate::shell::WindowKey, VisualTestContext) {
        (app.windows).update(native, |windows, cx| windows.open_settings(Some(page), cx));
        native.run_until_parked();
        let settings = crate::shell::WindowKind::View(crate::ui::layout::Content::Settings);
        let (key, handle) = app.windows.read_with(native, |windows, _| {
            let mut own = windows.by_window().iter();
            let (key, _) = own
                .find(|(_, own)| own.kind == settings)
                .expect("Settings opens in a window of its own");
            (*key, windows.handles()[key])
        });
        let mut native = VisualTestContext::from_window(handle, native);
        native.update(|window, _| window.activate_window());
        native.run_until_parked();
        (key, native)
    }

    #[gpui_kit::test]
    fn a_program_nobody_decided_on_says_only_its_calls_pop_up(cx: &mut TestAppContext) {
        use crate::runtime::{Roster, notify::Permission, seat_compiled_for_test};
        use crate::shell::layers::tests::{Seed, drawn, open_console};
        const SILENT: &str = "tests/silent";
        const UNDECIDED: &str = "tests/undecided";
        let (app, _, _, mut main) = open_console(Seed::boot(), cx);
        let chain = (app.notifications).read_with(&main, |it, _| it.chain().to_owned());
        let decided = [(SILENT.to_owned(), Permission::Silent)];
        (app.prefs).update(&mut main, |prefs, cx| {
            let views = [(chain, decided.into())].into();
            prefs.edit(|prefs| prefs.notify.views = views, cx);
        });
        for program in [SILENT, UNDECIDED] {
            seat_compiled_for_test(&app.net.network, program, program, "");
        }
        let roster = Roster::listing(&[SILENT, UNDECIDED]);
        (app.rail).update(&mut main, |rail, cx| rail.read_off(roster, cx));
        let (_, mut own) = settings_window(&app, SettingsPage::Notifications, &mut main);
        let shown = drawn(&mut own);
        let reach = |words: &str| {
            let said = shown.iter().find(|(_, said, _)| said == words);
            let (_, _, [_, top, _, bottom]) =
                said.unwrap_or_else(|| panic!("no {words} in {shown:?}"));
            top..bottom
        };
        for (program, words) in [
            (SILENT, "None yet"),
            (UNDECIDED, "None yet · only calls pop up until you choose"),
        ] {
            let (name, words) = (reach(program), reach(words));
            let in_one_row = (name.start < words.end) & (words.start < name.end);
            assert!(in_one_row, "{program}: {shown:?}");
        }
        let (_, _walked_as_the_test_ends) = settings_window(&app, SettingsPage::About, &mut main);
    }

    #[gpui_kit::test]
    fn memory_stands_under_debug_mode_and_opens_on_the_desk(cx: &mut TestAppContext) {
        use crate::shell::halo_log::tests::click;
        use crate::shell::layers::tests::drawn;
        use crate::ui::layout::Content;
        const OPEN: &str = "Open Memory";
        let _on = crate::perf::on_for_test();
        let (app, key, _, mut console) = crate::shell::panes_tests::console(cx);
        let (_, mut native) = settings_window(&app, SettingsPage::About, &mut console);
        let offers =
            |native: &mut VisualTestContext| drawn(native).iter().any(|(_, said, _)| said == OPEN);
        assert!(!offers(&mut native), "Memory without debug mode");
        native.update(|window, cx| crate::shell::panes_tests::press("about/debug", window, cx));
        native.run_until_parked();
        assert!(offers(&mut native), "no Memory with debug mode");
        click(&mut native, OPEN);
        let is_on_the_desk = app.windows.read_with(&native, |windows, cx| {
            let own = windows.own(key).expect("the console");
            own.desk.read(cx).holds(Content::Memory)
        });
        assert!(is_on_the_desk);
    }

    #[gpui_kit::test]
    fn the_version_and_the_logs_path_are_copied_whole(cx: &mut TestAppContext) {
        use crate::shell::halo_log::tests::click;
        use crate::shell::layers::tests::{Seed, open_console};
        let (app, _, _, mut console) = open_console(Seed::boot(), cx);
        let (_, mut native) = settings_window(&app, SettingsPage::About, &mut console);
        let log = crate::backend::app_log_path().expect("a home for the log");
        for value in [crate::version(), log.display().to_string()] {
            click(&mut native, &format!("Copy {value}"));
            let copied = native.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(copied, Some(value));
        }
    }

    #[gpui_kit::test]
    fn the_view_memory_field_sets_the_pref_and_the_next_seats_bound_on_enter(
        cx: &mut TestAppContext,
    ) {
        let (app, console, _, mut native) = crate::shell::panes_tests::console(cx);
        let layer = app.windows.read_with(&native, |windows, cx| {
            let root = windows.root(console, cx);
            root.read(cx).overlay_layer.clone().expect("its dialogs")
        });
        let typed = |text: &str, native: &mut VisualTestContext| {
            native.update(|window, cx| {
                layer.update(cx, |layer, cx| {
                    layer.view_memory.set(text.to_owned(), window, cx);
                    layer.set_view_memory(cx);
                })
            });
            native.run_until_parked();
        };
        let chosen = |native: &VisualTestContext| {
            app.prefs
                .read_with(native, |prefs, _| prefs.get().view_bytes)
        };
        let refused = |native: &VisualTestContext| {
            layer.read_with(native, |layer, _| layer.view_memory_refused.clone())
        };
        typed("512", &mut native);
        assert_eq!(chosen(&native), Some(512 << 20));
        assert_eq!(ducktape_host::backend::load_view_bytes(), Some(512 << 20));
        assert_eq!(ducktape_host::backend::view_bytes(), 512 << 20);
        typed("half a gig", &mut native);
        assert_eq!(chosen(&native), Some(512 << 20));
        assert_eq!(
            refused(&native),
            Some(ducktape_host::session::VIEW_MEMORY_REFUSED)
        );
        typed("", &mut native);
        assert_eq!(chosen(&native), None);
        assert_eq!(refused(&native), None);
        assert_eq!(ducktape_host::backend::load_view_bytes(), None);
        assert_eq!(
            ducktape_host::backend::view_bytes(),
            ducktape_host::backend::device_view_bytes()
        );
    }

    /// A device that shows no notices, and how often a press was for them.
    struct Refusing {
        kind: push::Kind,
        allowed: push::Allowed,
        asked: Arc<AtomicUsize>,
    }

    impl Refusing {
        fn new(kind: push::Kind, allowed: push::Allowed) -> Self {
            Self {
                kind,
                allowed,
                asked: Arc::default(),
            }
        }
    }

    impl push::Device for Refusing {
        fn kind(&self) -> push::Kind {
            self.kind
        }

        fn address(&self, _: push::RelayAt) -> rt::Fut<'static, Option<push::Address>> {
            Box::pin(std::future::ready(None))
        }

        fn allowed(&self) -> push::Allowed {
            self.allowed
        }

        fn moved(&self) -> async_channel::Receiver<()> {
            async_channel::bounded(1).1
        }

        fn items(&self) -> Option<push::Kept> {
            Some(Arc::new(push::Secrets))
        }

        fn reads_unwoken(&self) -> bool {
            false
        }

        fn show(&self, _: push::Woken) {}

        fn allow(&self) -> Option<Box<dyn Fn()>> {
            let asked = self.asked.clone();
            Some(Box::new(move || {
                asked.fetch_add(1, Ordering::Relaxed);
            }))
        }
    }

    #[gpui_kit::test]
    fn the_bell_offers_notices_nobody_asked_about_and_that_row_picked_alone_asks(
        cx: &mut TestAppContext,
    ) {
        use crate::shell::entities::Popover;
        use crate::shell::layers::tests::{line, show};
        use crate::shell::panes_tests::{bell_over, settle, the_list_asks_at_once};
        cx.executor().allow_parking();
        let (app, key, view, mut native) = bell_over(&[], line("A notice"), cx);
        let device = Refusing::new(push::Kind::Browser, push::Allowed::Unasked);
        let asked = device.asked.clone();
        native.update(|_, cx| {
            let registrar = push::Registrar::start(Shared::clone(&app), Arc::new(device), cx);
            cx.set_global(push::Registered(registrar));
            app.account.update(cx, |account, cx| {
                let found = ducktape_host::session::AccountState {
                    account: Some(Some((3, "ada".into()))),
                    ..Default::default()
                };
                account.seed(found, None, None, cx);
            });
        });
        native.run_until_parked();
        let title = "Get notifications in this browser";
        let offers = (app.notifications).read_with(&native, |notifications, _| {
            notifications.rows_where(|entry| entry.title == title)
        });
        let [offer] = &offers[..] else {
            panic!("not one offer: {offers:?}");
        };
        let bell = Some(Overlay::Menu(Popover::Notifications));
        show(&view, bell, &mut native);
        settle(&mut native);
        assert_eq!(asked.load(Ordering::Relaxed), 0, "asked with no press");
        let here = view_wire::methods::LinkPlace::Here;
        let picked = crate::runtime::Intent::OpenHeld(offer.clone(), here);
        the_list_asks_at_once(&app, key, picked, &mut native);
        assert_eq!(
            asked.load(Ordering::Relaxed),
            1,
            "the question missed its press"
        );
    }

    #[gpui_kit::test]
    fn a_view_allowed_the_microphone_is_listed_until_it_is_removed(cx: &mut TestAppContext) {
        use ducktape_host::runtime::devices::{Device, Grantee, grants};
        cx.executor().allow_parking();
        let (app, _, view, mut native) = crate::shell::panes_tests::console(cx);
        let chain = (app.session).read_with(&native, |session, _| session.get().chain.clone());
        let huddle = Grantee {
            chain,
            program: "huddle".into(),
        };
        let page = Some(Overlay::Settings(SettingsPage::Devices));
        crate::shell::layers::tests::show(&view, page, &mut native);
        let uses = |native: &mut VisualTestContext| {
            let nodes = native.update(crate::shell::panes_tests::draw);
            let nodes = nodes.as_array().unwrap().clone();
            let node = (nodes.iter()).find(|node| node["id"] == "console:devices/huddle/uses")?;
            let words = node.get("value").unwrap_or(&node["name"]);
            words.as_str().map(str::to_owned)
        };
        assert_eq!(uses(&mut native), None);
        grants().allow(
            &huddle,
            &std::collections::BTreeSet::from([Device::Microphone]),
        );
        native.run_until_parked();
        assert_eq!(uses(&mut native).as_deref(), Some("Microphone"));
        native.update(|window, cx| {
            let press = "devices/huddle/remove";
            let press = crate::shell::layers::tests::native(None, press, window, cx);
            ducktape_host::ax::natives::press(&press, "click", window, cx)
                .unwrap_or_else(|(_, why)| panic!("{why}"));
        });
        native.run_until_parked();
        assert!(grants().listed().is_empty());
        assert_eq!(uses(&mut native), None);
    }

    #[gpui_kit::test]
    fn the_notifications_page_says_first_what_a_browser_or_a_mac_refuses_and_presses_for_it(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let (app, _, view, mut native) = crate::shell::panes_tests::console(cx);
        let page = Overlay::Settings(SettingsPage::Notifications);
        let known = KnownState::reached(vec![RecentEndpoint {
            url: "http://127.0.0.1:1".into(),
            network: "away".into(),
            genesis: Some([11; 32]),
            ..RecentEndpoint::default()
        }]);
        native.update(|_, cx| app.known.update(cx, |entity, cx| entity.seed(known, cx)));
        let drawn = |native: &mut VisualTestContext| -> Vec<String> {
            crate::shell::layers::tests::show(&view, None, native);
            crate::shell::layers::tests::show(&view, Some(page), native);
            let nodes = native.update(crate::shell::panes_tests::draw);
            let ids = nodes.as_array().unwrap().iter();
            ids.filter_map(|node| Some(node["id"].as_str()?.strip_prefix("console:")?.to_owned()))
                .collect()
        };
        let browser = "This browser has not allowed Ducktape notifications yet";
        let mac = "Ducktape notifications are off on this Mac";
        let nothing = drawn(&mut native);
        for unsaid in [browser, mac, "While Ducktape is closed"] {
            assert!(!nothing.iter().any(|id| id == unsaid), "{unsaid}");
        }
        for (kind, allowed, title) in [
            (push::Kind::Browser, push::Allowed::Unasked, browser),
            (push::Kind::Mac, push::Allowed::No, mac),
        ] {
            let device = Refusing::new(kind, allowed);
            let asked = device.asked.clone();
            native.update(|_, cx| {
                let shared = Shared::clone(&app);
                let registrar = push::Registrar::start(shared, Arc::new(device), cx);
                cx.set_global(push::Registered(registrar));
            });
            let ids = drawn(&mut native);
            let at = |id: &str| ids.iter().position(|drawn| drawn == id);
            let said = at(title).unwrap_or_else(|| panic!("no {title}: {ids:?}"));
            assert!(at("Desktop banners").is_some_and(|below| said < below));
            for of_a_network in ["While Ducktape is closed", "away"] {
                assert_eq!(at(of_a_network), None, "{kind:?} says it once, of itself");
            }
            native.update(|window, cx| {
                use crate::shell::layers::tests;
                use ducktape_host::ax::{natives, shown};
                let press = "notify/allow";
                let below = tests::native(None, press, window, cx)
                    .borrow()
                    .shown
                    .clone();
                let over = below.clip(window).center();
                shown::wheel(over, below.toward(window), window, cx);
                let press = tests::native(None, press, window, cx);
                natives::press(&press, "click", window, cx)
                    .unwrap_or_else(|(_, why)| panic!("{why}"));
            });
            assert_eq!(asked.load(Ordering::Relaxed), 1);
        }
    }
}
