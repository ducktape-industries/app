//! Settings, in a window of its own: the app's own pages, one flat list. What
//! is the account's on a network is the account menu's (`chrome/menus.rs`).

use super::super::super::ink::{self, Ink, mono, sans, words};
use super::super::Inset;
use super::super::fields::TextField;
use super::{DIALOG_EDGE, OverlayLayer, dialog_fit, scrim};
use crate::a11y::Control as _;
use crate::shell::entities::{
    DialogShown, DialogStates, Overlay, Overlays, Prefs, SettingsPage, Slice,
};
use ducktape_host::contract;
use ducktape_host::locale::{Phrase, Tongue, Words, phrase};
use ducktape_host::runtime::devices;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Context, Window};
use std::cell::Cell;
use std::rc::Rc;

mod halo;
mod networks;
mod node;

type Pick = Rc<dyn Fn(&mut App)>;

#[derive(Default)]
pub(super) struct Page {
    scroll: gpui_kit::ScrollHandle,
    rows: Vec<gpui_kit::FocusHandle>,
    held: Rc<Cell<Option<usize>>>,
    strip: gpui_kit::ScrollHandle,
    strip_at: Rc<Cell<Option<usize>>>,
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
        let narrow = crate::shell::layouts::Room::of(window)
            .within(wide)
            .gives_way_under(NAV + crate::ui::layout::MIN_WIDTH);
        let mut nav: Vec<AnyElement> = Vec::new();
        for (id, label, page) in pages.iter().cloned() {
            let overlays = self.overlays.clone();
            let on = shown == page;
            nav.push(
                crate::a11y::roving_item(
                    sans(400, 14.)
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
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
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
        let page = &mut self.settings_rows;
        while page.rows.len() < rows.len() {
            page.rows.push(cx.focus_handle().tab_stop(false));
        }
        let held = {
            let (handles, held) = (page.rows[..rows.len()].to_vec(), page.held.clone());
            let scroll = page.scroll.clone();
            let (strip, strip_at) = (page.strip.clone(), page.strip_at.clone());
            let in_strip = narrow.then_some(at);
            let this = cx.entity();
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
                        && let Some(tab) = in_strip
                    {
                        strip.scroll_to_item(tab);
                    }
                },
                move |_, _, window, _| {
                    crate::shell::pane_drag::follow_pointer(this, window, |this, to, window, cx| {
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
                    })
                },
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
                .control(Role::TabList, t.says("Settings pages", "설정 페이지")),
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
            .flex_1()
            .min_h_0()
            .flex()
            .when(narrow, |body| body.flex_col())
            .text_size(px(ink::fit(14.)))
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
            );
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
        let title = div()
            .h(px(STRIP))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(14.))
            .pr(px(6.))
            .border_b_1()
            .border_color(ink.line)
            .cursor(match self.settings_moved.held {
                Some(_) => CursorStyle::ClosedHand,
                None => CursorStyle::OpenHand,
            })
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
            .child(sans(500, 13.).child(t.says("Settings", "설정")))
            .child(crate::a11y::keyboard(
                div()
                    .id("settings-close")
                    .control(Role::Button, t.says("Close settings", "설정 닫기"))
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
            t.says("Settings", "설정"),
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
        use design::look::{Accent, Contrast, Emphasis, Greys, Preset};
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
            t.says("Colours", "색 구성"),
            preset_choices.into_iter().zip(preset_swatches).collect(),
            ink,
            cx,
        );
        let accents = [
            (t.says("Default", "기본"), Accent::Preset),
            (t.says("Ink", "잉크"), Accent::Ink),
            (t.says("Indigo", "남색"), Accent::Indigo),
            (t.says("Terracotta", "테라코타"), Accent::Terracotta),
            (t.says("Green", "초록"), Accent::Green),
            (t.says("Blue", "파랑"), Accent::Blue),
            (t.says("Purple", "보라"), Accent::Purple),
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
            t.says("Accent", "강조 색"),
            accent_choices.into_iter().zip(accent_swatches).collect(),
            ink,
            cx,
        );
        let greys = [
            (t.says("Warm", "따뜻하게"), Greys::Warm),
            (t.says("Neutral", "중립"), Greys::Neutral),
            (t.says("Cool", "차갑게"), Greys::Cool),
        ]
        .map(|(label, greys)| {
            (
                label,
                look.greys == greys,
                self.pick_look(design::Look { greys, ..look }),
            )
        });
        let greys = self.segmented("look/greys", t.says("Greys", "회색 톤"), greys, ink, cx);
        let contrast = [
            (t.says("Soft", "부드럽게"), Contrast::Soft),
            (t.says("Standard", "표준"), Contrast::Standard),
            (t.says("Crisp", "선명하게"), Contrast::Crisp),
        ]
        .map(|(label, contrast)| {
            (
                label,
                look.contrast == contrast,
                self.pick_look(design::Look { contrast, ..look }),
            )
        });
        let contrast = self.segmented(
            "look/contrast",
            t.says("Contrast", "대비"),
            contrast,
            ink,
            cx,
        );
        let emphasis = [
            (t.says("Regular", "보통"), Emphasis::Regular),
            (t.says("Medium", "굵게"), Emphasis::Medium),
        ]
        .map(|(label, emphasis)| {
            (
                label,
                look.emphasis == emphasis,
                self.pick_look(design::Look { emphasis, ..look }),
            )
        });
        let emphasis = self.segmented(
            "look/emphasis",
            t.says("Emphasis", "강조"),
            emphasis,
            ink,
            cx,
        );
        let is_original = look == design::Look::default();
        let reset = self.pick_look(design::Look::default());
        let to_original = t.says("Reset to Original", "원래대로 되돌리기");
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
                t.says("Colours", "색 구성"),
                t.says(
                    "A colour scheme for every window and program.",
                    "모든 창과 프로그램에 쓰는 색 구성입니다.",
                ),
                colours,
                ink,
            ),
            setting_below(
                t.says("Accent", "강조 색"),
                t.says(
                    "The colour of selected items, links and main buttons.",
                    "선택한 항목, 링크, 주요 버튼의 색입니다.",
                ),
                accent,
                ink,
            ),
            setting(
                t.says("Greys", "회색 톤"),
                t.says(
                    "Whether backgrounds, lines and text lean warm, cool or neutral.",
                    "배경, 선, 글자가 따뜻한 쪽, 차가운 쪽, 중립 중 어디에 가까울지 정합니다.",
                ),
                greys,
                ink,
            ),
            setting(
                t.says("Contrast", "대비"),
                match drawn.contrast == look.contrast {
                    true => t.says(
                        "How strongly faint text and lines stand out from the background.",
                        "흐린 글자와 선이 배경에서 얼마나 뚜렷하게 보일지 정합니다.",
                    ),
                    false => t.says(
                        "Your computer asks for more contrast, so Standard draws as Crisp.",
                        "컴퓨터 설정에서 대비를 높여 두어, 표준으로 두면 선명하게 보입니다.",
                    ),
                },
                contrast,
                ink,
            ),
            setting(
                t.says("Emphasis", "강조"),
                t.says(
                    "How bold unread rooms and section names are.",
                    "읽지 않은 방과 구역 이름을 얼마나 굵게 보일지 정합니다.",
                ),
                emphasis,
                ink,
            ),
            setting(
                t.says("Reset", "초기화"),
                t.says("Back to the original look.", "원래 모양으로 돌아갑니다."),
                reset,
                ink,
            ),
        ]
    }

    pub(super) fn set_launcher_shortcut(&mut self, cx: &mut App) {
        let typed = self
            .launcher_shortcut
            .state
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let chord = (!typed.is_empty()).then_some(typed);
        #[cfg(not(target_arch = "wasm32"))]
        let refused = chord
            .as_deref()
            .and_then(crate::tray::launcher_shortcut_refused);
        #[cfg(target_arch = "wasm32")]
        let refused = None;
        self.launcher_shortcut_refused = refused;
        let chosen = crate::shell::launcher_shortcut::chosen(chord.as_deref());
        let changed = self.prefs.read(cx).get().launcher_shortcut != chosen;
        let taken = changed && self.launcher_shortcut_refused.is_none();
        if taken {
            self.prefs
                .update(cx, |prefs, cx| prefs.set_launcher_shortcut(chosen, cx));
            self.kept_setting(
                match chord {
                    Some(chord) => phrase(
                        format!("The launcher shortcut is now {chord}."),
                        format!("런처 단축키를 {chord} 키로 정했습니다."),
                    ),
                    None => phrase(
                        "No key opens the launcher.",
                        "런처를 여는 단축키를 없앴습니다.",
                    ),
                },
                cx,
            );
        }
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
                    self.kept_setting(
                        phrase(
                            format!("A program opened from now on may use {most} MiB."),
                            format!("이제부터 여는 프로그램은 {most} MiB까지 쓸 수 있습니다."),
                        ),
                        cx,
                    );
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
        let refused = self.view_memory_refused;
        let input = self.view_memory.input(
            "view-memory",
            TextField {
                label: ducktape_host::locale::says(
                    cx,
                    "Program memory, MiB",
                    "프로그램 메모리, MiB",
                ),
                private: false,
                hint: Some(hint),
                error: refused.map(|refused| refused.said(Tongue::of(cx))),
                size: 13.,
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

    fn launcher_shortcut_field(
        &self,
        hint: Words,
        ink: &Ink,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Div {
        use gpui_kit::*;
        let t = Tongue::of(cx);
        let refused =
            (self.launcher_shortcut_refused.as_ref()).map(|refused| refused.of(t).clone());
        let input = self.launcher_shortcut.input(
            "launcher-shortcut",
            TextField {
                label: t.says("Launcher shortcut", "런처 단축키"),
                private: false,
                hint: Some(hint),
                error: refused.clone(),
                size: 13.,
            },
            cx,
        );
        let focused = self.launcher_shortcut.focused(window, cx);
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
            .children(refused.map(|refused| ink::alert("launcher-shortcut-refused", refused, ink)))
    }

    fn appearance_page(
        &mut self,
        ink: &Ink,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> Vec<gpui_kit::Div> {
        use crate::backend::{Appearance, Layout};
        let Some(states) = self.states(cx) else {
            return Vec::new();
        };
        let (appearance, layout, motion, haptics, look, drawn_look, text_size, every_window) = {
            let prefs = &states.prefs;
            (
                prefs.appearance,
                prefs.layout_or_default(),
                prefs.motion,
                prefs.haptics,
                prefs.look,
                prefs.drawn_look(),
                prefs.text_size,
                prefs.drawn_text_size(),
            )
        };
        let tune = self.look_rows(look, drawn_look, ink, cx);
        let says = |english: &'static str, korean: &'static str| {
            ducktape_host::locale::says(cx, english, korean)
        };
        let chosen_language = states.prefs.language.clone();
        let language = self.segmented(
            "language",
            says("Language", "언어"),
            [
                (says("System", "시스템"), None),
                (Words::as_is("한국어"), Some("ko")),
                (Words::as_is("English"), Some("en")),
            ]
            .map(|(label, tag)| {
                (
                    label,
                    chosen_language.as_deref() == tag,
                    self.on_prefs(move |prefs, cx| prefs.set_language(tag.map(str::to_owned), cx)),
                )
            }),
            ink,
            cx,
        );
        let headless = layout == Layout::Headless;
        let layout_hint = crate::shell::layouts::shows(layout, Tongue::of(cx));
        let theme = self.segmented(
            "theme",
            says("Theme", "테마"),
            [
                (says("Light", "밝게"), Appearance::Light),
                (says("Dark", "어둡게"), Appearance::Dark),
                (says("System", "시스템"), Appearance::System),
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
        let layout = self.segmented(
            "layout",
            says("Layout", "배치"),
            crate::backend::layouts()
                .iter()
                .map(|&pick| {
                    (
                        crate::shell::layouts::name(pick, Tongue::of(cx)),
                        layout == pick,
                        self.on_prefs(move |prefs, cx| prefs.set_layout(pick, cx)),
                    )
                })
                .collect::<Vec<_>>(),
            ink,
            cx,
        );
        let size_hint = says(
            "The size of text in every window, in points. View › Larger Text and Smaller Text change only the window in front; Default Text Size sets it back to this.",
            "모든 창의 글자 크기(포인트)입니다. 보기 › 글자 크게와 글자 작게는 앞에 있는 창만 바꾸고, 기본 글자 크기는 이 값으로 되돌립니다.",
        );
        let text_size = {
            use gpui_kit::*;
            let sizes = &ducktape_host::session::DYNAMIC_TYPE_BODY;
            let at = sizes.iter().position(|at| *at == every_window.points());
            let marks = ducktape_host::ruler::Marks {
                values: sizes,
                at: at.unwrap_or_default(),
            };
            let prefs = self.prefs.clone();
            let picks = Rc::new(move |at: usize, cx: &mut App| {
                let size = ducktape_host::session::TextSize::step_at(sizes[at]);
                prefs.update(cx, |prefs, cx| prefs.set_text_size(size, cx));
            });
            let name = says("Text size", "글자 크기");
            let system_size = text_size.is_none() && !every_window.is_default();
            let (prefs, ruler) = (self.prefs.clone(), self.text_ruler.clone());
            let reset = ink::button_in_window(
                "text-size/reset",
                says("Reset", "원래대로"),
                says("Reset text size", "글자 크기 원래대로"),
                ink::Kind::Small,
                move |window, cx| {
                    ruler.focus(window, cx);
                    prefs.update(cx, |prefs, cx| prefs.set_text_size(None, cx));
                },
                ink,
            );
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(
                    self.text_ruler
                        .drawn("text-size", name, marks, picks, window, cx)
                        .aria_description(size_hint.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            sans(400, every_window.points() as f32 / window.zoom())
                                .flex_1()
                                .min_w_0()
                                .child(words(
                                    "text-size/shown",
                                    says(
                                        "Rooms and pages read at this size.",
                                        "대화와 페이지의 글이 이 크기로 보입니다.",
                                    ),
                                )),
                        )
                        .children(text_size.map(|_| reset)),
                )
                .children(system_size.then(|| {
                    sans(400, 13.)
                        .line_height(px(13. * 1.5))
                        .text_color(ink.muted)
                        .child(words(
                            "text-size/system",
                            says(
                                "Your computer asks for this size.",
                                "컴퓨터 설정에서 고른 글자 크기입니다.",
                            ),
                        ))
                }))
        };
        let motion = self.switch(
            "motion",
            says("Animations", "애니메이션"),
            motion,
            self.on_prefs(move |prefs, cx| prefs.set_motion(!motion, cx)),
            ink,
        );
        let mut page = vec![
            gpui_kit::ParentElement::child(
                heading(says("Appearance", "모양"), ink),
                ducktape_host::theme::Keeps,
            ),
            setting(
                says("Theme", "테마"),
                says(
                    "Light or dark. System follows your computer's setting.",
                    "밝게 또는 어둡게. 시스템은 컴퓨터 설정을 따릅니다.",
                ),
                theme,
                ink,
            ),
        ];
        page.push(setting(
            says("Language", "언어"),
            says(
                "The language Ducktape and its programs speak to you in. System follows your computer's.",
                "Ducktape와 프로그램이 쓰는 언어입니다. 시스템은 컴퓨터 언어를 따릅니다.",
            ),
            language,
            ink,
        ));
        page.push(below(
            says("Text size", "글자 크기"),
            size_hint,
            text_size,
            ink,
        ));
        page.extend(tune);
        page.push(setting(says("Layout", "배치"), layout_hint, layout, ink));
        if headless {
            let hint = says(
                "A key combination that opens the launcher, even while another app is in front. Type one, like Ctrl+Alt+Space. Leave it empty for none.",
                "다른 앱이 앞에 있어도 런처를 여는 키 조합입니다. Ctrl+Alt+Space처럼 입력하세요. 비워 두면 없습니다.",
            );
            let field = self.launcher_shortcut_field(hint.clone(), ink, window, cx);
            page.push(beside(
                says("Launcher shortcut", "런처 단축키"),
                hint,
                field,
                ink,
            ));
            #[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
            page.push(below(
                says("Your own key binder", "직접 정하는 단축키"),
                says(
                    "Or make a shortcut for this command in your desktop's keyboard settings. While Ducktape is running, the command opens the launcher.",
                    "또는 데스크톱 키보드 설정에서 이 명령에 단축키를 만드세요. Ducktape가 실행 중이면 이 명령이 런처를 엽니다.",
                ),
                launch_command(ink, Tongue::of(cx)),
                ink,
            ));
        }
        page.extend([
            setting(
                says("Animations", "애니메이션"),
                match cx.accessibility_preferences().reduce_motion {
                    true => says(
                        "Your computer asks for less motion, so everything keeps still.",
                        "컴퓨터 설정에서 동작을 줄여 두어, 모두 멈춰 있습니다.",
                    ),
                    false => says(
                        "Lets the small pictures in the app move, and the connection dot pulse while it reconnects. Off keeps everything still.",
                        "앱의 작은 그림이 움직이고, 다시 연결하는 동안 연결 점이 깜박이게 합니다. 끄면 모두 멈춰 있습니다.",
                    ),
                },
                motion,
                ink,
            ),
        ]);
        if ducktape_host::contract::os().feels(view_wire::methods::Haptic::Catch) {
            let turned = ducktape_host::haptics::Haptics {
                on: !haptics.on,
                ..haptics
            };
            page.push(setting(
                says("Haptics", "떨림"),
                says(
                    "The trackpad clicks under your finger at each place it passes as you drag something.",
                    "무언가를 끌어 옮길 때, 지나는 자리마다 트랙패드가 손끝에 딸깍거립니다.",
                ),
                self.switch(
                    "haptics",
                    says("Haptics", "떨림"),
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
        let hint = tongue.says(
                format!("The most memory one program may use, in MiB. Leave it empty to allow this device's limit, {device_most} MiB. A change applies to programs opened after it; an open program keeps its old limit until you open it again."),
                format!("프로그램 하나가 쓸 수 있는 최대 메모리(MiB)입니다. 비워 두면 이 기기의 한도인 {device_most} MiB까지 허용합니다. 바꾼 값은 그 뒤에 여는 프로그램부터 적용되고, 열려 있는 프로그램은 다시 열 때까지 이전 한도를 지킵니다."),
        );
        let field = self.view_memory_field(hint.clone(), ink, window, cx);
        page.push(beside(
            tongue.says("Program memory", "프로그램 메모리"),
            hint,
            field,
            ink,
        ));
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
            t.says("Desktop banners", "데스크톱 배너"),
            settings.banners,
            self.on_prefs({
                let on = settings.banners;
                move |prefs, cx| prefs.set_notify_banners(!on, cx)
            }),
            &ink,
        );
        let front = self.segmented(
            "notify/front",
            t.says("While Ducktape is in front", "Ducktape가 앞에 있을 때"),
            [
                (t.says("Show", "보이기"), true),
                (t.says("Hide", "숨기기"), false),
            ]
            .map(|(label, show)| {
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
            let name = t.says(
                "When you click another network's notification",
                "다른 네트워크의 알림을 클릭하면",
            );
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
            setting(
                name,
                t.says(
                    "Whether that network opens in this window or in a new one. Point at a pop-up and a button offers the other way. If that network already has a window, that window comes forward.",
                    "그 네트워크를 지금 창에서 열지, 새 창으로 열지 정합니다. 팝업에 마우스를 올리면 나머지 방법이 버튼으로 나옵니다. 그 네트워크의 창이 이미 있으면 그 창이 앞으로 나옵니다.",
                ),
                control,
                &ink,
            )
        });
        let views: Vec<_> = listed
            .into_iter()
            .map(|(row, week, chosen)| {
                let program = row.program;
                let at = crate::runtime::slug(program);
                let name = super::super::tab_label(&row);
                let hint = match week {
                    0 => t.says("None yet", "아직 없음"),
                    week => t.says(format!("{week} this week"), format!("이번 주 {week}개")),
                };
                let control = self.segmented(
                    &format!("notify/view/{at}"),
                    t.says(format!("{name} notifications"), format!("{name} 알림")),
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
                            .child(sans(500, 14.).child(words(
                                SharedString::from(format!("notify/view/{at}/name")),
                                name,
                            )))
                            .child(sans(400, 13.).text_color(ink.muted).child(words(
                                SharedString::from(format!("notify/view/{at}/week")),
                                hint,
                            ))),
                    ))
                    .child(kept(control))
            })
            .collect();
        let mut while_closed = Vec::new();
        if let Some(registrar) = push::Registered::of(cx) {
            let registrar = registrar.read(cx);
            for refused in registrar.refused(t) {
                let press = refused.press.map(|(label, press)| {
                    let run = move |_: &mut App| press();
                    ink::button(
                        "notify/closed/allow",
                        label,
                        ink::Kind::Small,
                        run,
                        false,
                        &ink,
                    )
                });
                while_closed.push(beside(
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
            .then(|| {
                networks::eyebrow(
                    t.says("While Ducktape is closed", "Ducktape가 닫혀 있을 때"),
                    &ink,
                )
            })
            .into_iter()
            .chain(while_closed);
        [
            heading(t.says("Notifications", "알림"), &ink),
            ink::note(
                "notifications-intro",
                t.says(
                    "Which notifications this device shows. Programs ask to notify you; these settings decide what appears.",
                    "이 기기가 보여 줄 알림입니다. 프로그램이 알림을 요청하면, 무엇을 보여 줄지는 이 설정이 정합니다.",
                ),
                ink.muted,
            )
            .pb(px(12.))
            .border_b_1()
            .border_color(ink.line),
            setting(
                t.says("Desktop banners", "데스크톱 배너"),
                t.says(
                    "Pop-ups on your desktop. Off: notifications still collect in Notifications, without a pop-up.",
                    "데스크톱에 뜨는 팝업입니다. 끄면 팝업 없이 알림 목록에만 쌓입니다.",
                ),
                banners,
                &ink,
            ),
            setting(
                t.says("While Ducktape is in front", "Ducktape가 앞에 있을 때"),
                t.says(
                    "Whether pop-ups show while you are using Ducktape. A pop-up about the window you are looking at never shows.",
                    "Ducktape를 쓰는 동안 팝업을 보일지 정합니다. 지금 보고 있는 창에 관한 팝업은 뜨지 않습니다.",
                ),
                front,
                &ink,
            ),
        ]
        .into_iter()
        .chain(other_network)
        .chain(while_closed)
        .chain([networks::eyebrow(t.says("Programs", "프로그램"), &ink)])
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
                let drawn = sans(if on { 500 } else { 400 }, 13.)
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
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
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
            heading(t.says("Updates", "업데이트"), ink),
            copied_line(t.says("Version", "버전"), crate::update::version(), ink),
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
                        .child(sans(500, 14.).child(words("Status", t.says("Status", "상태"))))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    sans(400, 13.)
                                        .line_height(px(13. * 1.5))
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
                                .control(Role::ProgressIndicator, t.says("Download", "내려받기"))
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
                                    sans(400, 13.)
                                        .line_height(px(13. * 1.5))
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
                rows.push(status(
                    t.says(
                        "Off: this copy is not an installed one",
                        "꺼짐: 설치된 사본이 아닙니다",
                    ),
                    None,
                    false,
                ));
                return rows;
            }
            Updates::Stopped(said) => {
                rows.push(status(said, None, false));
                return rows;
            }
            Updates::Elsewhere => {
                rows.push(status(
                    t.says(
                        "Another running Ducktape updates this install",
                        "실행 중인 다른 Ducktape가 이 설치본을 업데이트합니다",
                    ),
                    None,
                    false,
                ));
                return rows;
            }
        };
        let channel = self.segmented(
            "updates/channel",
            t.says("Channel", "채널"),
            Channel::ALL.map(|channel| {
                let label = match channel {
                    Channel::Stable => t.says("Stable", "안정"),
                    Channel::Development => t.says("Development", "개발"),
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
            t.says("Update automatically", "자동 업데이트"),
            on,
            Rc::new(move |_| crate::update::automate(!on)),
            ink,
        );
        let button = |id: &'static str, label: Words| {
            sans(500, 14.)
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
            button(
                "updates/restart",
                t.says("Restart to update", "다시 시작해 업데이트"),
            )
            .on_click(move |_, _, cx| match crate::update::restart() {
                Ok(()) => windows.update(cx, |windows, cx| windows.quit(cx)),
                Err(why) => toast.update(cx, |toast, cx| toast.failed(unrestarted(&why), cx)),
            }),
            ink.ink,
        );
        let update_now = crate::a11y::keyboard(
            button("updates/now", t.says("Update now", "지금 업데이트"))
                .on_click(|_, _, _| crate::update::update_now()),
            ink.ink,
        );
        let check = match shown.checking {
            true => crate::a11y::Patch::default()
                .busy()
                .disabled()
                .on(crate::a11y::keyboard(
                    button("updates/check", t.says("Checking", "확인하는 중"))
                        .cursor_default()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(ink::spinner("updates/checking", ink.ink)),
                    ink.ink,
                )),
            false => crate::a11y::keyboard(
                button("updates/check", t.says("Check now", "지금 확인"))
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
            t.says("Channel", "채널"),
            t.says(
                "Stable gets each release. Development gets the newest changes, built as they land.",
                "안정 채널은 릴리스마다 받습니다. 개발 채널은 가장 새로운 변경을 들어오는 대로 빌드해 받습니다.",
            ),
            channel,
            ink,
        ));
        rows.push(setting(
            t.says("Update automatically", "자동 업데이트"),
            t.says(
                "Install new versions by itself. Off: Ducktape still tells you when a new version is out, and installs it only when you press Update now.",
                "새 버전을 알아서 설치합니다. 끄면 새 버전이 나왔다고 알려만 주고, 지금 업데이트를 누를 때만 설치합니다.",
            ),
            automatic,
            ink,
        ));
        if let Some(size) = shown.download_size {
            rows.push(line(
                t.says("Download size", "내려받을 크기"),
                Words::as_is(size),
                ink,
            ));
        }
        rows
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn unrestarted(why: &str) -> Phrase {
    phrase(
        format!("Ducktape couldn't restart itself: {why}. Quit it and open it again to update."),
        format!(
            "Ducktape가 스스로 다시 시작하지 못했습니다: {why}. 직접 종료했다가 다시 열면 업데이트됩니다."
        ),
    )
}

fn preset_name(preset: design::look::Preset, t: Tongue) -> Words {
    use design::look::Preset;
    match preset {
        Preset::Original => t.says("Original", "기본"),
        Preset::Quiet => t.says("Quiet", "차분하게"),
        Preset::Paper => t.says("Paper", "종이"),
        Preset::Console => t.says("Console", "콘솔"),
        Preset::Tiles => t.says("Tiles", "타일"),
    }
}

fn heading(text: Words, ink: &Ink) -> gpui_kit::Div {
    use gpui_kit::*;
    let id = SharedString::from(text.clone());
    let title = sans(600, 20.).id(id).text_color(ink.ink).pb(px(8.));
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
            mono(400, 13.)
                .flex_1()
                .min_w_0()
                .text_color(ink.ink)
                .child(words("launch-command", Words::as_is(command.to_string()))),
        )
        .child(
            ink::copy_button("launch-command-copy", t.says("Copy", "복사"), copied, ink)
                .named(t.says("Copy the command", "명령 복사")),
        )
}

#[cfg(not(target_arch = "wasm32"))]
fn subheading(text: Words, ink: &Ink) -> gpui_kit::Div {
    use gpui_kit::*;
    let id = SharedString::from(text.clone());
    let title = sans(600, 15.).id(id).text_color(ink.ink);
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
            mono(400, 12.)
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
    let mut pages = vec![
        (
            "settings/appearance".into(),
            t.says("Appearance", "모양"),
            SettingsPage::Appearance,
        ),
        (
            "settings/notifications".into(),
            t.says("Notifications", "알림"),
            SettingsPage::Notifications,
        ),
    ];
    #[cfg(not(target_arch = "wasm32"))]
    pages.push((
        "settings/updates".into(),
        t.says("Updates", "업데이트"),
        SettingsPage::Updates,
    ));
    #[cfg(not(target_arch = "wasm32"))]
    pages.push((
        "settings/sessions".into(),
        t.says("Outside sessions", "외부 세션"),
        SettingsPage::Sessions,
    ));
    if lists_devices {
        pages.push((
            "settings/devices".into(),
            t.says("Camera and mic", "카메라와 마이크"),
            SettingsPage::Devices,
        ));
    }
    pages.push((
        "settings/networks".into(),
        t.says("Networks", "네트워크"),
        SettingsPage::Networks,
    ));
    pages.push((
        "settings/about".into(),
        t.says("About", "정보"),
        SettingsPage::About,
    ));
    pages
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

#[derive(gpui_kit::IntoElement)]
struct Labelled {
    words: gpui_kit::Div,
    least: f32,
}

impl gpui_kit::RenderOnce for Labelled {
    fn render(self, window: &mut Window, _: &mut gpui_kit::App) -> impl gpui_kit::IntoElement {
        use gpui_kit::*;
        let least = match crate::shell::layouts::letters_are_large(window) {
            true => self.least,
            false => 0.,
        };
        self.words.flex_1().min_w(px(least))
    }
}

fn labelled(words: gpui_kit::Div) -> Labelled {
    Labelled {
        words,
        least: LABEL,
    }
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
    parted()
        .py(px(16.))
        .border_b_1()
        .border_color(ink.line)
        .child(labelled(
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    sans(500, 14.).child(words(SharedString::from(label.clone()), label.clone())),
                )
                .child(
                    sans(400, 13.)
                        .line_height(px(13. * 1.5))
                        .text_color(ink.muted)
                        .child(words(SharedString::from(format!("{label}/hint")), hint)),
                ),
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
                    sans(500, 14.).child(words(SharedString::from(label.clone()), label.clone())),
                )
                .child(
                    sans(400, 13.)
                        .line_height(px(13. * 1.5))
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
            sans(400, 14.)
                .w(px(120.))
                .text_color(ink.muted)
                .child(words(SharedString::from(key.clone()), key.clone())),
        )
        .child(labelled(
            mono(400, 13.).text_color(ink.muted).flex().child(value),
        ))
}

impl OverlayLayer {
    /// Settings › About: the product, its version and log; and on a
    /// machine whose call picture is Cisco's OpenH264 binary, the switch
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
                            .child(sans(500, 15.).flex_1().min_w_0().truncate().child(words(
                                SharedString::from(format!("settings/session/{id}")),
                                Words::as_is(grant.session.clone()),
                            )))
                            .child(crate::a11y::keyboard(
                                sans(400, 14.)
                                    .id(SharedString::from(format!("settings/revoke/{id}")))
                                    .control(
                                        Role::Button,
                                        t.says(
                                            format!("Revoke {}", grant.session),
                                            format!("{} 권한 취소", grant.session),
                                        ),
                                    )
                                    .underline()
                                    .cursor_pointer()
                                    .text_color(muted)
                                    .hover(move |style| style.text_color(danger))
                                    .on_click(move |_, _, cx| entity.read(cx).revoke(id))
                                    .child(t.says("Revoke", "권한 취소")),
                                ink.ink,
                            )),
                    )
            })
            .collect::<Vec<_>>();
        let read = sessions.read(cx);
        let connect = match read.connect() {
            Ok(connect) => vec![
                below(
                    t.says("Gateway socket", "게이트웨이 소켓"),
                    t.says(
                        "Where the agent reaches the app. It is there while the app runs.",
                        "에이전트가 앱에 닿는 곳입니다. 앱이 실행되는 동안 있습니다.",
                    ),
                    copyable(
                        "sessions/socket",
                        connect.socket,
                        t.says("Copy", "복사"),
                        t.says("Copy the gateway socket", "게이트웨이 소켓 복사"),
                        &ink,
                    ),
                    &ink,
                ),
                below(
                    t.says("Tell the agent", "에이전트에게 알려 주기"),
                    t.says(
                        "Paste this to the agent: where the gateway is, how to ask for access, and every request it can send.",
                        "이것을 에이전트에게 붙여 넣으세요. 게이트웨이 위치, 권한을 요청하는 법, 보낼 수 있는 모든 요청이 들어 있습니다.",
                    ),
                    copyable(
                        "sessions/guide",
                        connect.guide,
                        t.says("Copy instructions", "안내 복사"),
                        t.says(
                            "Copy instructions for the agent",
                            "에이전트에게 줄 안내 복사",
                        ),
                        &ink,
                    ),
                    &ink,
                ),
            ],
            Err(error) => vec![ink::note(
                "sessions/socket",
                noded_client::words::because(
                    "The app could not name its gateway's socket",
                    "앱이 게이트웨이 소켓 위치를 정하지 못했습니다",
                    &error,
                )
                .of(t)
                .clone(),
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
                    sans(500, 14.)
                        .w(px(160.))
                        .flex_shrink_0()
                        .child(words(named, name)),
                )
                .child(labelled(
                    sans(400, 13.)
                        .text_color(muted)
                        .child(words(said_under, said)),
                ))
        };
        let allowed = match rows.is_empty() {
            true => vec![ink::note(
                "sessions-none",
                t.says(
                    "No session is allowed yet. A session you allow shows here, and Revoke stops it from its next request.",
                    "아직 허용한 세션이 없습니다. 허용한 세션은 여기에 보이고, 권한 취소를 누르면 다음 요청부터 막힙니다.",
                ),
                muted,
            )],
            false => rows,
        };
        [
            heading(t.says("Outside sessions", "외부 세션"), &ink),
            ink::note(
                "sessions-intro",
                t.says(
                    "An agent or a script on this computer, such as Claude Code, Codex or one of your own, can open and manage this app's windows and run Spotlight's actions through the app's gateway. It asks first, and you allow it on a card. To act on a network, an agent connects to that network as an account of its own.",
                    "Claude Code, Codex 또는 직접 만든 것처럼 이 컴퓨터의 에이전트나 스크립트가 앱의 게이트웨이를 거쳐 이 앱의 창을 열고 관리하며 Spotlight 동작을 실행할 수 있습니다. 먼저 요청하고, 카드에서 내가 허용합니다. 네트워크에서 일하려면 에이전트가 그 네트워크에 자기 계정으로 연결합니다.",
                ),
                muted,
            )
            .pb(px(12.)),
            subheading(t.says("Connect an agent", "에이전트 연결"), &ink),
        ]
        .into_iter()
        .chain(connect)
        .chain([subheading(t.says("What a session is allowed", "세션에 허용되는 것"), &ink).pt(px(24.))])
        .chain([offered])
        .chain([ink::note(
            "sessions-card",
            t.says(
                "Its card names the session and the right it asks. Allow gives exactly that; Cancel gives nothing.",
                "카드에 세션과 요청한 권한이 적혀 있습니다. 허용하면 정확히 그것만 주고, 취소하면 아무것도 주지 않습니다.",
            ),
            muted,
        )
        .pt(px(8.))])
        .chain([subheading(t.says("Allowed sessions", "허용한 세션"), &ink).pt(px(24.))])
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
            true => t.says(
                format!(
                    "No screen from {network} may use your camera or microphone. One that needs them asks you first, and what you allow is listed here."
                ),
                format!(
                    "카메라나 마이크를 허용한 {network} 화면이 없습니다. 필요한 화면이 먼저 물어보고, 허용하면 여기에 보입니다."
                ),
            ),
            false => t.says(
                format!(
                    "Screens from {network} you have allowed. Remove one and it stops at once, and asks again the next time it needs them."
                ),
                format!(
                    "허용한 {network} 화면입니다. 제거하면 바로 멈추고, 다음에 필요할 때 다시 물어봅니다."
                ),
            ),
        };
        let row = |(view, held): devices::Allowed| {
            let screen = view.screen();
            let id = |part: &str| SharedString::from(format!("devices/{}{part}", view.program));
            let (named, uses, remove) = (id(""), id("/uses"), id("/remove"));
            let label = t.says(format!("Remove {screen}"), format!("{screen} 허용 제거"));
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
                            sans(500, 15.)
                                .truncate()
                                .child(words(named, Words::as_is(screen))),
                        )
                        .child(ink::note(uses, devices::titled(&held).said(t), ink.muted)),
                )
                .child(ink::button_named(
                    remove,
                    t.says("Remove", "제거"),
                    label,
                    ink::Kind::Small,
                    move |_| devices::grants().remove(&view),
                    ink,
                ))
        };
        let head = [
            heading(t.says("Camera and microphone", "카메라와 마이크"), ink),
            ink::note("devices/about", about, ink.muted).pb(px(12.)),
        ];
        head.into_iter()
            .chain(allowed.into_iter().map(row))
            .collect()
    }

    fn about_page(&self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use gpui_kit::*;
        let t = Tongue::of(cx);
        let log = t.says("Log", "로그");
        #[cfg(not(target_arch = "wasm32"))]
        let log = crate::backend::app_log_path()
            .map(|path| copied_line(log, path.display().to_string(), ink));
        #[cfg(target_arch = "wasm32")]
        let log = Some(line(
            log,
            t.says("the browser's console", "브라우저 콘솔"),
            ink,
        ));
        let mut rows = vec![
            heading(t.says("About", "정보"), ink),
            sans(400, 22.)
                .pb(px(12.))
                .child(words("product", Words::as_is("Ducktape"))),
            div().py(px(8.)).child(ink::link_running(
                "about/privacy",
                t.says("Privacy policy", "개인정보 처리방침"),
                |cx| contract::open_web_page(contract::PRIVACY_POLICY, cx),
                false,
                ink,
            )),
            copied_line(t.says("Version", "버전"), crate::version(), ink),
            line(
                t.says("Node contract", "노드 계약"),
                Words::as_is(format!("v{}", noded_client::wire::NODE_CONTRACT)),
                ink,
            ),
        ];
        rows.extend(log);
        let debug = self.states(cx).is_some_and(|states| states.prefs.debug);
        let switch = self.switch(
            "about/debug",
            t.says("Debug mode", "디버그 모드"),
            debug,
            self.on_prefs(move |prefs, cx| prefs.set_debug(!debug, cx)),
            ink,
        );
        rows.push(setting(
            t.says("Debug mode", "디버그 모드"),
            t.says(
                "Shows performance counters, and adds Memory to the account menu: how much memory each part of the app uses.",
                "성능 카운터를 보여 주고, 계정 메뉴에 메모리 항목을 더해 앱의 각 부분이 메모리를 얼마나 쓰는지 보여 줍니다.",
            ),
            switch,
            ink,
        ));
        #[cfg(all(feature = "call", target_os = "linux"))]
        let rows = {
            use crate::backend::openh264;
            let on = self.states(cx).is_some_and(|states| states.prefs.openh264);
            let switch = self.switch(
                "about/openh264",
                t.says("Video calls with H.264", "H.264 영상 통화"),
                on,
                self.on_prefs(move |prefs, cx| prefs.set_openh264(!on, cx)),
                ink,
            );
            rows.push(setting(
                t.says("Video calls with H.264", "H.264 영상 통화"),
                Words::as_is(openh264::ATTRIBUTION),
                switch,
                ink,
            ));
            rows.push(
                sans(400, 13.)
                    .pt(px(8.))
                    .text_color(ink.muted)
                    .child(words(
                        "about/openh264/hint",
                        t.says(
                            "Video in calls uses Cisco's free H.264 codec, downloaded the first time a call sends or shows video. Off: calls are voice only.",
                            "통화 영상에는 Cisco의 무료 H.264 코덱을 쓰며, 통화에서 처음 영상을 보내거나 볼 때 내려받습니다. 끄면 음성 통화만 됩니다.",
                        ),
                    )),
            );
            rows.push(copied_line(
                t.says("H.264 licence", "H.264 라이선스"),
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

    #[gpui_kit::test]
    fn the_launcher_shortcut_field_sets_the_pref_on_enter_and_refuses_a_chord_with_no_key(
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
                    layer.launcher_shortcut.set(text.to_owned(), window, cx);
                    layer.set_launcher_shortcut(cx);
                })
            });
            native.run_until_parked();
        };
        let chosen = |native: &VisualTestContext| {
            app.prefs.read_with(native, |prefs, _| {
                crate::shell::launcher_shortcut::held(prefs.get().launcher_shortcut.as_deref())
                    .map(str::to_owned)
            })
        };
        let refused = |native: &VisualTestContext| {
            layer.read_with(native, |layer, _| layer.launcher_shortcut_refused.clone())
        };
        typed("Ctrl+Alt+K", &mut native);
        assert_eq!(chosen(&native).as_deref(), Some("Ctrl+Alt+K"));
        assert_eq!(refused(&native), None);
        typed("Ctrl+Alt", &mut native);
        assert_eq!(chosen(&native).as_deref(), Some("Ctrl+Alt+K"));
        assert!(refused(&native).is_some(), "a chord with no key was taken");
        typed("", &mut native);
        assert_eq!(chosen(&native), None);
        assert_eq!(refused(&native), None);
    }

    fn settings_window(
        app: &crate::shell::entities::Entities,
        page: SettingsPage,
        native: &mut VisualTestContext,
    ) -> (crate::shell::WindowKey, VisualTestContext) {
        (app.windows).update(native, |windows, cx| windows.open_settings(Some(page), cx));
        native.run_until_parked();
        let settings = crate::shell::WindowKind::View {
            program: crate::ui::layout::SETTINGS,
        };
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
    fn a_shortcut_typed_is_kept_once_its_field_is_left_or_its_window_closed(
        cx: &mut TestAppContext,
    ) {
        use crate::shell::layers::tests::{Seed, frame, open_console};
        use ducktape_host::locale::Tongue;
        let mut seed = Seed::boot();
        seed.prefs.layout = Some(crate::backend::Layout::Headless);
        seed.prefs.launcher_shortcut = None;
        let (app, _, _, mut console) = open_console(seed, cx);
        let (key, mut native) = settings_window(&app, SettingsPage::Appearance, &mut console);
        let typed = |text: &str, native: &mut VisualTestContext| {
            let layer = app.windows.read_with(native, |windows, cx| {
                let panes = windows.root(key, cx).read(cx).panes.clone();
                panes.read(cx).settings(cx).expect("Settings in its pane")
            });
            native.update(|window, cx| {
                layer.update(cx, |layer, cx| {
                    layer.launcher_shortcut.wipe(window, cx);
                    layer.launcher_shortcut.focus(window, cx);
                })
            });
            frame(native);
            native.simulate_input(text);
        };
        let kept = |cx: &VisualTestContext| {
            app.prefs
                .read_with(cx, |prefs, _| prefs.get().launcher_shortcut.clone())
        };
        let said = |cx: &VisualTestContext| {
            let toast = app.toast.read_with(cx, |toast, _| toast.passing().clone());
            toast.of(Tongue::English).to_string()
        };
        typed("Ctrl+Alt+K", &mut native);
        assert_eq!(kept(&native), None, "kept before it was typed out");
        native.simulate_keystrokes("tab");
        frame(&mut native);
        native.run_until_parked();
        assert_eq!(kept(&native).as_deref(), Some("Ctrl+Alt+K"));
        assert_eq!(said(&native), "The launcher shortcut is now Ctrl+Alt+K.");

        typed("Ctrl+Alt+J", &mut native);
        native.update(|window, _| window.remove_window());
        console.run_until_parked();
        assert_eq!(kept(&console).as_deref(), Some("Ctrl+Alt+J"));
        assert_eq!(said(&console), "The launcher shortcut is now Ctrl+Alt+J.");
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
            layer.read_with(native, |layer, _| layer.view_memory_refused)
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

    /// A device whose person was never asked, and how often a press asked them.
    #[derive(Default)]
    struct Unasked(Arc<AtomicUsize>);

    impl push::Device for Unasked {
        fn kind(&self) -> push::Kind {
            push::Kind::Browser
        }

        fn address(&self, _: push::RelayAt) -> rt::Fut<'static, Option<push::Address>> {
            Box::pin(std::future::ready(None))
        }

        fn allowed(&self) -> push::Allowed {
            push::Allowed::Unasked
        }

        fn moved(&self) -> async_channel::Receiver<()> {
            async_channel::bounded(1).1
        }

        fn items(&self) -> push::Kept {
            Arc::new(push::Secrets)
        }

        fn reads_unwoken(&self) -> bool {
            false
        }

        fn show(&self, _: push::Woken) {}

        fn allow(&self) -> Option<Box<dyn Fn()>> {
            let asked = self.0.clone();
            Some(Box::new(move || {
                asked.fetch_add(1, Ordering::Relaxed);
            }))
        }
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
    fn the_notifications_page_says_once_that_a_browser_allows_none_and_asks_from_there(
        cx: &mut TestAppContext,
    ) {
        cx.executor().allow_parking();
        let (app, _, view, mut native) = crate::shell::panes_tests::console(cx);
        let page = Overlay::Settings(SettingsPage::Notifications);
        let drawn = |native: &mut VisualTestContext| {
            let nodes = native.update(crate::shell::panes_tests::draw);
            nodes.as_array().unwrap().clone()
        };
        let said = |nodes: &[serde_json::Value], id: &str| {
            let id = format!("console:{id}");
            let node = nodes.iter().find(|node| node["id"] == *id)?;
            let words = node.get("value").unwrap_or(&node["name"]);
            words.as_str().map(str::to_owned)
        };
        crate::shell::layers::tests::show(&view, Some(page), &mut native);
        assert_eq!(
            said(&drawn(&mut native), "While Ducktape is closed"),
            None,
            "a desk that takes no pushes says something of them"
        );
        crate::shell::layers::tests::show(&view, None, &mut native);

        let device = Unasked::default();
        let asked = device.0.clone();
        let known = KnownState::reached(vec![RecentEndpoint {
            url: "http://127.0.0.1:1".into(),
            network: "away".into(),
            genesis: Some([11; 32]),
            ..RecentEndpoint::default()
        }]);
        native.update(|_, cx| {
            app.known.update(cx, |entity, cx| entity.seed(known, cx));
            let shared = Shared::clone(&app);
            let registrar = push::Registrar::start(shared, Arc::new(device), cx);
            cx.set_global(push::Registered(registrar));
        });
        crate::shell::layers::tests::show(&view, Some(page), &mut native);
        let nodes = drawn(&mut native);
        assert_eq!(
            said(&nodes, "While Ducktape is closed").as_deref(),
            Some("While Ducktape is closed")
        );
        let title = "This browser has not allowed Ducktape notifications yet";
        assert_eq!(said(&nodes, title).as_deref(), Some(title));
        assert_eq!(
            said(&nodes, "away"),
            None,
            "a network says of itself what the browser refuses"
        );
        native.update(|window, cx| {
            use crate::shell::layers::tests;
            use ducktape_host::ax::{natives, shown};
            let press = "notify/closed/allow";
            let below = tests::native(None, press, window, cx)
                .borrow()
                .shown
                .clone();
            let over = below.clip(window).center();
            shown::wheel(over, below.toward(window), window, cx);
            let press = tests::native(None, press, window, cx);
            natives::press(&press, "click", window, cx).unwrap_or_else(|(_, why)| panic!("{why}"));
        });
        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }
}
