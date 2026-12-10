//! This device's preferences as the shell draws them. Its methods are its
//! one writer: each saves to `prefs.json` (`backend::prefs`,
//! `runtime::notify::settings`) and then edits the compared value, so a
//! choice already made notifies nobody. A sidebar drag edits the width as
//! it moves and saves it once, when it is let go.
use super::Slice;
use crate::backend::{self, Appearance, Layout};
use crate::runtime::notify;
use gpui_kit::Context;

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub appearance: Appearance,
    /// The OS says dark; counts under `Appearance::System`.
    pub system_dark: bool,
    pub motion: bool,
    /// Where the programs are listed; `None` until the launcher's last
    /// step asked (`Account::show` asks that); drawn through
    /// `layout_or_default`.
    pub layout: Option<Layout>,
    pub launcher_shortcut: Option<String>,
    pub sidebar_width: Option<f32>,
    pub open_groups: Vec<String>,
    /// Read off disk once, and again only after a notice setting was saved.
    pub notify: notify::Settings,
    /// Debug mode (Settings › About; the phone's App settings): the perf
    /// counters on (`perf::switch`), what each program costs shown and the
    /// AX door open (`ax::follow`). `start` switches the counters on at
    /// launch when it is.
    pub debug: bool,
    pub text_size: TextSize,
    pub look: design::Look,
    pub view_bytes: Option<u64>,
    pub spotlight_recent: backend::SpotlightRecent,
    pub quickchat_agents: backend::QuickchatAgents,
    pub halos_off: Vec<String>,
    /// The app asked once whether to open at login, answered either way.
    pub login_asked: bool,
}

const MIB: u64 = 1 << 20;

pub const VIEW_MEMORY_REFUSED: &str = "A whole number of MiB, more than 0.";

pub fn view_bytes_typed(typed: &str) -> Result<Option<u64>, &'static str> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Ok(None);
    }
    typed
        .parse::<u64>()
        .ok()
        .filter(|mib| *mib > 0)
        .and_then(|mib| mib.checked_mul(MIB))
        .map(Some)
        .ok_or(VIEW_MEMORY_REFUSED)
}

pub fn view_mib(bytes: u64) -> String {
    (bytes / MIB).to_string()
}

pub const DYNAMIC_TYPE_BODY: [u64; 12] = [14, 15, 16, 17, 19, 21, 23, 28, 33, 40, 47, 53];

const DYNAMIC_TYPE_DEFAULT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSize(usize);

impl Default for TextSize {
    fn default() -> Self {
        Self(DYNAMIC_TYPE_DEFAULT)
    }
}

impl gpui_kit::Global for TextSize {}

impl TextSize {
    pub fn of_points(points: Option<u64>) -> Self {
        points.and_then(Self::step_at).unwrap_or_default()
    }

    pub fn step_at(points: u64) -> Option<Self> {
        DYNAMIC_TYPE_BODY
            .iter()
            .position(|body| *body == points)
            .map(Self)
    }

    pub fn points(self) -> u64 {
        DYNAMIC_TYPE_BODY[self.0]
    }

    pub fn larger(self) -> Self {
        Self((self.0 + 1).min(DYNAMIC_TYPE_BODY.len() - 1))
    }

    pub fn smaller(self) -> Self {
        Self(self.0.saturating_sub(1))
    }

    pub fn is_default(self) -> bool {
        self.0 == DYNAMIC_TYPE_DEFAULT
    }

    pub fn scale(self) -> f32 {
        self.points() as f32 / DYNAMIC_TYPE_BODY[DYNAMIC_TYPE_DEFAULT] as f32
    }
}

pub fn text_scale(window: Option<TextSize>, cx: &gpui_kit::App) -> Option<f32> {
    window
        .or_else(|| cx.try_global::<TextSize>().copied())
        .filter(|size| !size.is_default())
        .map(TextSize::scale)
}

impl Prefs {
    /// As the prefs file has them; the theme's own word comes with
    /// `Windows::sync_appearance`.
    pub fn load() -> Self {
        Self {
            appearance: backend::load_appearance(),
            system_dark: false,
            motion: backend::load_motion(),
            layout: backend::load_layout(),
            launcher_shortcut: backend::load_launcher_shortcut(),
            sidebar_width: backend::load_sidebar_width(),
            open_groups: backend::load_open_groups(),
            notify: notify::Settings::load(),
            debug: backend::load_debug(),
            text_size: TextSize::of_points(backend::load_text_size()),
            look: backend::load_look(),
            view_bytes: backend::load_view_bytes(),
            spotlight_recent: backend::load_spotlight_recent(),
            quickchat_agents: backend::load_quickchat_agents(),
            halos_off: backend::load_halos_off(),
            login_asked: backend::load_login_asked(),
        }
    }

    pub fn dark(&self) -> bool {
        match self.appearance {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::System => self.system_dark,
        }
    }

    /// The layout to draw: not chosen yet draws the menu bar (the desk
    /// never waits on the choice).
    pub fn layout_or_default(&self) -> Layout {
        self.layout.unwrap_or_default()
    }

    pub fn halo_on(&self, chain: &str) -> bool {
        !self.halos_off.iter().any(|off| off == chain)
    }
}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.desk")
}

impl Slice<Prefs> {
    pub fn set_appearance(&mut self, mode: Appearance, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_appearance(mode);
        self.edit(|prefs| prefs.appearance = mode, cx);
    }

    pub fn set_look(&mut self, look: design::Look, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_look(look);
        crate::theme::choose(look, cx);
        self.edit(|prefs| prefs.look = look, cx);
    }

    pub fn set_motion(&mut self, on: bool, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_motion(on);
        self.edit(|prefs| prefs.motion = on, cx);
    }

    pub fn drag_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.edit(|prefs| prefs.sidebar_width = Some(width), cx);
    }

    pub fn set_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_sidebar_width(width);
        self.edit(|prefs| prefs.sidebar_width = Some(width), cx);
    }

    pub fn toggle_group(&mut self, group: &str, cx: &mut Context<Self>) {
        let _timed = timed();
        let mut open = self.get().open_groups.clone();
        match open.iter().position(|it| it == group) {
            Some(at) => {
                open.remove(at);
            }
            None => open.push(group.to_owned()),
        }
        backend::save_open_groups(&open);
        self.edit(|prefs| prefs.open_groups = open, cx);
    }

    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_layout(layout);
        self.edit(|prefs| prefs.layout = Some(layout), cx);
    }

    pub fn note_spotlight(&mut self, chain: Option<&str>, key: &str, cx: &mut Context<Self>) {
        let _timed = timed();
        let recent = self.get().spotlight_recent.noted(chain, key);
        backend::save_spotlight_recent(&recent);
        self.edit(|prefs| prefs.spotlight_recent = recent, cx);
    }

    pub fn set_quickchat_agent(&mut self, chain: &str, agent: u64, cx: &mut Context<Self>) {
        let _timed = timed();
        let agents = self.get().quickchat_agents.chosen(chain, agent);
        backend::save_quickchat_agents(&agents);
        self.edit(|prefs| prefs.quickchat_agents = agents, cx);
    }

    pub fn set_halo_on(&mut self, chain: &str, on: bool, cx: &mut Context<Self>) {
        let _timed = timed();
        let mut off: Vec<String> = (self.get().halos_off.iter())
            .filter(|it| *it != chain)
            .cloned()
            .collect();
        if !on {
            off.push(chain.to_owned());
        }
        backend::save_halos_off(&off);
        self.edit(|prefs| prefs.halos_off = off, cx);
    }

    pub fn set_login_asked(&mut self, asked: bool, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_login_asked(asked);
        self.edit(|prefs| prefs.login_asked = asked, cx);
    }

    pub fn set_launcher_shortcut(&mut self, chord: Option<String>, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_launcher_shortcut(chord.as_deref());
        self.edit(|prefs| prefs.launcher_shortcut = chord, cx);
    }

    /// Debug mode on or off, and the perf counters with it.
    pub fn set_debug(&mut self, on: bool, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_debug(on);
        crate::perf::switch(on);
        crate::runtime::set_debug(on);
        cx.refresh_windows();
        self.edit(|prefs| prefs.debug = on, cx);
    }

    pub fn set_text_size(&mut self, size: TextSize, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_text_size((!size.is_default()).then(|| size.points()));
        cx.set_global(size);
        cx.refresh_windows();
        self.edit(|prefs| prefs.text_size = size, cx);
    }

    pub fn set_view_bytes(&mut self, bytes: Option<u64>, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_view_bytes(bytes);
        backend::seat_views_in(bytes.unwrap_or_else(backend::device_view_bytes));
        self.edit(|prefs| prefs.view_bytes = bytes, cx);
    }

    /// What the theme says the OS is: written by whoever syncs the theme.
    pub fn set_system_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.edit(|prefs| prefs.system_dark = dark, cx);
    }

    pub fn set_notify_banners(&mut self, on: bool, cx: &mut Context<Self>) {
        let _timed = timed();
        notify::save_banners(on);
        self.reload_notify(cx);
    }

    pub fn set_notify_in_front(&mut self, show: bool, cx: &mut Context<Self>) {
        let _timed = timed();
        notify::save_in_front(show);
        self.reload_notify(cx);
    }

    /// The notice settings read off disk again: after a view's permission
    /// was saved (`Notifications::permission` writes the file).
    pub fn reload_notify(&mut self, cx: &mut Context<Self>) {
        let notify = notify::Settings::load();
        self.edit(|prefs| prefs.notify = notify, cx);
    }

    #[cfg(feature = "device-sync")]
    pub fn reload_following(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let loaded = Prefs::load();
        for (program, permission) in &loaded.notify.views {
            let moved = self.get().notify.views.get(program) != Some(permission);
            if moved {
                crate::runtime::notifier::permission_moved(program, *permission);
            }
        }
        notify::restore_pause();
        crate::theme::choose(loaded.look, cx);
        cx.set_global(loaded.text_size);
        cx.refresh_windows();
        self.edit(
            |prefs| {
                prefs.appearance = loaded.appearance;
                prefs.look = loaded.look;
                prefs.motion = loaded.motion;
                prefs.text_size = loaded.text_size;
                prefs.notify = loaded.notify;
                prefs.quickchat_agents = loaded.quickchat_agents;
            },
            cx,
        );
    }

    /// Everything read off disk again: the door's walk put the prefs file
    /// back (`layers::Kept::restore`).
    #[cfg(feature = "door")]
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let loaded = Prefs::load();
        self.edit(
            |prefs| {
                prefs.appearance = loaded.appearance;
                prefs.motion = loaded.motion;
                prefs.layout = loaded.layout;
                prefs.launcher_shortcut = loaded.launcher_shortcut;
                prefs.sidebar_width = loaded.sidebar_width;
                prefs.open_groups = loaded.open_groups;
                prefs.notify = loaded.notify;
                prefs.debug = loaded.debug;
                prefs.text_size = loaded.text_size;
                prefs.look = loaded.look;
                prefs.view_bytes = loaded.view_bytes;
                prefs.spotlight_recent = loaded.spotlight_recent;
                prefs.quickchat_agents = loaded.quickchat_agents;
            },
            cx,
        );
        backend::seat_views_in(loaded.view_bytes.unwrap_or_else(backend::device_view_bytes));
        crate::theme::choose(loaded.look, cx);
        crate::runtime::set_debug(loaded.debug);
        cx.set_global(loaded.text_size);
        cx.refresh_windows();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_size_steps_through_dynamic_type_and_stops_at_its_ends() {
        let default = TextSize::default();
        assert_eq!((default.points(), default.scale()), (17, 1.));
        assert_eq!(default.larger().points(), 19);
        assert_eq!(default.smaller().points(), 16);
        let mut top = default;
        for _ in 0..DYNAMIC_TYPE_BODY.len() {
            top = top.larger();
        }
        assert_eq!(top.points(), 53);
        let mut bottom = default;
        for _ in 0..DYNAMIC_TYPE_BODY.len() {
            bottom = bottom.smaller();
        }
        assert_eq!(bottom.points(), 14);
        assert_eq!(TextSize::of_points(Some(28)).points(), 28);
        assert_eq!(TextSize::of_points(Some(18)), default, "not a step");
        assert_eq!(TextSize::of_points(None), default);
        assert_eq!(TextSize::step_at(18), None);
        assert_eq!(TextSize::step_at(21).map(TextSize::points), Some(21));
    }

    #[test]
    fn view_memory_is_typed_in_whole_mib_and_empty_is_the_device_default() {
        assert_eq!(view_bytes_typed(""), Ok(None));
        assert_eq!(view_bytes_typed("  "), Ok(None));
        assert_eq!(view_bytes_typed("512"), Ok(Some(512 << 20)));
        assert_eq!(view_bytes_typed(" 4096 "), Ok(Some(4 << 30)));
        for refused in ["0", "-1", "1.5", "512 MiB", "lots", &u64::MAX.to_string()] {
            assert_eq!(
                view_bytes_typed(refused),
                Err(VIEW_MEMORY_REFUSED),
                "{refused}"
            );
        }
        assert_eq!(view_mib(512 << 20), "512");
        assert_eq!(view_mib(4 << 30), "4096");
    }

    #[gpui_kit::test]
    fn a_windows_own_size_wins_and_a_window_without_one_follows_every_windows(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let own = |points| Some(TextSize::of_points(Some(points)));
        cx.update(|cx| {
            assert_eq!(text_scale(None, cx), None);
            cx.set_global(TextSize::of_points(Some(21)));
            assert_eq!(text_scale(None, cx), Some(21. / 17.));
            assert_eq!(text_scale(own(15), cx), Some(15. / 17.));
            assert_eq!(text_scale(own(17), cx), None);
        });
    }
}
