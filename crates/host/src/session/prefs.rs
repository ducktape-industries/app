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
    pub text_size: Option<TextSize>,
    pub system_text_size: TextSize,
    pub look: design::Look,
    pub choices: Choices,
    /// The network's view picked to lay Spotlight out; none for the app's own.
    pub spotlight: Option<backend::SpotlightFrom>,
    /// The keys the person chose, those for their other devices' keyboards among them.
    pub shortcuts: backend::Shortcuts,
    pub view_bytes: Option<u64>,
    pub spotlight_recent: backend::SpotlightRecent,
    /// The app asked once whether to open at login, answered either way.
    pub login_asked: bool,
    /// The intro waits for whoever opens the app first here: true until `pass_intro`, and never on a
    /// device that knew a network as it started.
    pub intro_waits: bool,
    pub language: Option<String>,
    /// Video calls and H.264 video files on Linux use Cisco's OpenH264 binary; on until turned off.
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

const DYNAMIC_TYPE_DEFAULT: u64 = 17;
/// 28: iOS's first accessibility size.
const DYNAMIC_TYPE_STACKED: u64 = 28;

pub const TEXT_SIZE_REFUSED: Both<&str> = Both::new(
    "A whole number from 14 to 53.",
    "14부터 53까지의 정수를 입력하세요.",
);

pub fn text_size_typed(typed: &str) -> Result<TextSize, Both<&'static str>> {
    let points = typed.trim().parse::<u64>().ok();
    points.and_then(TextSize::at).ok_or(TEXT_SIZE_REFUSED)
}

/// A size of text in points: any from the smallest of [`DYNAMIC_TYPE_BODY`] to the largest, which
/// are the steps a press goes by and the sizes an OS asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSize(u64);

impl Default for TextSize {
    fn default() -> Self {
        Self(DYNAMIC_TYPE_DEFAULT)
    }
}

impl gpui_kit::Global for TextSize {}

impl TextSize {
    pub fn of_points(points: Option<u64>) -> Self {
        points.and_then(Self::at).unwrap_or_default()
    }

    pub fn of_scale(scale: f32) -> Self {
        let asked = scale * DYNAMIC_TYPE_DEFAULT as f32;
        Self(DYNAMIC_TYPE_BODY[nearest_step(asked)])
    }

    pub fn at(points: u64) -> Option<Self> {
        let [smallest, .., largest] = DYNAMIC_TYPE_BODY;
        (smallest..=largest)
            .contains(&points)
            .then_some(Self(points))
    }

    pub fn points(self) -> u64 {
        self.0
    }

    pub fn nearest_step(self) -> usize {
        nearest_step(self.0 as f32)
    }

    pub fn larger(self) -> Self {
        let mut steps = DYNAMIC_TYPE_BODY.into_iter();
        steps.find(|step| *step > self.0).map_or(self, Self)
    }

    pub fn smaller(self) -> Self {
        let mut steps = DYNAMIC_TYPE_BODY.into_iter().rev();
        steps.find(|step| *step < self.0).map_or(self, Self)
    }

    pub fn is_default(self) -> bool {
        self.0 == DYNAMIC_TYPE_DEFAULT
    }

    pub fn scale(self) -> f32 {
        self.0 as f32 / DYNAMIC_TYPE_DEFAULT as f32
    }
}

fn nearest_step(points: f32) -> usize {
    let away = |step: usize| (DYNAMIC_TYPE_BODY[step] as f32 - points).abs();
    (1..DYNAMIC_TYPE_BODY.len()).fold(0, |nearest, step| match away(step) <= away(nearest) {
        true => step,
        false => nearest,
    })
}

#[derive(Default)]
struct WindowsZoomed;

impl gpui_kit::Global for WindowsZoomed {}

pub fn windows_are_zoomed(cx: &mut gpui_kit::App) {
    cx.default_global::<WindowsZoomed>();
}

fn every_window(cx: &gpui_kit::App) -> TextSize {
    cx.try_global().copied().unwrap_or_default()
}

pub fn window_zoom(cx: &gpui_kit::App) -> f32 {
    match cx.has_global::<WindowsZoomed>() {
        true => every_window(cx).scale(),
        false => 1.,
    }
}

pub fn text_scale(own: Option<TextSize>, cx: &gpui_kit::App) -> Option<f32> {
    let size = own.unwrap_or_else(|| every_window(cx));
    let scale = size.scale() / window_zoom(cx);
    (scale != 1.).then_some(scale)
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
            text_size: backend::load_text_size().and_then(TextSize::at),
            system_text_size: TextSize::default(),
            look: backend::look_of(&choices),
            view_bytes: backend::load_view_bytes(),
            spotlight_recent: backend::load_spotlight_recent(),
            login_asked: backend::load_login_asked(),
            intro_waits: backend::load_intro_waits(),
            language: backend::language_of(&choices),
            spotlight: backend::spotlight_of(&choices),
            shortcuts: backend::shortcuts_of(&choices),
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

    pub fn drawn_text_size(&self) -> TextSize {
        self.text_size.unwrap_or(self.system_text_size)
    }

    pub fn drawn_look(&self) -> design::Look {
        let mut drawn = self.look;
        drawn.contrast = match drawn.contrast {
            Contrast::Standard if self.system_contrast => Contrast::Crisp,
            chosen => chosen,
        };
        drawn
    }

    /// The layout in force: the sidebar until one is chosen (the desk
    /// never waits on the choice).
    pub fn layout_or_default(&self) -> Layout {
        self.layout.unwrap_or_default()
    }

    /// Whether the layout is still to be asked: none is chosen, and this
    /// device offers more than one (`backend::layouts`).
    pub fn asks_layout(&self) -> bool {
        self.layout.is_none() && backend::layouts().len() > 1
    }
}

pub(super) fn follow_system(prefs: &Entity<Slice<Prefs>>, cx: &App) {
    let prefs = prefs.downgrade();
    cx.on_text_scale_factor_change({
        let prefs = prefs.clone();
        move |cx| {
            let size = TextSize::of_scale(cx.text_scale_factor());
            prefs
                .update(cx, |prefs, cx| prefs.set_system_text_size(size, cx))
                .ok();
        }
    })
    .detach();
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

    pub fn set_spotlight(&mut self, from: Option<backend::SpotlightFrom>, cx: &mut Context<Self>) {
        let _timed = timed();
        self.choose(Chosen::Spotlight(from), cx);
    }

    /// The keys of each shortcut named, or with none those it came with.
    pub fn set_shortcuts(
        &mut self,
        shortcuts: impl IntoIterator<Item = (String, Option<Vec<String>>)>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        let standing = &self.get().choices;
        let chosen = shortcuts.into_iter();
        let chosen = chosen.map(|(shortcut, keys)| Chosen::Shortcut(shortcut, keys));
        let choices = chosen.filter_map(|chosen| chosen.after(standing)).collect();
        self.take_choices(choices, cx);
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
                Chosen::Spotlight(from) => next.spotlight = from,
                Chosen::Shortcut(shortcut, Some(keys)) => _ = next.shortcuts.insert(shortcut, keys),
                Chosen::Shortcut(shortcut, None) => _ = next.shortcuts.remove(&shortcut),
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

    /// Past the intro for good, however it ended: seen through, skipped, or an invite opened over it.
    pub fn pass_intro(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_intro_passed();
        self.edit(|prefs| prefs.intro_waits = false, cx);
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
        self.edit(|prefs| prefs.debug = on, cx);
    }

    pub fn set_haptics(&mut self, haptics: Haptics, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_haptics(haptics);
        crate::haptics::choose(haptics);
        self.edit(|prefs| prefs.haptics = haptics, cx);
    }

    pub fn set_text_size(&mut self, size: Option<TextSize>, cx: &mut Context<Self>) {
        let _timed = timed();
        backend::save_text_size(size.map(TextSize::points));
        self.edit(|prefs| prefs.text_size = size, cx);
        self.draw_text_size(cx);
    }

    fn set_system_text_size(&mut self, asked: TextSize, cx: &mut Context<Self>) {
        self.edit(|prefs| prefs.system_text_size = asked, cx);
        self.draw_text_size(cx);
    }

    fn draw_text_size(&self, cx: &mut Context<Self>) {
        cx.set_global(self.get().drawn_text_size());
        #[expect(
            clippy::disallowed_methods,
            reason = "every drawing reads the text size"
        )]
        cx.refresh_windows();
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
        self.choose(Chosen::Spotlight(loaded.spotlight), cx);
        crate::runtime::set_debug(loaded.debug);
        crate::haptics::choose(loaded.haptics);
        self.draw_text_size(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Tongue;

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
        assert_eq!(TextSize::of_points(None), default);
    }

    #[test]
    fn a_text_size_is_typed_as_any_whole_number_between_the_smallest_step_and_the_largest() {
        let [smallest, .., largest] = DYNAMIC_TYPE_BODY;
        for points in smallest..=largest {
            let typed = text_size_typed(&format!(" {points} ")).map(TextSize::points);
            assert_eq!(typed, Ok(points));
        }
        let past = [smallest - 1, largest + 1].map(|points| points.to_string());
        let refused = past.iter().map(String::as_str);
        for refused in refused.chain(["", "-17", "17.5", "large"]) {
            let typed = text_size_typed(refused);
            assert_eq!(typed, Err(TEXT_SIZE_REFUSED), "{refused}");
        }
        for tongue in [Tongue::English, Tongue::Korean] {
            let said = TEXT_SIZE_REFUSED.said(tongue).to_string();
            let says_both =
                said.contains(&smallest.to_string()) && said.contains(&largest.to_string());
            assert!(says_both, "{said}");
        }
    }

    #[test]
    fn a_size_between_two_steps_goes_to_the_one_on_the_side_pressed() {
        let between = TextSize::of_points(Some(18));
        assert_eq!((between.points(), between.scale()), (18, 18. / 17.));
        assert_eq!(between.larger().points(), 19);
        assert_eq!(between.smaller().points(), 17);
        assert_eq!(DYNAMIC_TYPE_BODY[between.nearest_step()], 19);
        for (place, body) in DYNAMIC_TYPE_BODY.into_iter().enumerate() {
            assert_eq!(TextSize::of_points(Some(body)).nearest_step(), place);
        }
    }

    #[test]
    fn a_systems_scale_is_the_step_nearest_it_and_the_larger_of_two_as_near() {
        let points = |scale| TextSize::of_scale(scale).points();
        for body in DYNAMIC_TYPE_BODY {
            assert_eq!(points(body as f32 / 17.), body, "iOS's own steps");
        }
        let gnome = [0.85, 1., 1.15, 1.25, 1.3, 1.5, 1.8, 2.];
        assert_eq!(gnome.map(points), [14, 17, 19, 21, 23, 28, 33, 33]);
        assert_eq!((points(0.1), points(9.)), (14, 53));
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
    fn the_text_size_the_system_asks_for_is_drawn_until_one_is_chosen(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{AppContext as _, TestAppContext};
        let prefs = cx.new(|_| Slice::new(Prefs::load()));
        cx.update(|cx| follow_system(&prefs, cx));
        let choose = |points: Option<u64>, cx: &mut TestAppContext| {
            let size = points.and_then(TextSize::at);
            prefs.update(cx, |prefs, cx| prefs.set_text_size(size, cx));
        };
        let drawn = |cx: &mut TestAppContext| cx.update(|cx| text_scale(None, cx));

        cx.simulate_text_scale_factor(1.25);
        assert_eq!(drawn(cx), Some(21. / 17.));
        assert_eq!(backend::load_text_size(), None, "it is no choice of theirs");
        cx.simulate_text_scale_factor(1.);
        assert_eq!(drawn(cx), None, "taken back while it runs");

        cx.simulate_text_scale_factor(1.25);
        choose(Some(17), cx);
        assert_eq!(drawn(cx), None, "the usual size is a choice too");
        assert_eq!(backend::load_text_size(), Some(17));
        choose(Some(15), cx);
        cx.simulate_text_scale_factor(2.);
        assert_eq!(drawn(cx), Some(15. / 17.), "chosen here");
        choose(None, cx);
        assert_eq!(drawn(cx), Some(33. / 17.), "the choice taken back");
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

    #[gpui_kit::test]
    fn a_view_in_a_window_zoomed_to_every_windows_size_is_drawn_at_what_its_own_is_over_it(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let own = |points| Some(TextSize::of_points(Some(points)));
        cx.update(|cx| {
            windows_are_zoomed(cx);
            cx.set_global(TextSize::of_points(Some(33)));
            assert_eq!(window_zoom(cx), 33. / 17.);
            assert_eq!(text_scale(None, cx), None);
            assert_eq!(text_scale(own(33), cx), None);
            let smaller = text_scale(own(17), cx).unwrap();
            assert!((smaller * window_zoom(cx) - 1.).abs() < 0.001);
        });
    }
}
