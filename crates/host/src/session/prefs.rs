//! This device's preferences as the shell draws them. Its methods are its
//! one writer: each saves to `prefs.json` (`backend::prefs`,
//! `runtime::notify::settings`) and then edits the compared value, so a
//! choice already made notifies nobody. A sidebar drag edits the width as
//! it moves and saves it once, when it is let go. What the person asked of
//! every app in the OS's settings stands beside their choices here, never
//! saved, and counts where a choice is still the default.
use super::Slice;
use crate::backend::{self, Appearance, Chosen, Layout};
use crate::haptics::Haptics;
use crate::runtime::notify;
use design::look::Contrast;
use ducktape_locale::Both;
use gpui_kit::{App, Context, Entity};
use view_wire::methods::{Choice, Choices};

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub appearance: Appearance,
    /// The OS says dark; counts under `Appearance::System`.
    pub system_dark: bool,
    pub system_contrast: bool,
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
    pub haptics: Haptics,
    pub text_size: TextSize,
    pub look: design::Look,
    pub choices: Choices,
    pub view_bytes: Option<u64>,
    pub spotlight_recent: backend::SpotlightRecent,
    /// The app asked once whether to open at login, answered either way.
    pub login_asked: bool,
    pub language: Option<String>,
    /// Video calls on Linux use Cisco's OpenH264 binary; on until turned off.
    pub openh264: bool,
}

const MIB: u64 = 1 << 20;

pub const VIEW_MEMORY_REFUSED: Both<&str> = Both::new(
    "A whole number of MiB, more than 0.",
    "0보다 큰 MiB 단위의 정수를 입력하세요.",
);

pub fn view_bytes_typed(typed: &str) -> Result<Option<u64>, Both<&'static str>> {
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
/// 28: iOS's first accessibility size.
const DYNAMIC_TYPE_STACKED: usize = 7;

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

/// Whether words drawn `letters` times the default are so large that what stands side by side
/// stands one under another.
pub fn stacked(letters: f32) -> bool {
    letters >= TextSize(DYNAMIC_TYPE_STACKED).scale()
}

impl Prefs {
    /// As the prefs file has them; the theme's own word comes with
    /// `Windows::sync_appearance`.
    pub fn load() -> Self {
        let choices = backend::load_choices();
        Self {
            appearance: backend::load_appearance(),
            system_dark: false,
            system_contrast: false,
            motion: backend::load_motion(),
            layout: backend::load_layout(),
            launcher_shortcut: backend::load_launcher_shortcut(),
            sidebar_width: backend::load_sidebar_width(),
            open_groups: backend::load_open_groups(),
            notify: notify::Settings::load(),
            debug: backend::load_debug(),
            haptics: backend::load_haptics(),
            text_size: TextSize::of_points(backend::load_text_size()),
            look: backend::look_of(&choices),
            view_bytes: backend::load_view_bytes(),
            spotlight_recent: backend::load_spotlight_recent(),
            login_asked: backend::load_login_asked(),
            language: backend::language_of(&choices),
            choices,
            openh264: backend::load_openh264(),
        }
    }

    pub fn dark(&self) -> bool {
        match self.appearance {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::System => self.system_dark,
        }
    }

    pub fn drawn_look(&self) -> design::Look {
        let mut drawn = self.look;
        drawn.contrast = match drawn.contrast {
            Contrast::Standard if self.system_contrast => Contrast::Crisp,
            chosen => chosen,
        };
        drawn
    }

    /// The layout to draw: not chosen yet draws the menu bar (the desk
    /// never waits on the choice).
    pub fn layout_or_default(&self) -> Layout {
        self.layout.unwrap_or_default()
    }
}

pub(super) fn follow_system(prefs: &Entity<Slice<Prefs>>, cx: &App) {
    let prefs = prefs.downgrade();
    cx.on_accessibility_preferences_change(move |cx| {
        let contrast = cx.accessibility_preferences().increase_contrast;
        prefs
            .update(cx, |prefs, cx| prefs.set_system_contrast(contrast, cx))
            .ok();
    })
    .detach();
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
        self.choose(Chosen::Look(look), cx);
    }

    pub fn set_language(&mut self, language: Option<String>, cx: &mut Context<Self>) {
        let _timed = timed();
        self.choose(Chosen::Language(language), cx);
    }

    fn choose(&mut self, chosen: Chosen, cx: &mut Context<Self>) {
        if let Some(choice) = chosen.after(&self.get().choices) {
            self.take_choices(vec![choice], cx);
        }
    }

    pub fn take_choices(&mut self, taken: Vec<Choice>, cx: &mut Context<Self>) {
        let mut next = self.get().clone();
        for choice in taken {
            let Some(chosen) = Chosen::of(&choice) else {
                continue;
            };
            if !backend::put(&mut next.choices, &choice) {
                continue;
            }
            match chosen {
                Chosen::Language(language) => {
                    crate::locale::choose(language.as_deref(), cx);
                    next.language = language;
                }
                Chosen::Look(look) => {
                    next.look = look;
                    crate::theme::choose(next.drawn_look(), cx);
                }
            }
            backend::save_choice(choice);
        }
        crate::runtime::slot::publish_choices(&next.choices);
        self.set(next, cx);
    }

    pub fn set_openh264(&mut self, on: bool, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_openh264(on);
        self.edit(|prefs| prefs.openh264 = on, cx);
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
        let opens = !open.iter().any(|it| it == group);
        open.retain(|it| it != group);
        if opens {
            open.push(group.to_owned());
        }
        backend::save_group_open(group, opens);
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
        backend::note_spotlight(chain, key);
        self.edit(|prefs| prefs.spotlight_recent = recent, cx);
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

    pub fn set_haptics(&mut self, haptics: Haptics, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_haptics(haptics);
        crate::haptics::choose(haptics);
        cx.refresh_windows();
        self.edit(|prefs| prefs.haptics = haptics, cx);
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

    fn set_system_contrast(&mut self, asked: bool, cx: &mut Context<Self>) {
        self.edit(|prefs| prefs.system_contrast = asked, cx);
        let drawn = self.get().drawn_look();
        if drawn != crate::theme::chosen(cx) {
            crate::theme::choose(drawn, cx);
        }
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

    pub fn set_notify_other_network(&mut self, opens_in: notify::OpensIn, cx: &mut Context<Self>) {
        let _timed = timed();
        notify::save_other_network(opens_in);
        self.reload_notify(cx);
    }

    /// The notice settings read off disk again: after a view's permission
    /// was saved (`Notifications::permission` writes the file).
    pub fn reload_notify(&mut self, cx: &mut Context<Self>) {
        let notify = notify::Settings::load();
        self.edit(|prefs| prefs.notify = notify, cx);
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
                prefs.haptics = loaded.haptics;
                prefs.text_size = loaded.text_size;
                prefs.view_bytes = loaded.view_bytes;
                prefs.spotlight_recent = loaded.spotlight_recent;
            },
            cx,
        );
        backend::seat_views_in(loaded.view_bytes.unwrap_or_else(backend::device_view_bytes));
        self.choose(Chosen::Look(loaded.look), cx);
        self.choose(Chosen::Language(loaded.language), cx);
        crate::runtime::set_debug(loaded.debug);
        crate::haptics::choose(loaded.haptics);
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
    fn a_later_choice_of_another_device_is_this_ones_and_an_earlier_one_moves_nothing(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::AppContext as _;
        let prefs = cx.new(|_| Slice::new(Prefs::load()));
        let language = |cx: &gpui_kit::TestAppContext| {
            prefs.read_with(cx, |prefs, _| prefs.get().language.clone())
        };
        let told = |number, value: &str| Choice {
            name: "language".into(),
            number,
            value: value.into(),
        };
        prefs.update(cx, |prefs, cx| prefs.set_language(Some("ko".into()), cx));
        assert_eq!(
            prefs.read_with(cx, |prefs, _| prefs.get().choices.choices.clone()),
            [told(1, "\"ko\"")]
        );
        prefs.update(cx, |prefs, cx| {
            prefs.take_choices(vec![told(0, "\"en\"")], cx)
        });
        assert_eq!(language(cx).as_deref(), Some("ko"));
        prefs.update(cx, |prefs, cx| {
            prefs.take_choices(vec![told(2, "\"en\"")], cx)
        });
        assert_eq!(language(cx).as_deref(), Some("en"));
        assert_eq!(Prefs::load().language.as_deref(), Some("en"), "and kept");
        let tongue = cx.update(|cx| ducktape_locale::Tongue::of(cx));
        assert_eq!(tongue, ducktape_locale::Tongue::English);

        prefs.update(cx, |prefs, cx| prefs.set_language(None, cx));
        assert_eq!(
            Prefs::load().choices.choices,
            [told(3, "null")],
            "a choice of the device's own language follows what it took in"
        );
    }

    #[gpui_kit::test]
    fn the_contrast_the_system_asks_for_is_drawn_until_one_is_chosen(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{AppContext as _, TestAppContext};
        let prefs = cx.new(|_| Slice::new(Prefs::load()));
        cx.update(|cx| follow_system(&prefs, cx));
        let system_asks = |increase_contrast: bool, cx: &TestAppContext| {
            cx.simulate_accessibility_preferences(gpui_kit::AccessibilityPreferences {
                increase_contrast,
                ..Default::default()
            });
        };
        let choose = |contrast: Contrast, cx: &mut TestAppContext| {
            prefs.update(cx, |prefs, cx| {
                let look = prefs.get().look;
                prefs.set_look(design::Look { contrast, ..look }, cx);
            });
        };
        let drawn = |cx: &mut TestAppContext| cx.update(|cx| crate::theme::chosen(cx).contrast);

        system_asks(true, cx);
        assert_eq!(drawn(cx), Contrast::Crisp);
        let chosen = prefs.read_with(cx, |prefs, _| prefs.get().look);
        assert_eq!(chosen, design::Look::default(), "it is no choice of theirs");
        system_asks(false, cx);
        assert_eq!(drawn(cx), Contrast::Standard, "taken back while it runs");

        choose(Contrast::Soft, cx);
        system_asks(true, cx);
        assert_eq!(drawn(cx), Contrast::Soft, "chosen here");
        choose(Contrast::Standard, cx);
        assert_eq!(drawn(cx), Contrast::Crisp, "the choice taken back");
        assert!(!Prefs::load().system_contrast, "never saved");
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
