//! Settings, in a dialog over the desk (the Settings board): this device's
//! own pages, and the views that hold the account's and this node's, each
//! drawn in the page area as a pane draws it.

use super::super::super::ink::{self, Ink, mono, sans, words};
use super::super::Inset;
use super::super::fields::TextField;
use super::{DIALOG_EDGE, OverlayLayer, dialog_fit, scrim};
use crate::a11y::Control as _;
use crate::shell::entities::{Overlay, Overlays, Prefs, SettingsPage, Slice};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Context, Window};
use std::cell::Cell;
use std::rc::Rc;

mod halo;

type Pick = Rc<dyn Fn(&mut App)>;

#[derive(Default)]
pub(super) struct Page {
    scroll: gpui_kit::ScrollHandle,
    rows: Vec<gpui_kit::FocusHandle>,
    held: Rc<Cell<Option<usize>>>,
}

const WIDE: f32 = 760.;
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

fn size_of(window: &Window) -> (f32, f32) {
    let size = window.viewport_size();
    (size.width.into(), size.height.into())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Kept {
    app: crate::shell::entities::Entities,
    prefs: Option<serde_json::Value>,
    asking: std::collections::BTreeSet<String>,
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
            crate::backend::edit_prefs(|now| *now = prefs);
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
        let pages = self.pages(cx);
        let at = pages
            .iter()
            .position(|(_, _, page, _)| *page == shown)
            .unwrap_or_default();
        let stop = self.stop("settings-nav", cx);
        let mut nav: Vec<AnyElement> = Vec::new();
        let mut eyebrow = "";
        for (id, label, page, group) in pages.iter().cloned() {
            if group != eyebrow {
                eyebrow = group;
                let above = match nav.is_empty() {
                    true => design::spacing::LG,
                    false => design::spacing::XL,
                };
                let head = sans(600, design::type_scale::CAPTION as f32)
                    .px(px(14.))
                    .pt(px(above as f32))
                    .pb(px(design::spacing::XS as f32))
                    .text_color(ink.muted);
                nav.push(match group.is_empty() {
                    true => head.into_any_element(),
                    false => head
                        .id(format!("settings-group/{group}"))
                        .control(Role::Heading, group)
                        .aria_level(2)
                        .child(group.to_uppercase())
                        .into_any_element(),
                });
            }
            let (overlays, net) = (self.overlays.clone(), self.net.clone());
            let on = shown == page;
            nav.push(
                crate::a11y::roving_item(
                    sans(400, 14.)
                        .id(id)
                        .control(Role::Tab, label.clone())
                        .aria_selected(on)
                        .px(px(14.))
                        .py(px(8.))
                        .cursor_pointer()
                        .text_color(match on {
                            true => ink.ink,
                            false => ink.muted,
                        })
                        .when(on, |row| row.bg(ink.surface))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, _, cx| Overlays::open_page(&overlays, page, &net, cx))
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
            SettingsPage::About => self.about_page(&ink, cx),
            SettingsPage::View { .. } => Vec::new(),
        };
        let hosted = self.hosted_page(shown, cx);
        let page = &mut self.settings_rows;
        while page.rows.len() < rows.len() {
            page.rows.push(cx.focus_handle().tab_stop(false));
        }
        let held = {
            let (handles, held) = (page.rows[..rows.len()].to_vec(), page.held.clone());
            let scroll = page.scroll.clone();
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
                        let (.., by) = placed(size_of(window), this.inset(window, cx), by);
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
        let (picked, picked_net) = (self.overlays.clone(), self.net.clone());
        let body = div()
            .id("settings-body")
            .flex_1()
            .min_h_0()
            .flex()
            .text_size(px(ink::fit(14.)))
            .child(held)
            .child(
                crate::a11y::roving(
                    div()
                        .id("settings-nav")
                        .control(Role::TabList, "Settings pages"),
                    &stop,
                    accesskit::Orientation::Vertical,
                    [at, pages.len()],
                    move |to, _, cx| Overlays::open_page(&picked, pages[to].2, &picked_net, cx),
                )
                .w(px(180.))
                .h_full()
                .flex_shrink_0()
                .px(px(8.))
                .py(px(12.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .border_r_1()
                .border_color(ink.line)
                .children(nav),
            )
            .child(match hosted {
                Some(hosted) => hosted,
                None => div()
                    .id("settings-page")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&page.scroll)
                    .px(px(32.))
                    .py(px(24.))
                    .children(rows)
                    .into_any_element(),
            });
        let shut = self.overlays.clone();
        let surface = ink.surface;
        let inset = self.inset(window, cx);
        let (top, tall, by) = placed(size_of(window), inset, self.settings_moved.by);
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
                        size_of(window),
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
            .child(sans(500, 13.).child("Settings"))
            .child(crate::a11y::keyboard(
                div()
                    .id("settings-close")
                    .control(Role::Button, "Close settings")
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
            "Settings",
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

    fn pages(
        &self,
        cx: &App,
    ) -> Vec<(
        gpui_kit::SharedString,
        gpui_kit::SharedString,
        SettingsPage,
        &'static str,
    )> {
        let states = self.states(cx);
        let roles = states.as_ref().and_then(|states| states.roles.clone());
        let rows = states.map(|states| states.rows).unwrap_or_default();
        let bound = |role| {
            let program = crate::runtime::intern(roles.as_ref()?.bound(role).ok()?);
            let row = rows
                .iter()
                .find(|row| row.program == program && row.ships == crate::runtime::Ships::View)?;
            Some(row.program)
        };
        let (account, node) = (bound(abi::role::PROGRAMS), bound(abi::role::VALIDATORS));
        let view = |program, route| SettingsPage::View { program, route };
        let device = "This device";
        let mut pages = vec![
            (
                "settings/appearance".into(),
                "Appearance".into(),
                SettingsPage::Appearance,
                device,
            ),
            (
                "settings/notifications".into(),
                "Notifications".into(),
                SettingsPage::Notifications,
                device,
            ),
        ];
        #[cfg(not(target_arch = "wasm32"))]
        pages.push((
            "settings/updates".into(),
            "Updates".into(),
            SettingsPage::Updates,
            device,
        ));
        #[cfg(not(target_arch = "wasm32"))]
        pages.push((
            "settings/sessions".into(),
            "Outside sessions".into(),
            SettingsPage::Sessions,
            device,
        ));
        if let Some(program) = account {
            for (id, label, route) in [
                ("settings/profile", "Profile and keys", "account"),
                ("settings/agents", "My agents", "agents"),
                ("settings/policies", "Policies and invites", "policies"),
            ] {
                pages.push((
                    id.into(),
                    label.into(),
                    view(program, Some(route)),
                    "Account",
                ));
            }
        }
        let grouped = rows.iter().filter(|row| {
            let ships_a_view = row.ships == crate::runtime::Ships::View;
            row.in_settings() && ships_a_view && Some(row.program) != account
        });
        for row in grouped {
            let id = format!("settings/view/{}", crate::runtime::slug(row.program));
            let label = row.label.clone().into();
            pages.push((id.into(), label, view(row.program, None), "Account"));
        }
        pages.push((
            "settings/networks".into(),
            "Networks".into(),
            SettingsPage::Networks,
            "Network",
        ));
        if let Some(program) = node {
            pages.push((
                "settings/this-node".into(),
                "This node".into(),
                view(program, Some("here")),
                "Network",
            ));
        }
        pages.push((
            "settings/about".into(),
            "About".into(),
            SettingsPage::About,
            "",
        ));
        pages
    }

    fn hosted_page(
        &mut self,
        shown: SettingsPage,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::AnyElement> {
        use gpui_kit::*;
        if !matches!(shown, SettingsPage::View { .. }) {
            return None;
        }
        let (hosted, seat) = self.drawn.read(cx).get().hosted.clone()?;
        let followed = self.hosted_seat.as_ref().map(|(instance, _)| *instance);
        if let Some(seat) = &seat
            && followed != Some(hosted.instance)
        {
            seat.update(cx, |seat, cx| seat.set_keys_free(true, cx));
            let following = cx.observe(seat, |_, _, cx| cx.notify());
            self.hosted_seat = Some((hosted.instance, following));
        }
        let overlays = self.overlays.clone();
        let measure = canvas(
            move |bounds, window, cx| {
                let body = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let hosted = overlays.read(cx).hosted();
                if hosted.is_some_and(|hosted| hosted.body != Some(body)) {
                    window.on_next_frame(move |_, cx| {
                        overlays.update(cx, |overlays, cx| overlays.measured_hosted(body, cx))
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let drawn = seat.map(|seat| super::super::panes::seat_element(&seat, cx));
        Some(
            div()
                .id("settings-page")
                .flex_1()
                .min_w_0()
                .h_full()
                .relative()
                .child(measure)
                .children(drawn)
                .into_any_element(),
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
        ink: &Ink,
        cx: &gpui_kit::App,
    ) -> Vec<gpui_kit::Div> {
        use design::look::{Accent, Contrast, Emphasis, Greys, Preset};
        use ducktape_host::theme::hsla;
        use gpui_kit::SharedString;
        let dark = gpui_kit::component::Theme::global(cx).is_dark();
        let presets = [
            Preset::Original,
            Preset::Quiet,
            Preset::Paper,
            Preset::Console,
            Preset::Tiles,
        ];
        let preset_choices = presets.map(|preset| {
            (
                SharedString::from(preset.name()),
                look.preset == preset,
                self.pick_look(design::Look { preset, ..look }),
            )
        });
        let preset_swatches = presets.map(|preset| Some(hsla(preset.palette(dark).accent)));
        let colours = self.segmented_with(
            "look/preset",
            "Colours",
            preset_choices,
            preset_swatches,
            ink,
            cx,
        );
        let accents = [
            ("Default", Accent::Preset),
            ("Ink", Accent::Ink),
            ("Indigo", Accent::Indigo),
            ("Terracotta", Accent::Terracotta),
            ("Green", Accent::Green),
            ("Blue", Accent::Blue),
            ("Purple", Accent::Purple),
        ];
        let preset_accent = look.preset.palette(dark).accent;
        let ink_accent = look.palette(dark).foreground;
        let accent_swatches = accents.map(|(_, accent)| {
            let colour = match accent {
                Accent::Preset => preset_accent,
                Accent::Ink => ink_accent,
                _ => accent.color(dark).unwrap_or(preset_accent),
            };
            Some(hsla(colour))
        });
        let accent_choices = accents.map(|(label, accent)| {
            (
                SharedString::from(label),
                look.accent == accent,
                self.pick_look(design::Look { accent, ..look }),
            )
        });
        let accent = self.segmented_with(
            "look/accent",
            "Accent",
            accent_choices,
            accent_swatches,
            ink,
            cx,
        );
        let greys = [
            ("Warm", Greys::Warm),
            ("Neutral", Greys::Neutral),
            ("Cool", Greys::Cool),
        ]
        .map(|(label, greys)| {
            (
                SharedString::from(label),
                look.greys == greys,
                self.pick_look(design::Look { greys, ..look }),
            )
        });
        let greys = self.segmented("look/greys", "Greys", greys, ink, cx);
        let contrast = [
            ("Soft", Contrast::Soft),
            ("Standard", Contrast::Standard),
            ("Crisp", Contrast::Crisp),
        ]
        .map(|(label, contrast)| {
            (
                SharedString::from(label),
                look.contrast == contrast,
                self.pick_look(design::Look { contrast, ..look }),
            )
        });
        let contrast = self.segmented("look/contrast", "Contrast", contrast, ink, cx);
        let emphasis = [("Regular", Emphasis::Regular), ("Medium", Emphasis::Medium)].map(
            |(label, emphasis)| {
                (
                    SharedString::from(label),
                    look.emphasis == emphasis,
                    self.pick_look(design::Look { emphasis, ..look }),
                )
            },
        );
        let emphasis = self.segmented("look/emphasis", "Emphasis", emphasis, ink, cx);
        let is_original = look == design::Look::default();
        let reset = self.pick_look(design::Look::default());
        let reset = ink::button(
            "look/reset",
            "Reset to Original",
            ink::Kind::Small,
            move |cx| reset(cx),
            is_original,
            ink,
        );
        vec![
            setting_below(
                "Colours",
                "The look every window and program is drawn in.",
                colours,
                ink,
            ),
            setting_below(
                "Accent",
                "The colour of what is chosen, links and the main button.",
                accent,
                ink,
            ),
            setting(
                "Greys",
                "The tint of backgrounds, lines and text.",
                greys,
                ink,
            ),
            setting(
                "Contrast",
                "How far secondary text and lines stand from the page.",
                contrast,
                ink,
            ),
            setting(
                "Emphasis",
                "The weight of unread rooms and section names.",
                emphasis,
                ink,
            ),
            setting("Reset", "Back to the original look.", reset, ink),
        ]
    }

    pub(super) fn set_launcher_shortcut(&mut self, cx: &mut Context<Self>) {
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
        if self.launcher_shortcut_refused.is_none() {
            let chosen = crate::shell::launcher_shortcut::chosen(chord.as_deref());
            self.prefs
                .update(cx, |prefs, cx| prefs.set_launcher_shortcut(chosen, cx));
        }
        cx.notify();
    }

    pub(super) fn set_view_memory(&mut self, cx: &mut Context<Self>) {
        let typed = self.view_memory.state.read(cx).value().to_string();
        match ducktape_host::session::view_bytes_typed(&typed) {
            Ok(bytes) => {
                self.view_memory_refused = None;
                self.prefs
                    .update(cx, |prefs, cx| prefs.set_view_bytes(bytes, cx));
            }
            Err(refused) => self.view_memory_refused = Some(refused),
        }
        cx.notify();
    }

    fn view_memory_field(&self, ink: &Ink, window: &Window, cx: &gpui_kit::App) -> gpui_kit::Div {
        use gpui_kit::*;
        let refused = self.view_memory_refused;
        let input = self.view_memory.input(
            "view-memory",
            TextField {
                label: "View memory, MiB".into(),
                private: false,
                error: refused.map(str::to_owned),
                size: 13.,
            },
            cx,
        );
        let focused = self.view_memory.focused(window, cx);
        let border = match refused {
            Some(_) => ink.danger,
            None => ink.field,
        };
        div()
            .w(px(220.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                ink::field_box(input, focused, border, 32., ink)
                    .font_family(super::super::super::theme::FAMILY_MONO),
            )
            .children(
                refused.map(|refused| ink::alert("view-memory-refused", refused.to_owned(), ink)),
            )
    }

    fn launcher_shortcut_field(
        &self,
        ink: &Ink,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Div {
        use gpui_kit::*;
        let refused = self.launcher_shortcut_refused.clone();
        let input = self.launcher_shortcut.input(
            "launcher-shortcut",
            TextField {
                label: "Launcher shortcut".into(),
                private: false,
                error: refused.clone(),
                size: 13.,
            },
            cx,
        );
        let focused = self.launcher_shortcut.focused(window, cx);
        let border = match refused {
            Some(_) => ink.danger,
            None => ink.field,
        };
        div()
            .w(px(220.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                ink::field_box(input, focused, border, 32., ink)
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
        let (appearance, layout, motion, look, every_window) = {
            let prefs = &states.prefs;
            (
                prefs.appearance,
                prefs.layout_or_default(),
                prefs.motion,
                prefs.look,
                prefs.text_size,
            )
        };
        let tune = self.look_rows(look, ink, cx);
        let headless = layout == Layout::Headless;
        let theme = self.segmented(
            "theme",
            "Theme",
            [
                ("Light", Appearance::Light),
                ("Dark", Appearance::Dark),
                ("System", Appearance::System),
            ]
            .map(|(label, mode)| {
                (
                    label.into(),
                    appearance == mode,
                    self.on_prefs(move |prefs, cx| prefs.set_appearance(mode, cx)),
                )
            }),
            ink,
            cx,
        );
        let layout = self.segmented(
            "layout",
            "Layout",
            [
                ("Menu bar", Layout::MenuBar),
                ("Sidebar", Layout::Sidebar),
                ("Separate windows", Layout::Headless),
            ]
            .map(|(label, pick)| {
                (
                    label.into(),
                    layout == pick,
                    self.on_prefs(move |prefs, cx| prefs.set_layout(pick, cx)),
                )
            }),
            ink,
            cx,
        );
        let text_size = self.segmented(
            "text-size",
            "Text size",
            ducktape_host::session::DYNAMIC_TYPE_BODY.map(|points| {
                let size = ducktape_host::session::TextSize::of_points(Some(points));
                (
                    points.to_string().into(),
                    size == every_window,
                    self.on_prefs(move |prefs, cx| prefs.set_text_size(size, cx)),
                )
            }),
            ink,
            cx,
        );
        let motion = self.switch(
            "motion",
            "Moving figures",
            motion,
            self.on_prefs(move |prefs, cx| prefs.set_motion(!motion, cx)),
            ink,
        );
        let layout_hint = match headless {
            true => {
                "Headless: no main window. Each program opens in a window of its own; the launcher finds one from anywhere."
            }
            false => {
                "Where the programs and their open windows are listed: across the top, or down the side."
            }
        };
        let mut page = vec![
            heading("Appearance", ink),
            setting(
                "Theme",
                "Follows the system unless you pick one.",
                theme,
                ink,
            ),
        ];
        page.push(setting_below(
            "Text size",
            "Every window's text, in points. View › Larger Text and Smaller Text size the window in front on its own; Default Text Size brings it back to this.",
            text_size,
            ink,
        ));
        page.extend(tune);
        page.push(setting("Layout", layout_hint, layout, ink));
        if headless {
            page.push(setting(
                "Launcher shortcut",
                "A key that calls up the launcher while another app is in front. Type one, like Ctrl+Alt+Space, and press Enter; empty takes no key.",
                self.launcher_shortcut_field(ink, window, cx),
                ink,
            ));
            #[cfg(not(any(target_os = "macos", target_arch = "wasm32")))]
            page.push(setting_below(
                "Your own key binder",
                "Or bind a key to this command in your desktop's keyboard settings: run while Ducktape is open, it calls up the launcher.",
                launch_command(ink),
                ink,
            ));
        }
        page.extend([
            setting(
                "Moving figures",
                "The drawings in characters turn slowly, and the node's dot breathes while it reconnects or is away. Off keeps them still.",
                motion,
                ink,
            ),
        ]);
        let shown_web_links = self.states(cx).map(|states| states.prefs.web_links);
        if let Some(chosen) = shown_web_links.filter(|_| !cfg!(target_arch = "wasm32")) {
            let web_links = self.web_links_choice(chosen, ink, cx);
            page.push(setting(
                "Open web links in",
                "ducktape opens a web page in its own Browser tab; My browser hands it to your system's browser, where saved passwords and Google sign-in work. duck:// links always open in ducktape, and a model account's sign-in always opens in your system's browser.",
                web_links,
                ink,
            ));
        }
        let device_most =
            ducktape_host::session::view_mib(ducktape_host::backend::device_view_bytes());
        page.push(setting(
            "View memory",
            format!(
                "The most one program's view may hold, in MiB. Empty is the most this device allows, {device_most} MiB. A view opened after a change uses it; one open now keeps its own until it opens again."
            ),
            self.view_memory_field(ink, window, cx),
            ink,
        ));
        page
    }

    fn web_links_choice(
        &mut self,
        chosen: crate::backend::WebLinks,
        ink: &Ink,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        use crate::backend::WebLinks;
        self.segmented(
            "web_links",
            "Open web links in",
            [
                ("ducktape", WebLinks::Ducktape),
                ("My browser", WebLinks::SystemBrowser),
            ]
            .map(|(label, pick)| {
                (
                    label.into(),
                    chosen == pick,
                    self.on_prefs(move |prefs, cx| prefs.set_web_links(pick, cx)),
                )
            }),
            ink,
            cx,
        )
    }

    fn notifications_page(&mut self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use crate::runtime::notify::{self, Permission};
        use gpui_kit::*;
        let ink = *ink;
        let Some(states) = self.states(cx) else {
            return Vec::new();
        };
        let settings = states.prefs.notify.clone();
        let banners = self.switch(
            "notify/banners",
            "Desktop banners",
            settings.banners,
            self.on_prefs({
                let on = settings.banners;
                move |prefs, cx| prefs.set_notify_banners(!on, cx)
            }),
            &ink,
        );
        let front = self.segmented(
            "notify/front",
            "While Ducktape is in front",
            [("Show", true), ("Hide", false)].map(|(label, show)| {
                (
                    label.into(),
                    settings.in_front == show,
                    self.on_prefs(move |prefs, cx| prefs.set_notify_in_front(show, cx)),
                )
            }),
            &ink,
            cx,
        );
        let now = notify::wall();
        let listed: Vec<_> = states
            .rows
            .iter()
            .filter(|row| row.ships == crate::runtime::Ships::View)
            .cloned()
            .collect();
        let views: Vec<_> = listed
            .into_iter()
            .map(|row| {
                let program = row.program;
                let at = crate::runtime::slug(program);
                let name = super::super::tab_label(&row);
                let chosen = settings.views.get(program).copied();
                let week = self.notifications.read(cx).this_week(program, now);
                let hint = match week {
                    0 => "None yet".to_owned(),
                    week => format!("{week} this week"),
                };
                let control = self.segmented(
                    &format!("notify/view/{at}"),
                    &format!("{name} notifications"),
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
                        (permission.word().into(), chosen == Some(permission), pick)
                    }),
                    &ink,
                    cx,
                );
                div()
                    .flex()
                    .items_center()
                    .gap(px(24.))
                    .py(px(10.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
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
                    )
                    .child(div().flex_shrink_0().child(control))
            })
            .collect();
        [
            heading("Notifications", &ink),
            ink::note(
                "notifications-intro",
                "On this device. Views ask; Ducktape decides what reaches the screen.",
                ink.muted,
            )
            .pb(px(12.))
            .border_b_1()
            .border_color(ink.line),
            setting(
                "Desktop banners",
                "Off keeps everything in Notifications, silently.",
                banners,
                &ink,
            ),
            setting(
                "While Ducktape is in front",
                "Banners for a window you are looking at never show.",
                front,
                &ink,
            ),
            mono(400, 12.)
                .text_color(ink.muted)
                .pt(px(24.))
                .pb(px(8.))
                .border_b_1()
                .border_color(ink.line)
                .child(words("views", "Views")),
        ]
        .into_iter()
        .chain(views)
        .collect()
    }

    fn switch(
        &self,
        id: &'static str,
        name: &'static str,
        on: bool,
        flip: Pick,
        ink: &Ink,
    ) -> gpui_kit::AnyElement {
        ink::switch(id, name, on, move |cx| flip(cx), ink)
    }

    fn segmented<const N: usize>(
        &mut self,
        id: &str,
        name: &str,
        choices: [(gpui_kit::SharedString, bool, Pick); N],
        ink: &Ink,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        self.segmented_with(id, name, choices, [None; N], ink, cx)
    }

    fn segmented_with<const N: usize>(
        &mut self,
        id: &str,
        name: &str,
        choices: [(gpui_kit::SharedString, bool, Pick); N],
        swatches: [Option<gpui_kit::Hsla>; N],
        ink: &Ink,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        use gpui_kit::*;
        let line = ink.strong;
        let stop = self.stop(id, cx);
        let chosen = choices
            .iter()
            .position(|(_, on, _)| *on)
            .unwrap_or_default();
        let mut picks = Vec::with_capacity(N);
        let choices = choices.map(|(label, on, pick)| {
            picks.push(pick);
            (label, on)
        });
        let picks = Rc::new(picks);
        let arrows = picks.clone();
        let chips = swatches.iter().any(Option::is_some);
        crate::a11y::roving(
            div()
                .id(SharedString::from(id.to_owned()))
                .control(Role::RadioGroup, SharedString::from(name.to_owned())),
            &stop,
            accesskit::Orientation::Horizontal,
            [chosen, N],
            move |to, _, cx| arrows[to](cx),
        )
        .flex()
        .when(chips, |group| group.w_full().flex_wrap().gap(px(6.)))
        .when(!chips, |group| group.border_1().border_color(line))
        .children(choices.into_iter().zip(swatches).enumerate().map(
            |(nth, ((label, on), swatch))| {
                let picks = picks.clone();
                crate::a11y::roving_item(
                    sans(if on { 500 } else { 400 }, 13.)
                        .id(SharedString::from(format!("{id}/{label}")))
                        .control(Role::RadioButton, label.clone())
                        .aria_toggled(on.into())
                        .h(px(ink::tall(26.)))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .text_color(match on {
                            true => ink.ink,
                            false => ink.muted,
                        })
                        .when(chips, |cell| cell.border_1().border_color(line))
                        .when(!chips && nth > 0, |cell| {
                            cell.border_l_1().border_color(line)
                        })
                        .when(on, |cell| cell.bg(ink.surface))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, _, cx| picks[nth](cx))
                        .when_some(swatch, |cell, colour| {
                            cell.gap(px(6.))
                                .child(div().size(px(10.)).rounded_full().bg(colour))
                        })
                        .child(label),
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
        let mut rows = vec![
            heading("Updates", ink),
            line("Version", crate::update::version(), ink),
        ];
        let status = |said: String, bar: Option<(f32, String)>| {
            div()
                .flex()
                .items_center()
                .gap(px(24.))
                .py(px(16.))
                .border_b_1()
                .border_color(ink.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(sans(500, 14.).child(words("Status", "Status")))
                        .child(
                            sans(400, 13.)
                                .line_height(px(13. * 1.5))
                                .text_color(ink.muted)
                                .child(words("Status/value", said)),
                        )
                        .when_some(bar, |column, (fraction, said)| {
                            column
                                .child(
                                    div().mt(px(4.)).h(px(4.)).w_full().bg(ink.line).child(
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
                )
        };
        let shown = match crate::update::updates() {
            Updates::Here(shown) => shown,
            Updates::Off => {
                rows.push(status(
                    "Off: this copy is not an installed one".into(),
                    None,
                ));
                return rows;
            }
            Updates::Elsewhere => {
                rows.push(status(
                    "Another running Ducktape updates this install".into(),
                    None,
                ));
                return rows;
            }
        };
        let channel = self.segmented(
            "updates/channel",
            "Channel",
            Channel::ALL.map(|channel| {
                let label = match channel {
                    Channel::Stable => "Stable",
                    Channel::Nightly => "Nightly",
                    Channel::Development => "Development",
                };
                let pick: Pick = Rc::new(move |cx| {
                    crate::update::choose(channel);
                    cx.refresh_windows();
                });
                (label.into(), shown.channel == channel, pick)
            }),
            ink,
            cx,
        );
        let on = shown.automatic;
        let automatic = self.switch(
            "updates/automatic",
            "Update automatically",
            on,
            Rc::new(move |cx| {
                crate::update::automate(!on);
                cx.refresh_windows();
            }),
            ink,
        );
        let button = |id: &'static str, label: &'static str| {
            sans(500, 14.)
                .id(id)
                .control(Role::Button, label)
                .px(px(12.))
                .py(px(6.))
                .border_1()
                .border_color(ink.ink)
                .cursor_pointer()
                .child(label)
        };
        let windows = self.app.windows.clone();
        let restart = crate::a11y::keyboard(
            button("updates/restart", "Restart to update").on_click(move |_, _, cx| {
                if crate::update::restart().is_ok() {
                    windows.update(cx, |windows, cx| windows.quit(cx));
                }
            }),
            ink.ink,
        );
        let update_now = crate::a11y::keyboard(
            button("updates/now", "Update now").on_click(|_, _, _| crate::update::update_now()),
            ink.ink,
        );
        let check = match shown.checking {
            true => crate::a11y::Patch::default()
                .busy()
                .disabled()
                .on(crate::a11y::keyboard(
                    button("updates/check", "Checking…")
                        .cursor_default()
                        .opacity(0.3),
                    ink.ink,
                )),
            false => crate::a11y::keyboard(
                button("updates/check", "Check now").on_click(|_, _, cx| {
                    crate::update::check_now();
                    cx.refresh_windows();
                }),
                ink.ink,
            ),
        };
        let said = match shown.checked {
            Some(checked) => format!("{} · {checked}", shown.status),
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
            status(said, bar)
                .when(!downloading, |row| {
                    row.child(div().flex_shrink_0().child(check))
                })
                .when(shown.restart, |row| {
                    row.child(div().flex_shrink_0().child(restart))
                })
                .when(shown.update_now, |row| {
                    row.child(div().flex_shrink_0().child(update_now))
                }),
        );
        rows.push(setting(
            "Channel",
            "Stable follows each release; Development is the newest work, built as it lands.",
            channel,
            ink,
        ));
        rows.push(setting(
            "Update automatically",
            "Off still checks and says what is newer, and downloads or installs nothing until you press Update now.",
            automatic,
            ink,
        ));
        if let Some(size) = shown.download_size {
            rows.push(line("Download size", size, ink));
        }
        rows
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn sessions_page(&self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use gpui_kit::*;
        let ink = *ink;
        let (muted, danger) = (ink.muted, ink.danger);
        let sessions = self.app.sessions.clone();
        let rows = (sessions.read(cx).granted().into_iter()).map(|grant| {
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
                        .child(
                            sans(500, 15.)
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(grant.session.clone()),
                        )
                        .child(mono(400, 13.).text_color(muted).child(grant.chain.clone()))
                        .child(crate::a11y::keyboard(
                            sans(400, 14.)
                                .id(SharedString::from(format!("settings/revoke/{id}")))
                                .control(
                                    Role::Button,
                                    SharedString::from(format!("Revoke {}", grant.session)),
                                )
                                .underline()
                                .cursor_pointer()
                                .text_color(muted)
                                .hover(move |style| style.text_color(danger))
                                .on_click(move |_, _, cx| entity.read(cx).revoke(id))
                                .child("Revoke"),
                            ink.ink,
                        )),
                )
                .child(sans(400, 13.).text_color(muted).child(grant.rights.clone()))
        });
        [
            heading("Outside sessions", &ink),
            ink::note("sessions-intro", "Sessions on this device you let use the app through its gateway. Revoking one stops it from its next request.", muted)
                .pb(px(12.)),
        ]
        .into_iter()
        .chain(rows)
        .collect()
    }

    fn quickchat_agent_field(&mut self, ink: &Ink, cx: &gpui_kit::App) -> gpui_kit::Div {
        use gpui_kit::*;
        let Some(states) = self.states(cx) else {
            return div();
        };
        let chain = states.session.chain.clone();
        let chosen = states.prefs.quickchat_agents.of(&chain);
        let answering = (states.account.answering_agents.clone())
            .filter(|answering| answering.network == states.account_network)
            .map(|answering| answering.read);
        let control = match answering {
            None => ink::note(
                "settings/quickchat-agent/reading",
                "Reading the agents that answer you…",
                ink.muted,
            )
            .into_any_element(),
            Some(Err(why)) => ink::note(
                "settings/quickchat-agent/unread",
                format!("The agents that answer you could not be read: {why}"),
                ink.danger,
            )
            .into_any_element(),
            Some(Ok(agents)) if agents.is_empty() => ink::note(
                "settings/quickchat-agent/none",
                "No agent on this network answers you yet.",
                ink.muted,
            )
            .into_any_element(),
            Some(Ok(agents)) => self
                .agent_choices(&chain, agents, chosen, ink, cx)
                .into_any_element(),
        };
        setting_below(
            "Quickchat agent",
            "New quickchats on this network open with this agent. Only agents that answer you are listed.",
            control,
            ink,
        )
    }

    fn agent_choices(
        &mut self,
        chain: &str,
        agents: Vec<ducktape_host::backend::AnsweringAgent>,
        chosen: Option<u64>,
        ink: &Ink,
        cx: &gpui_kit::App,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        use gpui_kit::*;
        let id = "settings/quickchat-agent";
        let ink = *ink;
        let stop = self.stop(id, cx);
        let at = (agents.iter())
            .position(|agent| Some(agent.number) == chosen)
            .unwrap_or_default();
        let picks: Rc<Vec<Pick>> = Rc::new(
            (agents.iter())
                .map(|agent| {
                    let (chain, number) = (chain.to_owned(), agent.number);
                    self.on_prefs(move |prefs, cx| prefs.set_quickchat_agent(&chain, number, cx))
                })
                .collect(),
        );
        let arrows = picks.clone();
        let count = agents.len();
        crate::a11y::roving(
            div().id(id).control(Role::RadioGroup, "Quickchat agent"),
            &stop,
            accesskit::Orientation::Vertical,
            [at, count],
            move |to, _, cx| arrows[to](cx),
        )
        .flex()
        .flex_col()
        .border_1()
        .border_color(ink.strong)
        .children(agents.into_iter().enumerate().map(|(nth, agent)| {
            let on = Some(agent.number) == chosen;
            let picks = picks.clone();
            crate::a11y::roving_item(
                sans(if on { 500 } else { 400 }, 13.)
                    .id(SharedString::from(format!("{id}/{}", agent.number)))
                    .control(Role::RadioButton, SharedString::from(agent.name.clone()))
                    .aria_toggled(on.into())
                    .h(px(ink::tall(26.)))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_color(match on {
                        true => ink.ink,
                        false => ink.muted,
                    })
                    .when(nth > 0, |cell| cell.border_t_1().border_color(ink.strong))
                    .when(on, |cell| cell.bg(ink.surface))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| picks[nth](cx))
                    .child(agent.name),
                (nth == at).then_some(&stop),
                ink.ink,
            )
        }))
    }

    fn networks_page(&mut self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use crate::shell::entities::Phase;
        use ducktape_host::session::{NetworkAction, Surface, networks_of};
        use gpui_kit::*;
        let ink = *ink;
        let Some(states) = self.states(cx) else {
            return Vec::new();
        };
        let teardown = &states.teardown;
        let ending_here = teardown.phase != Phase::Closed;
        if ending_here {
            let sheet = super::super::teardown::sheet(teardown, &self.teardown, &ink);
            return vec![div().child(sheet)];
        }
        let mut quickchat_agent = Some(self.quickchat_agent_field(&ink, cx));
        let mut halo_section = ducktape_host::session::Halo::here().then(|| {
            let on = states.prefs.halo_on(&states.session.chain);
            let network = &states.session.network;
            halo::section(&self.net.halo, &states.halo, on, network, &ink)
        });
        let (muted, danger) = (ink.muted, ink.danger);
        let session = &states.session;
        let windows = self.app.windows.clone();
        let from = self.session.clone();
        let act = move |action: NetworkAction| {
            let (windows, from) = (windows.clone(), from.clone());
            move |cx: &mut App| {
                windows.update(cx, |windows, cx| windows.act(action.clone(), &from, cx))
            }
        };
        let text_button = move |id: String,
                                name: String,
                                label: &'static str,
                                hover: Hsla,
                                run: Box<dyn Fn(&mut App)>| {
            crate::a11y::keyboard(
                sans(400, 14.)
                    .id(SharedString::from(id))
                    .control(Role::Button, SharedString::from(name))
                    .underline()
                    .cursor_pointer()
                    .text_color(muted)
                    .hover(move |style| style.text_color(hover))
                    .on_click(move |_, _, cx| run(cx))
                    .child(label),
                ink.ink,
            )
        };
        let separable = cfg!(not(target_arch = "wasm32"));
        let networks = networks_of(&states.known, session);
        let blocks: Vec<Div> = networks
            .iter()
            .map(|network| {
                let offers = network.offers(Surface::Manager, separable);
                let mark = match network.current() {
                    true => "Current",
                    false => "",
                };
                let buttons = offers.iter().filter_map(|action| match action {
                    NetworkAction::Switch(url) => Some(text_button(
                        format!("settings/switch/{url}"),
                        format!("Switch to {}", network.name),
                        "Switch",
                        ink.ink,
                        Box::new(act(action.clone())),
                    )),
                    NetworkAction::Apart(url) => Some(text_button(
                        format!("settings/apart/{url}"),
                        format!("Open {} separately", network.name),
                        "Open separately",
                        ink.ink,
                        Box::new(act(action.clone())),
                    )),
                    _ => None,
                });
                let chain = ducktape_teardown::Chain {
                    name: network.name.clone(),
                    founded: network.founded,
                };
                let end = teardown.offered_for(&chain).map(|ending| {
                    let (name, label) = super::super::teardown::offered(ending, &network.name);
                    let url = network.node_in_use().url.clone();
                    let teardown = self.teardown.clone();
                    crate::a11y::keyboard(
                        sans(400, 14.)
                            .id(SharedString::from(format!("settings/end/{url}")))
                            .control(Role::Button, SharedString::from(name))
                            .underline()
                            .cursor_pointer()
                            .text_color(danger)
                            .on_click(move |_, _, cx| {
                                let chain = chain.clone();
                                teardown.update(cx, |teardown, cx| teardown.open(chain, cx))
                            })
                            .child(label),
                        ink.ink,
                    )
                });
                let head = div()
                    .flex()
                    .items_baseline()
                    .gap(px(12.))
                    .child(
                        sans(500, 15.)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(network.label()),
                    )
                    .child(mono(400, 12.).text_color(muted).child(mark))
                    .children(buttons)
                    .children(end);
                let verification = offers
                    .iter()
                    .find_map(|action| match action {
                        NetworkAction::Verify(to) => Some(*to),
                        _ => None,
                    })
                    .map(|to| {
                        setting(
                            "Verify everything",
                            "For this network and node. On: download and check full programs. Off: trust this node and load views only.",
                            self.switch("settings/verification", "Verify everything", !to, Rc::new(act(NetworkAction::Verify(to))), &ink),
                            &ink,
                        )
                    });
                let nodes = network.nodes.iter().map(|node| {
                    let in_hand = network.in_hand.as_deref() == Some(node.url.as_str());
                    let actions = network.node_offers(node).into_iter().map(|action| {
                        let (id, name, label, hover) = match &action {
                            NetworkAction::Switch(url) => {
                                (format!("settings/use/{url}"), format!("Use {url}"), "Use", ink.ink)
                            }
                            _ => (
                                format!("settings/forget/{}", node.url),
                                format!("Forget {}", node.url),
                                "Forget",
                                danger,
                            ),
                        };
                        text_button(id, name, label, hover, Box::new(act(action)))
                    });
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(12.))
                        .pl(px(16.))
                        .child(
                            mono(400, 13.)
                                .text_color(muted)
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(node.host().to_owned()),
                        )
                        .child(mono(400, 12.).text_color(muted).child(if in_hand { "In use" } else { "" }))
                        .children(actions)
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .py(px(12.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(head)
                    .children(verification)
                    .children(network.current().then(|| quickchat_agent.take()).flatten())
                    .children(network.current().then(|| halo_section.take()).flatten())
                    .children(nodes)
            })
            .collect();
        let add = div().pt(px(16.)).child(ink::button(
            "settings/add-network",
            "Add a network…",
            ink::Kind::Secondary,
            act(NetworkAction::Add),
            false,
            &ink,
        ));
        [
            heading("Networks", &ink),
            ink::note("networks-intro", "Networks this device reached, each with the nodes it reached them at. Forgetting a node takes it off the list; its key stays on this device.", muted)
                .pb(px(12.)),
        ]
        .into_iter()
        .chain(blocks)
        .chain(std::iter::once(add))
        .collect()
    }
}

fn heading(text: &'static str, ink: &Ink) -> gpui_kit::Div {
    use gpui_kit::*;
    sans(600, 20.)
        .text_color(ink.ink)
        .pb(px(8.))
        .child(words(text, text))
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
fn launch_command(ink: &Ink) -> gpui_kit::Div {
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
                .child(command),
        )
        .child(ink::button(
            "launch-command-copy",
            "Copy",
            ink::Kind::Small,
            move |cx: &mut App| {
                cx.write_to_clipboard(ClipboardItem::new_string(copied.to_string()))
            },
            false,
            ink,
        ))
}

fn setting(
    label: impl Into<gpui_kit::SharedString>,
    hint: impl Into<gpui_kit::SharedString>,
    control: impl gpui_kit::IntoElement,
    ink: &Ink,
) -> gpui_kit::Div {
    use gpui_kit::*;
    let label: SharedString = label.into();
    div()
        .flex()
        .items_center()
        .gap(px(24.))
        .py(px(16.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(sans(500, 14.).child(words(label.clone(), label.clone())))
                .child(
                    sans(400, 13.)
                        .line_height(px(13. * 1.5))
                        .text_color(ink.muted)
                        .child(words(SharedString::from(format!("{label}/hint")), hint)),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

fn setting_below(
    label: &'static str,
    hint: &'static str,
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
                .child(sans(500, 14.).child(words(label, label)))
                .child(
                    sans(400, 13.)
                        .line_height(px(13. * 1.5))
                        .text_color(ink.muted)
                        .child(words(SharedString::from(format!("{label}/hint")), hint)),
                ),
        )
        .child(div().w_full().child(control))
}

fn line(key: &'static str, value: String, ink: &Ink) -> gpui_kit::Div {
    use gpui_kit::*;
    div()
        .flex()
        .gap(px(16.))
        .py(px(8.))
        .child(
            sans(400, 14.)
                .w(px(120.))
                .text_color(ink.muted)
                .child(words(key, key)),
        )
        .child(
            mono(400, 13.)
                .text_color(ink.muted)
                .flex_1()
                .min_w_0()
                .child(words(SharedString::from(format!("{key}/value")), value)),
        )
}

impl OverlayLayer {
    /// Settings › About: the product, its version and log; and on a
    /// machine whose call picture is Cisco's OpenH264 binary, the switch
    /// that fetches and uses it, with Cisco's line (its licence's terms).
    fn about_page(&self, ink: &Ink, cx: &gpui_kit::App) -> Vec<gpui_kit::Div> {
        use gpui_kit::*;
        #[cfg(not(target_arch = "wasm32"))]
        let log = crate::backend::app_log_path()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        #[cfg(target_arch = "wasm32")]
        let log = String::from("the browser's console");
        let rows = vec![
            heading("About", ink),
            sans(400, 22.)
                .pb(px(12.))
                .child(words("product", "Ducktape")),
            line("Version", crate::version(), ink),
            line(
                "Node contract",
                format!("v{}", noded_client::wire::NODE_CONTRACT),
                ink,
            ),
            line("Log", log, ink),
        ];
        let debug = self.states(cx).is_some_and(|states| states.prefs.debug);
        let switch = self.switch(
            "about/debug",
            "Debug mode",
            debug,
            self.on_prefs(move |prefs, cx| prefs.set_debug(!debug, cx)),
            ink,
        );
        let mut rows = rows;
        rows.push(setting(
            "Debug mode",
            "Turns on the app's counters, and the account menu's Memory window: what the app holds, by owner.",
            switch,
            ink,
        ));
        #[cfg(all(feature = "call", target_os = "linux"))]
        let rows = {
            use crate::backend::openh264;
            let on = openh264::enabled();
            let switch = self.switch(
                "about/openh264",
                "Video calls with H.264",
                on,
                Rc::new(move |cx| {
                    openh264::set_enabled(!on);
                    cx.refresh_windows();
                }),
                ink,
            );
            rows.push(setting(
                "Video calls with H.264",
                openh264::ATTRIBUTION,
                switch,
                ink,
            ));
            rows.push(
                sans(400, 13.)
                    .pt(px(8.))
                    .text_color(ink.muted)
                    .child(words(
                        "about/openh264/hint",
                        "Fetched from Cisco onto this machine the first time a call sends or shows a picture; off, calls go on by voice.",
                    )),
            );
            rows.push(line("H.264 licence", openh264::license_path(), ink));
            rows
        };
        rows
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use gpui_kit::{TestAppContext, VisualTestContext};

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
            let root = windows.views()[&console].upgrade().expect("its root");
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

    #[gpui_kit::test]
    fn the_view_memory_field_sets_the_pref_and_the_next_seats_bound_on_enter(
        cx: &mut TestAppContext,
    ) {
        let (app, console, _, mut native) = crate::shell::panes_tests::console(cx);
        let layer = app.windows.read_with(&native, |windows, cx| {
            let root = windows.views()[&console].upgrade().expect("its root");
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
}
