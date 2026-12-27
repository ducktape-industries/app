//! Every shortcut of the app in one table: what each does (`Does`), what it is called, and the keys
//! that hold it (`Held`), the person's own or those it came with. The keys bound, Settings, Help, the
//! menus, Search and every tip come from it, and Settings lists the views' own beside them (`Listed`).

use super::entities::{Net, Prefs, Reads, Slice};
use super::keys::{mac, mac_labels};
use crate::backend::Layout;
use crate::ui::layout::Side;
use ducktape_host::locale::{Both, Tongue, Words};
use ducktape_host::shortcuts::{Chosen, Heard, Hears, Own, Settled, Shortcut, written};
use gpui_kit::{App, Entity, Global};
use view_wire::gpui::{Keystroke, Modifiers};
use view_wire::shortcuts::{Act, Signs, Which, capital, is_the_press, read};

/// The kinds of keyboard whose keys differ. In a page on a Mac `ctrl` is the ⌘ key and `cmd` the ⌃
/// key, as the web hands them on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Keyboard {
    Mac,
    Linux,
    MacPage,
    Page,
}

impl Keyboard {
    pub(crate) fn here() -> Self {
        match (cfg!(target_arch = "wasm32"), mac_labels()) {
            (false, true) => Self::Mac,
            (false, false) => Self::Linux,
            (true, true) => Self::MacPage,
            (true, false) => Self::Page,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Mac => "mac",
            Self::Linux => "linux",
            Self::MacPage => "mac-page",
            Self::Page => "page",
        }
    }

    fn signs(self) -> Signs {
        match self {
            Self::Mac => Signs::Mac,
            Self::MacPage => Signs::MacPage,
            Self::Linux | Self::Page => Signs::Words,
        }
    }

    pub(crate) fn is_a_macs(self) -> bool {
        self.signs().are_a_macs()
    }

    pub(crate) fn is_a_pages(self) -> bool {
        matches!(self, Self::MacPage | Self::Page)
    }

    fn primary(self) -> &'static str {
        match self {
            Self::Mac => "cmd",
            Self::Linux | Self::MacPage | Self::Page => "ctrl",
        }
    }

    /// What is held with the keys a browser has under [`Self::primary`].
    fn beside_a_browser(self) -> &'static str {
        match self {
            Self::Mac | Self::MacPage => "cmd",
            Self::Linux => "ctrl",
            Self::Page => "alt",
        }
    }

    /// In a page on a Mac ⌥ goes with ⌃: a browser keeps ⌥⌘ and an arrow for its own tabs.
    fn held_toward(self, toward: Toward) -> &'static str {
        match (self.is_a_macs(), toward) {
            (true, Toward::Go) => "cmd-alt",
            (true, Toward::Carry) => "cmd-alt-shift",
            (true, Toward::Size) => "ctrl-cmd",
            (false, Toward::Go) => "alt",
            (false, Toward::Carry) => "ctrl-alt",
            (false, Toward::Size) => "alt-shift",
        }
    }

    /// An arrow on a Mac, and elsewhere the letter vi has for it, since a Linux desktop keeps the arrows.
    fn side(self, side: Side) -> &'static str {
        match (self.is_a_macs(), side) {
            (true, Side::Left) => "left",
            (true, Side::Right) => "right",
            (true, Side::Top) => "up",
            (true, Side::Bottom) => "down",
            (false, Side::Left) => "h",
            (false, Side::Right) => "l",
            (false, Side::Top) => "k",
            (false, Side::Bottom) => "j",
        }
    }

    fn held(self, modifiers: Modifiers) -> String {
        self.signs().held(modifiers)
    }

    pub(crate) fn cap(self, key: &str) -> String {
        self.signs().cap(key)
    }

    pub(crate) fn says(self, key: &Keystroke) -> String {
        self.signs().says(key)
    }

    /// The names of the keys, for what reads them out.
    pub(crate) fn aloud(self, one: &One, key: &Keystroke) -> String {
        let Modifiers {
            control,
            alt,
            shift,
            platform,
            ..
        } = key.modifiers;
        let named = match self {
            Self::Mac => [(control, "Control"), (alt, "Option"), (platform, "Command")],
            Self::MacPage => [(platform, "Control"), (alt, "Option"), (control, "Command")],
            Self::Linux | Self::Page => [(control, "Ctrl"), (alt, "Alt"), (platform, "Super")],
        };
        let held = named.into_iter().chain([(shift, "Shift")]);
        let held = held
            .filter(|(is_held, _)| *is_held)
            .map(|(_, name)| name.to_owned());
        let cap = match one.counts() {
            true => "1–9".to_owned(),
            false => capital(&key.key),
        };
        held.chain([cap]).collect::<Vec<_>>().join(" ")
    }

    pub(crate) fn says_for(self, one: &One, key: &Keystroke) -> String {
        match one.counts() {
            true => format!("{}1–9", self.held(key.modifiers)),
            false => self.says(key),
        }
    }

    /// The keys to say as an example of what can be held with a number.
    pub(crate) fn a_number(self) -> &'static str {
        match self.is_a_macs() {
            true => "⌥⌘1",
            false => "Ctrl Alt 1",
        }
    }
}

/// What a key that names a side of the desk does there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Toward {
    Go,
    Carry,
    Size,
}

impl Toward {
    pub(crate) const EVERY: [Toward; 3] = [Toward::Go, Toward::Carry, Toward::Size];

    fn word(self) -> &'static str {
        match self {
            Self::Go => "go",
            Self::Carry => "carry",
            Self::Size => "size",
        }
    }

    /// The four of them in one line.
    const fn name(self) -> Both<&'static str> {
        match self {
            Self::Go => Both::new("Go to the window on that side", "그쪽에 있는 창으로 가기"),
            Self::Carry => Both::new(
                "Move this window that way: into the one there as a tab, or to a place of its own",
                "이 창을 그쪽으로 옮기기: 창이 있으면 그 창의 탭으로, 없으면 따로",
            ),
            Self::Size => Both::new(
                "Move the line between two windows that way",
                "창 사이의 선을 그쪽으로 옮겨 크기 바꾸기",
            ),
        }
    }

    pub(crate) fn sides(self) -> [Does; 4] {
        [Side::Left, Side::Bottom, Side::Top, Side::Right].map(|side| Does::To(self, side))
    }
}

/// What a shortcut does. One that counts does it by a number, 1 to 9, and its key is written with
/// the 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Does {
    NewWindow,
    CloseWindow,
    Alone,
    KeepOnTop,
    Back,
    Forward,
    NextTab,
    PreviousTab,
    TabByNumber,
    NextWindow,
    PreviousWindow,
    WindowByNumber,
    To(Toward, Side),
    Search,
    Ask,
    Launcher,
    NetworkByNumber,
    NetworkUp,
    NetworkDown,
    TextLarger,
    TextSmaller,
    TextReset,
    Settings,
    Help,
    Quit,
}

/// What a list of the shortcuts parts them by, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Window,
    Between,
    Search,
    Networks,
    App,
}

impl Group {
    pub(crate) const EVERY: [Group; 5] = [
        Group::Window,
        Group::Between,
        Group::Search,
        Group::Networks,
        Group::App,
    ];

    pub(crate) const fn name(self) -> Both<&'static str> {
        match self {
            Self::Window => Both::new("This window", "지금 창"),
            Self::Between => Both::new("Between windows", "창 사이"),
            Self::Search => Both::new("Search and Ask", "검색과 묻기"),
            Self::Networks => Both::new("Networks", "네트워크"),
            Self::App => Both::new("App", "앱"),
        }
    }

    pub(crate) fn holds(self) -> Vec<Does> {
        let toward = |toward: Toward| Side::EVERY.map(|side| Does::To(toward, side));
        match self {
            Self::Window => vec![
                Does::NewWindow,
                Does::CloseWindow,
                Does::Alone,
                Does::KeepOnTop,
                Does::Back,
                Does::Forward,
                Does::NextTab,
                Does::PreviousTab,
                Does::TabByNumber,
                Does::TextLarger,
                Does::TextSmaller,
                Does::TextReset,
            ],
            Self::Between => [Does::NextWindow, Does::PreviousWindow, Does::WindowByNumber]
                .into_iter()
                .chain(Toward::EVERY.into_iter().flat_map(toward))
                .collect(),
            Self::Search => vec![Does::Search, Does::Ask, Does::Launcher],
            Self::Networks => vec![Does::NetworkByNumber, Does::NetworkUp, Does::NetworkDown],
            Self::App => vec![Does::Settings, Does::Help, Does::Quit],
        }
    }
}

impl Does {
    pub(crate) fn word(self) -> String {
        let word = match self {
            Self::NewWindow => "new-window",
            Self::CloseWindow => "close-window",
            Self::Alone => "alone",
            Self::KeepOnTop => "keep-on-top",
            Self::Back => "back",
            Self::Forward => "forward",
            Self::NextTab => "next-tab",
            Self::PreviousTab => "previous-tab",
            Self::TabByNumber => "tab-by-number",
            Self::NextWindow => "next-window",
            Self::PreviousWindow => "previous-window",
            Self::WindowByNumber => "window-by-number",
            Self::To(toward, side) => return format!("{}-{}", toward.word(), side_word(side)),
            Self::Search => "search",
            Self::Ask => "ask",
            Self::Launcher => "launcher",
            Self::NetworkByNumber => "network-by-number",
            Self::NetworkUp => "network-up",
            Self::NetworkDown => "network-down",
            Self::TextLarger => "text-larger",
            Self::TextSmaller => "text-smaller",
            Self::TextReset => "text-reset",
            Self::Settings => "settings",
            Self::Help => "help",
            Self::Quit => "quit",
        };
        word.to_owned()
    }

    pub(crate) const fn name(self) -> Both<&'static str> {
        match self {
            Self::NewWindow => Both::new("New tab", "새 탭"),
            Self::CloseWindow => Both::new("Close the tab", "탭 닫기"),
            Self::Alone => Both::new("Show only this window", "이 창만 보기"),
            Self::KeepOnTop => Both::new("Keep on top", "항상 위에"),
            Self::Back => Both::new("Back", "뒤로"),
            Self::Forward => Both::new("Forward", "앞으로"),
            Self::NextTab => Both::new("Next tab", "다음 탭"),
            Self::PreviousTab => Both::new("Previous tab", "이전 탭"),
            Self::TabByNumber => Both::new("Tab by its place", "순서로 탭 고르기"),
            Self::NextWindow => Both::new("Next window", "다음 창"),
            Self::PreviousWindow => Both::new("Previous window", "이전 창"),
            Self::WindowByNumber => Both::new("Window by its place", "순서로 창 고르기"),
            Self::To(Toward::Go, side) => match side {
                Side::Left => Both::new("Go to the window on the left", "왼쪽 창으로 가기"),
                Side::Right => Both::new("Go to the window on the right", "오른쪽 창으로 가기"),
                Side::Top => Both::new("Go to the window above", "위쪽 창으로 가기"),
                Side::Bottom => Both::new("Go to the window below", "아래쪽 창으로 가기"),
            },
            Self::To(Toward::Carry, side) => match side {
                Side::Left => Both::new("Move this window left", "이 창을 왼쪽으로 옮기기"),
                Side::Right => Both::new("Move this window right", "이 창을 오른쪽으로 옮기기"),
                Side::Top => Both::new("Move this window up", "이 창을 위로 옮기기"),
                Side::Bottom => Both::new("Move this window down", "이 창을 아래로 옮기기"),
            },
            Self::To(Toward::Size, side) => match side {
                Side::Left => Both::new("Move the line beside it left", "옆 선을 왼쪽으로 옮기기"),
                Side::Right => {
                    Both::new("Move the line beside it right", "옆 선을 오른쪽으로 옮기기")
                }
                Side::Top => Both::new("Move the line beside it up", "옆 선을 위로 옮기기"),
                Side::Bottom => Both::new("Move the line beside it down", "옆 선을 아래로 옮기기"),
            },
            Self::Search => Both::new("Search", "검색"),
            Self::Ask => Both::new("Ask an agent", "에이전트에게 묻기"),
            Self::Launcher => Both::new("Search from any app", "다른 앱에서 검색 열기"),
            Self::NetworkByNumber => Both::new("Network by its place", "순서로 네트워크 고르기"),
            Self::NetworkUp => Both::new("Move a network up", "네트워크를 위로 옮기기"),
            Self::NetworkDown => Both::new("Move a network down", "네트워크를 아래로 옮기기"),
            Self::TextLarger => Both::new("Larger text", "글자 크게"),
            Self::TextSmaller => Both::new("Smaller text", "글자 작게"),
            Self::TextReset => Both::new("Usual text size", "원래 글자 크기"),
            Self::Settings => Both::new("Settings", "설정"),
            Self::Help => Both::new("Help", "도움말"),
            Self::Quit => Both::new("Quit", "끝내기"),
        }
    }

    /// What a person could take wrong from the name and the keys alone.
    pub(crate) fn about(self, on: Keyboard) -> Option<Both<&'static str>> {
        match self {
            Self::NextTab | Self::PreviousTab if on.is_a_pages() => Some(Both::new(
                "In a browser's tab the browser has these keys.",
                "브라우저 탭에서는 브라우저가 이 키를 씁니다.",
            )),
            Self::NewWindow => Some(Both::new(
                "Where every window is separate, a new window.",
                "창이 따로 뜨는 배치에서는 새 창이 열립니다.",
            )),
            Self::CloseWindow => Some(Both::new(
                "What is open over the tab closes first. With no tab left, the app's window does.",
                "탭 위에 열린 것이 있으면 그것부터 닫습니다. 남은 탭이 없으면 앱 창을 닫습니다.",
            )),
            Self::TabByNumber => Some(Both::new(
                "Where a window has no tabs, a window by its place.",
                "탭이 없는 창에서는 순서로 창을 고릅니다.",
            )),
            Self::Launcher => Some(Both::new(
                "Even while another app is in front. This one stays on this computer.",
                "다른 앱이 앞에 있어도 열립니다. 이 키는 이 컴퓨터에만 저장됩니다.",
            )),
            Self::NetworkUp | Self::NetworkDown => Some(Both::new(
                "While the keys are on a network in the list.",
                "목록에서 네트워크를 고른 동안 씁니다.",
            )),
            _ => None,
        }
    }

    /// Separate windows have no desk to go about.
    pub(crate) fn is_for(self, headless: bool) -> bool {
        let is_about_the_desk = matches!(
            self,
            Self::NextTab | Self::PreviousTab | Self::WindowByNumber | Self::To(..)
        );
        !(headless & is_about_the_desk)
    }

    pub(crate) fn counts(self) -> bool {
        matches!(
            self,
            Self::TabByNumber | Self::WindowByNumber | Self::NetworkByNumber
        )
    }

    /// The keys it comes with. The key of = is + with Shift, and larger text is asked for by either.
    fn given(self, on: Keyboard) -> Vec<Keystroke> {
        let primary = |key: &str| vec![format!("{}-{key}", on.primary())];
        let kept = |key: &str| vec![format!("{}-{key}", on.beside_a_browser())];
        let control = match on {
            Keyboard::MacPage => "cmd",
            Keyboard::Mac | Keyboard::Linux | Keyboard::Page => "ctrl",
        };
        let strokes = match self {
            Self::NewWindow => ["t", "n"].map(kept).concat(),
            Self::CloseWindow => kept("w"),
            Self::Alone => match on.is_a_macs() {
                true => primary("shift-enter"),
                false => vec!["ctrl-shift-enter".to_owned(), "ctrl-alt-enter".to_owned()],
            },
            Self::KeepOnTop => primary("shift-t"),
            Self::Back => match on.is_a_macs() {
                true => primary("["),
                false => vec!["alt-left".to_owned()],
            },
            Self::Forward => match on.is_a_macs() {
                true => primary("]"),
                false => vec!["alt-right".to_owned()],
            },
            Self::NextTab => vec![format!("{control}-tab")],
            Self::PreviousTab => vec![format!("{control}-shift-tab")],
            Self::TabByNumber => kept("1"),
            Self::NextWindow => kept("`"),
            Self::PreviousWindow => kept("~"),
            Self::WindowByNumber => match on.is_a_pages() {
                true => Vec::new(),
                false => vec![format!("{}-1", on.held_toward(Toward::Go))],
            },
            Self::To(toward, side) => {
                vec![format!("{}-{}", on.held_toward(toward), on.side(side))]
            }
            Self::Search => primary("k"),
            Self::Ask => primary("e"),
            Self::Launcher => match on {
                Keyboard::Mac => vec!["alt-space".to_owned()],
                Keyboard::Linux | Keyboard::MacPage | Keyboard::Page => Vec::new(),
            },
            Self::NetworkByNumber => match on {
                Keyboard::Mac => vec!["ctrl-1".to_owned()],
                Keyboard::MacPage => vec!["ctrl-cmd-1".to_owned()],
                Keyboard::Linux | Keyboard::Page => vec!["ctrl-alt-1".to_owned()],
            },
            Self::NetworkUp => vec!["alt-up".to_owned()],
            Self::NetworkDown => vec!["alt-down".to_owned()],
            Self::TextLarger => ["=", "+"].map(primary).concat(),
            Self::TextSmaller => primary("-"),
            Self::TextReset => primary("0"),
            Self::Settings => primary(","),
            Self::Help => primary("/"),
            Self::Quit => primary("q"),
        };
        read_all(&strokes)
    }

    fn chosen(self, prefs: &Prefs, on: Keyboard) -> Option<Vec<Keystroke>> {
        if self == Self::Launcher {
            let chord = prefs.launcher_shortcut.as_deref()?;
            return Some(read_chord(chord).into_iter().collect());
        }
        prefs
            .shortcuts
            .get(&One::App(self).kept_as(on))
            .map(|strokes| read_all(strokes))
    }
}

fn side_word(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
        Side::Top => "up",
        Side::Bottom => "down",
    }
}

fn read_all(strokes: &[String]) -> Vec<Keystroke> {
    let strokes = strokes.iter();
    strokes.filter_map(|stroke| read(stroke, mac())).collect()
}

fn is_a_function_key(key: &str) -> bool {
    let nth = key.strip_prefix('f').map(str::parse::<u8>);
    matches!(nth, Some(Ok(_)))
}

fn is_a_number(key: &str) -> bool {
    matches!(key.as_bytes(), [b'1'..=b'9'])
}

/// Whether one press would be both.
fn meet((one, key): (Does, &Keystroke), (other, its): (Does, &Keystroke)) -> bool {
    let among_ones = one.counts() & is_a_number(&its.key);
    let among_others = other.counts() & is_a_number(&key.key);
    let is_the_key = (key.key == its.key) | among_ones | among_others;
    is_the_key & (key.modifiers == its.modifiers)
}

/// A shortcut of the app's, or one its views hear for themselves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum One {
    App(Does),
    View(Heard),
}

impl From<Does> for One {
    fn from(does: Does) -> Self {
        Self::App(does)
    }
}

impl From<&One> for One {
    fn from(one: &One) -> Self {
        one.clone()
    }
}

impl Shortcut for One {
    type Key = Keystroke;

    fn meets(&self, key: &Keystroke, other: &Self, its: &Keystroke) -> bool {
        match (self, other) {
            (Self::App(one), Self::App(other)) => meet((*one, key), (*other, its)),
            (Self::View(one), Self::View(other)) => one.meets(key, other, its),
            (Self::App(_), Self::View(_)) | (Self::View(_), Self::App(_)) => false,
        }
    }

    fn stands(&self) -> usize {
        match self {
            Self::App(_) => 0,
            Self::View(heard) => heard.stands(),
        }
    }
}

impl One {
    pub(crate) fn word(&self) -> String {
        match self {
            Self::App(does) => does.word(),
            Self::View(heard) => heard.word(),
        }
    }

    pub(crate) fn name(&self, cx: &App) -> Words {
        match self {
            Self::App(does) => does.name().said(Tongue::of(cx)),
            Self::View(heard) => {
                let languages = ducktape_host::locale::languages(cx);
                Words::as_is(heard.says.name(&languages).to_owned())
            }
        }
    }

    pub(crate) fn counts(&self) -> bool {
        match self {
            Self::App(does) => does.counts(),
            Self::View(_) => false,
        }
    }

    fn is_typed(&self) -> bool {
        matches!(self, Self::View(heard) if heard.says.typing == Some(true))
    }

    fn kept_as(&self, on: Keyboard) -> String {
        format!("{}/{}", on.word(), self.word())
    }
}

/// The keys in force. A key the launcher was given that no press here reads as stands as typed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    pub(crate) on: Keyboard,
    own: Settled<One>,
    launcher: Option<String>,
}

impl Global for Held {}

pub(crate) type Picks = ducktape_host::shortcuts::Picks<One>;
pub(crate) type Holder = ducktape_host::shortcuts::Holder<One>;

impl Held {
    pub(crate) fn of(prefs: &Prefs, keeps_above: bool) -> Self {
        let on = Keyboard::here();
        let headless = prefs.layout_or_default() == Layout::Headless;
        let is_there = |does: &Does| match does {
            Does::KeepOnTop => keeps_above,
            Does::Quit => !on.is_a_pages(),
            Does::Launcher => headless & !on.is_a_pages(),
            _ => true,
        };
        let there = Group::EVERY.into_iter().flat_map(Group::holds);
        let there = there.filter(is_there).collect::<Vec<_>>();
        let mut held = Self::settle(on, &there, |does| does.chosen(prefs, on));
        held.launcher = held.chord(prefs.launcher_shortcut.as_deref());
        held
    }

    fn settle(
        on: Keyboard,
        there: &[Does],
        chosen: impl Fn(Does) -> Option<Vec<Keystroke>>,
    ) -> Self {
        let there = there.iter();
        Self {
            on,
            own: Settled::of(there.map(|&does| (does.into(), does.given(on), chosen(does)))),
            launcher: None,
        }
    }

    fn beside(&self, views: &[Hears], chosen: &Chosen) -> Self {
        let app = self.own.rows().map(|(one, own)| {
            let chosen = own.is_chosen.then(|| own.wanted.clone());
            (one.clone(), own.given.clone(), chosen)
        });
        let views = views.iter();
        let own = views.flat_map(|view| Heard::own_of(view.program, &view.shortcuts));
        let heard = Heard::acts().chain(own).map(|heard| {
            let given = heard.says.comes_with(mac());
            let chosen = chosen.keys_of(&heard, mac());
            (One::View(heard), given, chosen)
        });
        Self {
            on: self.on,
            own: Settled::of(app.chain(heard)),
            launcher: self.launcher.clone(),
        }
    }

    /// What the system is asked to hold for the launcher: a key typed by hand in an older app may be
    /// one no press here reads as, and is asked for as it was typed.
    fn chord(&self, chosen: Option<&str>) -> Option<String> {
        let own = self.own(Does::Launcher)?;
        let unread = chosen.filter(|chord| !chord.is_empty() & read_chord(chord).is_none());
        unread
            .map(str::to_owned)
            .or_else(|| own.keys.first().map(write_chord))
    }

    fn own(&self, one: impl Into<One>) -> Option<&Own<Keystroke>> {
        self.own.own(&one.into())
    }

    pub(crate) fn launcher(&self) -> Option<&str> {
        self.launcher.as_deref()
    }

    pub(crate) fn is_there(&self, one: impl Into<One>) -> bool {
        self.own(one).is_some()
    }

    pub(crate) fn is_chosen(&self, one: impl Into<One>) -> bool {
        self.own(one).is_some_and(|own| own.is_chosen)
    }

    pub(crate) fn keys(&self, one: impl Into<One>) -> &[Keystroke] {
        self.own.keys(&one.into())
    }

    pub(crate) fn every_key(&self) -> impl Iterator<Item = (Does, &Keystroke)> {
        let every = self.own.every_key();
        every.filter_map(|(one, key)| match one {
            One::App(does) => Some((*does, key)),
            One::View(_) => None,
        })
    }

    pub(crate) fn hears(&self, does: Does, press: &Keystroke) -> bool {
        let mut every = self.every_key();
        every.any(|(own, key)| is_the_press(key, press) & (own == does))
    }

    fn unread(&self, one: &One) -> Option<String> {
        let is_the_launcher = *one == One::App(Does::Launcher);
        let stands_alone = is_the_launcher & self.own.keys(one).is_empty();
        self.launcher().filter(|_| stands_alone).map(str::to_owned)
    }

    pub(crate) fn labels(&self, one: impl Into<One>) -> Vec<String> {
        let one = one.into();
        let keys = self.own.keys(&one).iter();
        let said = keys.map(|key| self.on.says_for(&one, key));
        self.unread(&one).into_iter().chain(said).collect()
    }

    pub(crate) fn aloud(&self, one: impl Into<One>) -> Vec<String> {
        let one = one.into();
        let keys = self.own.keys(&one).iter();
        let said = keys.map(|key| self.on.aloud(&one, key));
        self.unread(&one).into_iter().chain(said).collect()
    }

    pub(crate) fn label(&self, one: impl Into<One>) -> Option<String> {
        self.labels(one).into_iter().next()
    }

    /// The key of the one so many after the first, of a shortcut that counts.
    pub(crate) fn nth(&self, does: Does, nth: usize) -> Option<String> {
        let key = self.keys(does).first().filter(|_| nth < 9)?;
        Some(format!("{}{}", self.on.held(key.modifiers), nth + 1))
    }

    /// Several shortcuts in one line, what they are held with said once where it is the same.
    pub(crate) fn together(&self, several: &[Does]) -> Option<String> {
        let keys = several.iter().filter_map(|&does| self.keys(does).first());
        let keys: Vec<&Keystroke> = keys.collect();
        let first = keys.first()?;
        let is_one_hold = keys.iter().all(|key| key.modifiers == first.modifiers);
        let arrows = |key: &&Keystroke| matches!(&*key.key, "left" | "right" | "up" | "down");
        let runs_on = self.on.is_a_macs() & keys.iter().all(arrows);
        let held = self.on.held(first.modifiers);
        let caps = keys.iter().map(|key| self.on.cap(&key.key));
        Some(match (is_one_hold, runs_on, self.on.is_a_macs()) {
            (true, true, _) => format!("{held}{}", caps.collect::<String>()),
            (true, false, false) => format!("{held}{}", caps.collect::<Vec<_>>().join(" ")),
            _ => {
                let said = keys.iter().map(|key| self.on.says(key));
                said.collect::<Vec<_>>().join(" ")
            }
        })
    }

    pub(crate) fn said(&self, one: &One, keys: &[Keystroke]) -> String {
        let said = keys.iter().map(|key| self.on.says_for(one, key));
        said.collect::<Vec<_>>().join(", ")
    }

    pub(crate) fn given(&self, one: &One) -> &[Keystroke] {
        self.own.own(one).map(|own| &*own.given).unwrap_or_default()
    }

    pub(crate) fn given_label(&self, one: &One) -> Option<String> {
        let said = self.said(one, self.given(one));
        (!said.is_empty()).then_some(said)
    }

    pub(crate) fn holders(&self, one: impl Into<One>, keys: &[Keystroke]) -> Vec<Holder> {
        self.own.holders(&one.into(), keys)
    }

    pub(crate) fn lost(&self, one: impl Into<One>) -> Vec<Holder> {
        let one = one.into();
        let wanted = self.own.own(&one).map(|own| &*own.wanted);
        self.own.holders(&one, wanted.unwrap_or_default())
    }

    pub(crate) fn pick(&self, one: impl Into<One>, keys: Option<Vec<Keystroke>>) -> Picks {
        self.own.pick(&one.into(), keys)
    }
}

pub(crate) fn chosen_for_views(prefs: &Prefs) -> Chosen {
    let on = Keyboard::here();
    let kept = prefs.shortcuts.iter();
    let here = kept.filter_map(|(name, keys)| Some((name.strip_prefix(on.word())?, keys)));
    let here = here.filter_map(|(name, keys)| Some((name.strip_prefix('/')?, keys)));
    let views = here.filter(|(word, _)| word.contains('/') | Act::parse(word).is_some());
    Chosen {
        keys: views
            .map(|(word, keys)| (word.to_owned(), keys.clone()))
            .collect(),
        mac: on.is_a_macs(),
    }
}

/// What Settings lists: the app's shortcuts, and those of each view a network in hand lists, by name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Listed {
    pub(crate) held: Held,
    pub(crate) views: Vec<Hears>,
}

impl Listed {
    pub(crate) fn read(nets: &Entity<Slice<Vec<Net>>>, reads: &Reads) -> Option<Self> {
        let held = reads.global::<Held>()?;
        let chosen = reads.global::<Chosen>()?;
        let nets = reads.read(nets).get().iter();
        let views = one_of_each_program(nets.flat_map(|net| reads.read(&net.rail).shortcuts()));
        Some(Self {
            held: held.beside(&views, chosen),
            views,
        })
    }

    fn has(&self, act: Act) -> bool {
        !self.that_have(act).is_empty()
    }

    pub(crate) fn finds(&self) -> Vec<One> {
        self.acts(|act| !is_writing(act))
    }

    pub(crate) fn writes(&self) -> Vec<One> {
        self.acts(is_writing)
    }

    fn acts(&self, is_among: impl Fn(Act) -> bool) -> Vec<One> {
        let acts = Act::ALL.into_iter().filter(|act| self.has(*act));
        let acts = acts.filter(|act| is_among(*act));
        acts.map(|act| One::View(Heard::act(act))).collect()
    }

    fn that_have(&self, act: Act) -> Vec<String> {
        let has = |view: &&Hears| {
            let mut shortcuts = view.shortcuts.iter();
            shortcuts.any(|one| one.which == Which::Act(act))
        };
        let views = self.views.iter().filter(has);
        views.map(|view| view.name.clone()).collect()
    }

    pub(crate) fn name_of(&self, program: &str) -> &str {
        let view = self.views.iter().find(|view| view.program == program);
        view.map(|view| &*view.name).unwrap_or_default()
    }

    pub(crate) fn about(&self, one: &One, cx: &App) -> Option<Words> {
        let t = Tongue::of(cx);
        let heard = match one {
            One::App(does) => {
                let about = does.about(self.held.on).map(|about| about.said(t));
                let instead = self
                    .instead_of(*does)
                    .map(|heard| self.said_instead(heard, cx));
                let lines: Vec<Words> = about.into_iter().chain(instead).collect();
                return (!lines.is_empty()).then(|| Words::joined(lines, " "));
            }
            One::View(heard) => heard,
        };
        match &heard.says.which {
            Which::Act(_) if one.is_typed() => None,
            Which::Act(act) => {
                let views = self.that_have(*act);
                Some(t.says(
                    format!("In {}.", in_line(&views, " and ")),
                    format!("{}에서 씁니다.", in_line(&views, ", ")),
                ))
            }
            Which::Own(_) => one
                .is_typed()
                .then(|| t.says("While you write.", "글을 쓰는 동안 씁니다.")),
        }
    }

    fn instead_of(&self, does: Does) -> impl Iterator<Item = &Heard> {
        let keys = self.held.keys(does);
        let heard = self.held.own.rows().filter_map(|(one, own)| match one {
            One::View(heard) => Some((heard, own)),
            One::App(_) => None,
        });
        let is_said = |heard: &Heard| match heard.says.which {
            Which::Act(act) => self.has(act),
            Which::Own(_) => true,
        };
        let heard = heard.filter(move |(heard, _)| is_said(heard));
        let instead = heard.filter(move |(_, own)| {
            let mut own = own.keys.iter();
            own.any(|its| keys.iter().any(|key| is_one_press((does, key), its)))
        });
        instead.map(|(heard, _)| heard)
    }

    fn said_instead(&self, heard: &Heard, cx: &App) -> Words {
        let t = Tongue::of(cx);
        let one = One::View(heard.clone());
        let (name, is_typed) = (one.name(cx), one.is_typed());
        let view = match &heard.says.which {
            Which::Act(_) if is_typed => {
                return t.says(
                    format!("While you write, this is {name}."),
                    format!("글을 쓰는 동안에는 {name} 키입니다."),
                );
            }
            Which::Act(act) => t.says(
                in_line(&self.that_have(*act), " and "),
                in_line(&self.that_have(*act), ", "),
            ),
            Which::Own(_) => {
                let program = heard.program.as_deref().unwrap_or_default();
                Words::as_is(self.name_of(program).to_owned())
            }
        };
        match is_typed {
            true => t.says(
                format!("While you write in {view}, this is {name}."),
                format!("{view}에서 글을 쓰는 동안에는 {name} 키입니다."),
            ),
            false => t.says(
                format!("In {view}, this is {name}."),
                format!("{view}에서는 {name} 키입니다."),
            ),
        }
    }
}

fn is_writing(act: Act) -> bool {
    match act {
        Act::Bold | Act::Italic | Act::Code => true,
        Act::Find => false,
    }
}

fn is_one_press((does, key): (Does, &Keystroke), its: &Keystroke) -> bool {
    let is_among = does.counts() & is_a_number(&its.key);
    ((key.key == its.key) | is_among) & (key.modifiers == its.modifiers)
}

pub(crate) fn in_line(names: &[String], before_the_last: &str) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => {
            format!("{}{before_the_last}{last}", first.join(", "))
        }
        _ => names.concat(),
    }
}

fn one_of_each_program<'a>(views: impl Iterator<Item = &'a Hears>) -> Vec<Hears> {
    let mut each: Vec<Hears> = Vec::new();
    for view in views {
        let Some(at) = each.iter().position(|one| one.program == view.program) else {
            each.push(view.clone());
            continue;
        };
        let known = &mut each[at].shortcuts;
        for shortcut in &view.shortcuts {
            if known.iter().all(|one| one.which != shortcut.which) {
                known.push(shortcut.clone());
            }
        }
    }
    each.sort_by_key(|view| view.name.to_lowercase());
    each
}

/// Every shortcut that has a key, as Help lists them: the four sides of one act in one line.
pub(crate) fn listed(held: &Held, headless: bool, t: Tongue) -> Vec<(Words, Words)> {
    let every = Group::EVERY.into_iter().flat_map(Group::holds);
    let lines = every
        .filter(|does| does.is_for(headless))
        .filter_map(|does| {
            let (keys, name) = match does {
                Does::To(toward, Side::Left) => (held.together(&toward.sides())?, toward.name()),
                Does::To(..) => return None,
                _ => {
                    let keys = held.labels(does);
                    let has_any = !keys.is_empty();
                    (has_any.then(|| keys.join(", "))?, does.name())
                }
            };
            let said = [
                Some(name.said(t)),
                does.about(held.on).map(|about| about.said(t)),
            ];
            let said = Words::joined(said.into_iter().flatten(), ". ");
            Some((Words::as_is(keys), said))
        });
    let fixed = fixed(t, held.on).into_iter();
    lines
        .chain(fixed.map(|(what, keys)| (keys, what)))
        .collect()
}

/// The keys of the shortcuts in `picks`, kept.
pub(crate) fn keep(picks: Picks, prefs: &Entity<Slice<Prefs>>, cx: &mut App) {
    let on = Keyboard::here();
    let (launcher, own): (Picks, Picks) = picks
        .into_iter()
        .partition(|(one, _)| *one == One::App(Does::Launcher));
    let own = own.into_iter().map(|(one, keys)| {
        let strokes = keys.map(|keys| keys.iter().map(|key| written(key, mac())).collect());
        (one.kept_as(on), strokes)
    });
    let own = own.collect::<Vec<_>>();
    prefs.update(cx, |prefs, cx| {
        if let Some((_, keys)) = launcher.into_iter().next() {
            let chord = keys.map(|keys| keys.first().map(write_chord).unwrap_or_default());
            prefs.set_launcher_shortcut(chord, cx);
        }
        prefs.set_shortcuts(own, cx);
    });
}

fn changed_here(prefs: &Prefs) -> impl Iterator<Item = &String> {
    let here = format!("{}/", Keyboard::here().word());
    let kept = prefs.shortcuts.keys();
    kept.filter(move |name| name.starts_with(&here))
}

pub(crate) fn any_changed(held: &Held, prefs: &Prefs) -> bool {
    held.is_chosen(Does::Launcher) | changed_here(prefs).next().is_some()
}

pub(crate) fn put_all_back(held: &Held, prefs: &Entity<Slice<Prefs>>, cx: &mut App) {
    let changed = changed_here(prefs.read(cx).get()).cloned();
    let as_they_came: Vec<_> = changed.map(|name| (name, None)).collect();
    let is_the_launchers = held.is_chosen(Does::Launcher);
    prefs.update(cx, |prefs, cx| {
        if is_the_launchers {
            prefs.set_launcher_shortcut(None, cx);
        }
        prefs.set_shortcuts(as_they_came, cx);
    });
}

pub(crate) fn label(does: Does, cx: &App) -> Option<String> {
    cx.try_global::<Held>()?.label(does)
}

pub(crate) fn hears(does: Does, press: &gpui_kit::Keystroke, cx: &App) -> bool {
    let press = ducktape_host::shortcuts::pressed(press);
    cx.try_global::<Held>()
        .is_some_and(|held| held.hears(does, &press))
}

pub(crate) fn aloud(does: Does, cx: &App) -> Option<String> {
    cx.try_global::<Held>()?.aloud(does).into_iter().next()
}

pub(crate) fn nth(does: Does, nth: usize, cx: &App) -> Option<String> {
    cx.try_global::<Held>()?.nth(does, nth)
}

/// The app's named acts and their keys: Search draws them on its rows, and an audit holds each
/// control of one of these names to its key.
pub(crate) fn chords(t: Tongue, cx: &App) -> Vec<(Words, String)> {
    let Some(held) = cx.try_global::<Held>() else {
        return Vec::new();
    };
    let own = [
        Does::NewWindow,
        Does::Search,
        Does::Help,
        Does::Alone,
        Does::KeepOnTop,
    ];
    let carried = Side::EVERY.map(|side| Does::To(Toward::Carry, side));
    let named = own.into_iter().chain(carried);
    named
        .filter_map(|does| Some((does.name().said(t), held.label(does)?)))
        .collect()
}

/// Why a press can be no shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unfit {
    /// It is how text is edited in every field.
    Edits(Both<&'static str>),
    /// It moves and picks.
    Moves,
    /// It types.
    Types,
    /// The browser has it before the page does.
    Browsers,
    /// This shortcut goes by a number.
    NoNumber,
    /// The system does not hand it to an app that is not in front.
    NotFromOutside,
}

const MOVES: [&str; 12] = [
    "left", "right", "up", "down", "tab", "enter", "escape", "home", "end", "pageup", "pagedown",
    "menu",
];

const ARROWS: [&str; 4] = ["left", "right", "up", "down"];

const BROWSERS: [&str; 4] = ["n", "t", "w", "tab"];

fn edits(key: &Keystroke, on: Keyboard) -> Option<Both<&'static str>> {
    let named = [
        ("c", Both::new("Copy", "복사")),
        ("x", Both::new("Cut", "잘라내기")),
        ("v", Both::new("Paste", "붙여넣기")),
        ("a", Both::new("Select all", "모두 선택")),
        ("z", Both::new("Undo", "실행 취소")),
        ("shift-z", Both::new("Redo", "다시 실행")),
    ];
    let mut named = named.into_iter();
    let edit = named.find(|(edit, _)| {
        let stroke = format!("{}-{edit}", on.primary());
        read_all(&[stroke]).first() == Some(key)
    });
    edit.map(|(_, name)| name)
}

fn came_with_its_like(given: &[Keystroke], key: &Keystroke) -> bool {
    let is_an_arrow = |key: &Keystroke| ARROWS.contains(&&*key.key);
    given.iter().any(|own| {
        let are_arrows = is_an_arrow(own) & is_an_arrow(key);
        are_arrows | (own.key == key.key)
    })
}

fn unfit_alone(one: &One, key: &Keystroke, given: &[Keystroke]) -> Option<Unfit> {
    let is_at_rest = matches!(one, One::View(heard) if heard.says.typing == Some(false));
    let is_a_letter = key.key.chars().count() == 1;
    let moves = MOVES.contains(&&*key.key);
    match is_at_rest {
        true => (!is_a_letter & !came_with_its_like(given, key)).then_some(Unfit::Moves),
        false if moves => Some(Unfit::Moves),
        false => Some(Unfit::Types),
    }
}

pub(crate) fn unfit(one: impl Into<One>, key: &Keystroke, held: &Held) -> Option<Unfit> {
    let (one, on) = (one.into(), held.on);
    let Modifiers {
        control,
        alt,
        platform,
        ..
    } = key.modifiers;
    let is_held = control | alt | platform;
    if !is_held & !is_a_function_key(&key.key) {
        let given = held.own.own(&one).map(|own| &*own.given);
        return unfit_alone(&one, key, given.unwrap_or_default());
    }
    if let Some(edit) = edits(key, on) {
        return Some(Unfit::Edits(edit));
    }
    let is_a_browsers = BROWSERS.contains(&&*key.key) | is_a_number(&key.key);
    if on.is_a_pages() & control & !alt & is_a_browsers {
        return Some(Unfit::Browsers);
    }
    if one.counts() & !is_a_number(&key.key) {
        return Some(Unfit::NoNumber);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let is_given = crate::tray::gives(&write_chord(key));
    #[cfg(target_arch = "wasm32")]
    let is_given = true;
    let is_the_launcher = one == One::App(Does::Launcher);
    (is_the_launcher & !is_given).then_some(Unfit::NotFromOutside)
}

/// The press as a shortcut keeps it: one that counts by the 1 of its numbers.
pub(crate) fn as_kept(one: impl Into<One>, press: &Keystroke) -> Keystroke {
    Keystroke {
        modifiers: press.modifiers,
        key: match one.into().counts() & is_a_number(&press.key) {
            true => "1".to_owned(),
            false => press.key.clone(),
        },
        key_char: None,
    }
}

const CHORDED: [(&str, &str); 26] = [
    ("space", "Space"),
    ("enter", "Enter"),
    ("tab", "Tab"),
    ("escape", "Escape"),
    ("backspace", "Backspace"),
    ("delete", "Delete"),
    ("insert", "Insert"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "PageUp"),
    ("pagedown", "PageDown"),
    ("up", "ArrowUp"),
    ("down", "ArrowDown"),
    ("left", "ArrowLeft"),
    ("right", "ArrowRight"),
    (",", "Comma"),
    (".", "Period"),
    ("/", "Slash"),
    (";", "Semicolon"),
    ("-", "Minus"),
    ("=", "Equal"),
    ("`", "Backquote"),
    ("'", "Quote"),
    ("[", "BracketLeft"),
    ("]", "BracketRight"),
    ("\\", "Backslash"),
];

/// Each symbol Shift gives, with the key it is on.
const SHIFTED: [(&str, &str); 21] = [
    ("~", "`"),
    ("!", "1"),
    ("@", "2"),
    ("#", "3"),
    ("$", "4"),
    ("%", "5"),
    ("^", "6"),
    ("&", "7"),
    ("*", "8"),
    ("(", "9"),
    (")", "0"),
    ("_", "-"),
    ("+", "="),
    ("{", "["),
    ("}", "]"),
    ("|", "\\"),
    (":", ";"),
    ("\"", "'"),
    ("<", ","),
    (">", "."),
    ("?", "/"),
];

/// `Ctrl+Alt+K`: how the launcher's key is kept and asked of the system, which knows a key by its
/// place, those of a US keyboard, and so ~ as Shift and `.
fn write_chord(key: &Keystroke) -> String {
    let Modifiers {
        control,
        alt,
        shift,
        platform,
        ..
    } = key.modifiers;
    let shifted = SHIFTED.iter().find(|(symbol, _)| *symbol == key.key);
    let placed = shifted.map_or(&*key.key, |(_, placed)| *placed);
    let held = [
        (control, "Ctrl+"),
        (alt, "Alt+"),
        (shift | shifted.is_some(), "Shift+"),
        (platform, "Super+"),
    ];
    let held = held.into_iter().filter(|(is_held, _)| *is_held);
    let held: String = held.map(|(_, name)| name).collect();
    let named = CHORDED.iter().find(|(own, _)| *own == placed);
    let key = named.map_or_else(|| placed.to_uppercase(), |(_, name)| (*name).to_owned());
    format!("{held}{key}")
}

fn read_chord(chord: &str) -> Option<Keystroke> {
    let mut parts: Vec<&str> = chord.split('+').map(str::trim).collect();
    let key = parts.pop().filter(|key| !key.is_empty())?;
    let mut modifiers = Modifiers::none();
    for part in parts {
        match &*part.to_ascii_uppercase() {
            "CTRL" | "CONTROL" => modifiers.control = true,
            "ALT" | "OPTION" => modifiers.alt = true,
            "SHIFT" => modifiers.shift = true,
            "SUPER" | "META" | "CMD" | "COMMAND" => modifiers.platform = true,
            _ => return None,
        }
    }
    let named = CHORDED.iter().find(|(own, name)| {
        name.eq_ignore_ascii_case(key)
            | name.eq_ignore_ascii_case(&format!("Arrow{key}"))
            | (*own == key)
    });
    let bare = key.strip_prefix("Key").or(key.strip_prefix("Digit"));
    let key = match named {
        Some((own, _)) => (*own).to_owned(),
        None => bare.unwrap_or(key).to_ascii_lowercase(),
    };
    let is_read = named.is_some() | is_a_function_key(&key) | (key.chars().count() == 1);
    let mut shifted = SHIFTED.iter();
    let shifted = shifted.find(|(_, placed)| modifiers.shift & (*placed == key));
    modifiers.shift &= shifted.is_none();
    is_read.then_some(Keystroke {
        modifiers,
        key: shifted.map_or(key, |(symbol, _)| (*symbol).to_owned()),
        key_char: None,
    })
}

/// What no shortcut can take, each with its keys.
pub(crate) fn fixed(t: Tongue, on: Keyboard) -> Vec<(Words, Words)> {
    let held = on.held(match on {
        Keyboard::Mac => Modifiers::command(),
        Keyboard::Linux | Keyboard::MacPage | Keyboard::Page => Modifiers::control(),
    });
    let with = |keys: &str| Words::as_is(format!("{held}{keys}"));
    vec![
        (
            t.says("Move and pick", "옮겨 다니고 고르기"),
            t.says("Arrows, Tab, Enter", "화살표, Tab, Enter"),
        ),
        (
            t.says("Close search, a menu or settings", "검색, 메뉴, 설정 닫기"),
            Words::as_is("Esc"),
        ),
        (
            t.says(
                "In a text editor, move on (Tab alone indents)",
                "글 편집기에서 다음으로 넘어가기(Tab만 누르면 들여쓰기)",
            ),
            t.says("Esc, then Tab", "Esc 다음 Tab"),
        ),
        (
            t.says("Copy, cut and paste", "복사, 잘라내기, 붙여넣기"),
            with("C, X, V"),
        ),
        (t.says("Select all", "모두 선택"), with("A")),
        (t.says("Undo", "실행 취소"), with("Z")),
        (
            t.says("Back and forward with a mouse", "마우스로 뒤로, 앞으로"),
            t.says("Side buttons", "옆 버튼"),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYBOARDS: [Keyboard; 4] = [
        Keyboard::Mac,
        Keyboard::Linux,
        Keyboard::MacPage,
        Keyboard::Page,
    ];

    fn every() -> Vec<Does> {
        let every = Group::EVERY.into_iter().flat_map(Group::holds);
        every.collect()
    }

    fn comes(on: Keyboard) -> Held {
        Held::settle(on, &every(), |_| None)
    }

    fn with(chosen: &[(Does, &[&str])]) -> Held {
        Held::settle(Keyboard::Linux, &every(), |does| {
            let (_, strokes) = chosen.iter().find(|(own, _)| *own == does)?;
            Some(strokes.iter().map(|stroke| key(stroke)).collect())
        })
    }

    fn key(stroke: &str) -> Keystroke {
        read(stroke, mac()).unwrap()
    }

    fn whose(holders: Vec<Holder>) -> Vec<Does> {
        let does = holders.into_iter().filter_map(|holder| match holder.one {
            One::App(does) => Some(does),
            One::View(_) => None,
        });
        does.collect()
    }

    /// `picks` as the prefs would keep them over `chosen`.
    fn after(chosen: &[(Does, &[&str])], picks: Picks) -> Held {
        let kept = |does: Does| {
            let picked = picks.iter().find(|(own, _)| *own == One::App(does));
            let stood = || {
                let (_, strokes) = chosen.iter().find(|(own, _)| *own == does)?;
                Some(strokes.iter().map(|stroke| key(stroke)).collect())
            };
            picked.map_or_else(stood, |(_, keys)| keys.clone())
        };
        Held::settle(Keyboard::Linux, &every(), kept)
    }

    #[test]
    fn no_two_shortcuts_come_with_one_key() {
        for on in KEYBOARDS {
            let every = every()
                .into_iter()
                .flat_map(|does| does.given(on).into_iter().map(move |key| (does, key)));
            let every: Vec<(Does, Keystroke)> = every.collect();
            for (nth, (does, key)) in every.iter().enumerate() {
                let met = every[nth + 1..]
                    .iter()
                    .find(|(other, its)| (other != does) & meet((*does, key), (*other, its)));
                assert_eq!(met, None, "{on:?}: {does:?} comes with {key:?} as well");
            }
        }
    }

    /// The platforms keep Shift with a letter and a named key alone, so any other key written with it
    /// would be heard by no press.
    #[test]
    fn every_key_is_written_as_the_platforms_hand_it_on() {
        for on in KEYBOARDS {
            for key in every().into_iter().flat_map(|does| does.given(on)) {
                let is_one = key.key.chars().count() == 1;
                let is_a_symbol = is_one & (key.key.to_lowercase() == key.key.to_uppercase());
                assert!(!(is_a_symbol & key.modifiers.shift), "{on:?}: {key:?}");
            }
        }
    }

    #[test]
    fn a_symbol_with_shift_in_it_is_taken_and_lost_as_the_one_key_it_is() {
        let held = with(&[(Does::Search, &["ctrl-~"])]);
        assert_eq!(held.labels(Does::Search), ["Ctrl ~"]);
        assert_eq!(held.labels(Does::PreviousWindow), [""; 0]);
        assert_eq!(whose(held.lost(Does::PreviousWindow)), [Does::Search]);

        let as_it_came = comes(Keyboard::Linux);
        let by = as_it_came.holders(Does::Search, &[key("ctrl-+")]);
        assert_eq!(as_it_came.said(&by[0].one, &by[0].left), "Ctrl =");
        assert_eq!(whose(by), [Does::TextLarger]);
        let held = with(&[(Does::Search, &["ctrl-+"])]);
        assert_eq!(held.labels(Does::TextLarger), ["Ctrl ="]);
        assert_eq!(whose(held.lost(Does::TextLarger)), [Does::Search]);
    }

    #[test]
    fn every_shortcut_has_a_name_of_its_own_to_be_kept_by() {
        let acts = Act::ALL.map(|act| act.as_str().to_owned());
        let own = every().into_iter().map(Does::word);
        let mut words: Vec<String> = own.chain(acts).collect();
        let count = words.len();
        words.sort();
        words.dedup();
        assert_eq!(words.len(), count);
    }

    #[test]
    fn keys_read_as_each_platform_writes_them() {
        let carry = Does::To(Toward::Carry, Side::Left);
        let size = Does::To(Toward::Size, Side::Bottom);
        let read = |on: Keyboard, does: Does| comes(on).labels(does).join(", ");
        for (does, mac, linux, mac_page, page) in [
            (
                Does::NewWindow,
                "⌘T, ⌘N",
                "Ctrl T, Ctrl N",
                "⌃T, ⌃N",
                "Alt T, Alt N",
            ),
            (Does::Search, "⌘K", "Ctrl K", "⌘K", "Ctrl K"),
            (
                Does::KeepOnTop,
                "⌘⇧T",
                "Ctrl Shift T",
                "⌘⇧T",
                "Ctrl Shift T",
            ),
            (Does::Back, "⌘[", "Alt ←", "⌘[", "Alt ←"),
            (
                Does::PreviousTab,
                "⌃⇧Tab",
                "Ctrl Shift Tab",
                "⌃⇧Tab",
                "Ctrl Shift Tab",
            ),
            (Does::TabByNumber, "⌘1–9", "Ctrl 1–9", "⌃1–9", "Alt 1–9"),
            (Does::PreviousWindow, "⌘~", "Ctrl ~", "⌃~", "Alt ~"),
            (
                Does::TextLarger,
                "⌘=, ⌘+",
                "Ctrl =, Ctrl +",
                "⌘=, ⌘+",
                "Ctrl =, Ctrl +",
            ),
            (Does::WindowByNumber, "⌥⌘1–9", "Alt 1–9", "", ""),
            (
                Does::NetworkByNumber,
                "⌃1–9",
                "Ctrl Alt 1–9",
                "⌃⌘1–9",
                "Ctrl Alt 1–9",
            ),
            (carry, "⌥⌘⇧←", "Ctrl Alt H", "⌃⌥⇧←", "Ctrl Alt H"),
            (size, "⌃⌘↓", "Alt Shift J", "⌃⌘↓", "Alt Shift J"),
            (Does::Launcher, "⌥Space", "", "", ""),
            (
                Does::Alone,
                "⌘⇧↩",
                "Ctrl Shift Enter, Ctrl Alt Enter",
                "⌘⇧↩",
                "Ctrl Shift Enter, Ctrl Alt Enter",
            ),
        ] {
            let written = KEYBOARDS.map(|on| read(on, does));
            assert_eq!(written, [mac, linux, mac_page, page], "{does:?}");
        }
        let go = Toward::Go.sides();
        assert_eq!(
            comes(Keyboard::Mac).together(&go).as_deref(),
            Some("⌥⌘←↓↑→")
        );
        assert_eq!(
            comes(Keyboard::Linux).together(&go).as_deref(),
            Some("Alt H J K L")
        );
        let mixed = with(&[(Does::To(Toward::Go, Side::Left), &["f7"])]);
        assert_eq!(mixed.together(&go).as_deref(), Some("F7 Alt J Alt K Alt L"));
        assert_eq!(
            comes(Keyboard::Linux).nth(Does::TabByNumber, 2).as_deref(),
            Some("Ctrl 3")
        );
        assert_eq!(comes(Keyboard::Linux).nth(Does::TabByNumber, 9), None);
    }

    #[test]
    fn a_chosen_key_wins_over_the_one_a_shortcut_came_with() {
        let held = with(&[(Does::Help, &["ctrl-k"])]);
        assert_eq!(held.labels(Does::Help), ["Ctrl K"]);
        assert_eq!(held.labels(Does::Search), [""; 0]);
        let search = One::App(Does::Search);
        let by = held.holders(&search, held.given(&search));
        assert_eq!(whose(by), [Does::Help]);
        assert!(held.is_chosen(Does::Help) & !held.is_chosen(Does::Search));
    }

    #[test]
    fn a_number_is_any_of_them_where_a_shortcut_counts() {
        let held = comes(Keyboard::Linux);
        let four = [key("ctrl-4")];
        assert_eq!(
            whose(held.holders(Does::Search, &four)),
            [Does::TabByNumber]
        );
        assert_eq!(held.holders(Does::TabByNumber, &four), []);
        let chosen: [(Does, &[&str]); 2] =
            [(Does::Search, &["ctrl-4"]), (Does::Help, &["ctrl-5", "f9"])];
        let held = with(&chosen);
        let tabs = One::App(Does::TabByNumber);
        assert_eq!(held.labels(&tabs), [""; 0]);
        let by = held.holders(&tabs, held.given(&tabs));
        let left = by.iter().map(|holder| held.said(&holder.one, &holder.left));
        assert_eq!(left.collect::<Vec<_>>(), ["", "F9"]);
        assert_eq!(whose(by), [Does::Search, Does::Help]);
        let back = after(&chosen, held.pick(&tabs, None));
        assert_eq!(back.labels(Does::Search), [""; 0]);
        assert_eq!(back.labels(Does::Help), ["F9"]);
        assert_eq!(
            as_kept(Does::TabByNumber, &key("ctrl-alt-7")),
            key("ctrl-alt-1")
        );
        assert_eq!(as_kept(Does::Search, &key("ctrl-alt-7")), key("ctrl-alt-7"));
    }

    #[test]
    fn a_key_moved_leaves_its_holder_and_comes_back_with_a_reset() {
        let chosen: [(Does, &[&str]); 1] = [(Does::Help, &["f9", "ctrl-k"])];
        let held = with(&chosen);
        let picks = held.pick(Does::Ask, Some(vec![key("ctrl-k")]));
        let by = held.holders(Does::Ask, &[key("ctrl-k")]);
        assert_eq!(held.said(&by[0].one, &by[0].left), "F9");
        assert_eq!(whose(by), [Does::Help]);
        let moved = after(&chosen, picks);
        assert_eq!(moved.labels(Does::Ask), ["Ctrl K"]);
        assert_eq!(moved.labels(Does::Help), ["F9"]);

        let chosen: [(Does, &[&str]); 1] = [(Does::Ask, &["ctrl-k"])];
        let held = with(&chosen);
        let back = after(&chosen, held.pick(Does::Search, None));
        assert_eq!(back.labels(Does::Search), ["Ctrl K"]);
        assert_eq!(
            back.labels(Does::Ask),
            [""; 0],
            "asked for by name, it was moved"
        );
    }

    /// Search was given Ctrl J on one computer and Help on another before the two met.
    #[test]
    fn one_key_chosen_twice_is_the_first_ones_in_the_table_everywhere() {
        let chosen: [(Does, &[&str]); 2] = [(Does::Help, &["ctrl-j"]), (Does::Search, &["ctrl-j"])];
        let held = with(&chosen);
        assert_eq!(held.labels(Does::Search), ["Ctrl J"]);
        assert_eq!(held.labels(Does::Help), [""; 0]);
        assert_eq!(whose(held.lost(Does::Help)), [Does::Search]);
        assert_eq!(held.lost(Does::Search), []);

        let asked = after(&chosen, held.pick(Does::Quit, Some(vec![key("ctrl-j")])));
        assert_eq!(
            asked.labels(Does::Quit),
            ["Ctrl J"],
            "the one asked for last"
        );
        assert_eq!(asked.lost(Does::Help), []);
    }

    #[test]
    fn the_key_it_came_with_is_no_choice() {
        let held = with(&[(Does::Search, &["f9"])]);
        let picks = held.pick(Does::Search, Some(vec![key("ctrl-k")]));
        assert_eq!(picks, [(Does::Search.into(), None)]);
    }

    fn hears(program: &'static str, name: &str, line: &str) -> Hears {
        let manifest = format!("{}{line}\n", "\n".repeat(22));
        Hears {
            program,
            name: name.to_owned(),
            shortcuts: view_wire::manifest::shortcuts(&manifest),
        }
    }

    fn views() -> Vec<Hears> {
        let writes = r#"[{"act":"bold"},{"act":"find"},{"id":"link","name":[["en","Link"],["ko","링크"]],"keys":["secondary-k"],"typing":true},{"id":"save","name":[["en","Save"]],"keys":["secondary-s"]}]"#;
        let draws = r#"[{"act":"find"},{"id":"pen","name":[["en","Pen"]],"keys":["d"],"typing":false},{"id":"fire","name":[["en","Fire"]],"keys":["space"],"typing":false},{"id":"aim","name":[["en","Aim"]],"keys":["left"],"typing":false}]"#;
        vec![
            hears("us/notes", "Notes", writes),
            hears("us/draws", "Draws", draws),
        ]
    }

    fn listed(chosen: &[(&str, &[&str])]) -> Listed {
        let keys = chosen.iter().map(|(word, strokes)| {
            let strokes = strokes.iter().map(|stroke| (*stroke).to_owned());
            ((*word).to_owned(), strokes.collect())
        });
        let chosen = Chosen {
            keys: keys.collect(),
            mac: false,
        };
        let views = views();
        Listed {
            held: comes(Keyboard::Linux).beside(&views, &chosen),
            views,
        }
    }

    fn of_a_view(word: &str) -> One {
        let views = views();
        let own = views.iter();
        let own = own.flat_map(|view| Heard::own_of(view.program, &view.shortcuts));
        let mut every = Heard::acts().chain(own);
        One::View(every.find(|heard| heard.word() == word).unwrap())
    }

    #[test]
    fn a_program_two_networks_run_is_listed_once_with_all_it_says_anywhere() {
        let older = hears("us/notes", "Notes", r#"[{"act":"bold"}]"#);
        let newer = views();
        let each = one_of_each_program([&older].into_iter().chain(&newer));
        let said = each.iter().map(|view| (&*view.name, view.shortcuts.len()));
        assert_eq!(said.collect::<Vec<_>>(), [("Draws", 4), ("Notes", 4)]);
    }

    #[test]
    fn a_views_key_is_never_the_apps_as_well_and_the_apps_row_says_what_it_is_there() {
        let listed = listed(&[("us/draws/pen", &["ctrl-k"])]);
        let search = Does::Search;
        assert_eq!(listed.held.labels(search), ["Ctrl K"]);
        assert_eq!(listed.held.labels(of_a_view("us/notes/link")), ["Ctrl K"]);
        let taken = [key("ctrl-k")];
        let by = |one: &str| listed.held.holders(of_a_view(one), &taken);
        assert_eq!(by("us/draws/pen"), []);
        let by: Vec<One> = by("find").into_iter().map(|holder| holder.one).collect();
        assert_eq!(by, ["us/notes/link", "us/draws/pen"].map(of_a_view));
        let instead: Vec<String> = listed.instead_of(search).map(Heard::word).collect();
        assert_eq!(instead, ["us/notes/link", "us/draws/pen"]);
        assert_eq!(listed.instead_of(Does::Help).count(), 0);
    }

    #[test]
    fn an_act_no_view_has_is_not_listed() {
        let listed = listed(&[]);
        assert_eq!(listed.writes(), [of_a_view("bold")]);
        assert_eq!(listed.finds(), [of_a_view("find")]);
        assert_eq!(listed.that_have(Act::Find), ["Notes", "Draws"]);
    }

    #[test]
    fn a_letter_alone_is_taken_only_by_what_is_heard_while_nobody_writes() {
        let held = listed(&[]).held;
        let unfit = |word: &str, stroke: &str| unfit(of_a_view(word), &key(stroke), &held);
        for (word, stroke) in [
            ("us/draws/pen", "x"),
            ("us/draws/pen", "!"),
            ("us/draws/pen", "shift-x"),
            ("us/draws/pen", "f5"),
            ("us/draws/pen", "ctrl-left"),
            ("us/draws/fire", "space"),
            ("us/draws/aim", "up"),
            ("us/notes/link", "ctrl-j"),
        ] {
            assert_eq!(unfit(word, stroke), None, "{word} {stroke}");
        }
        for (word, stroke) in [
            ("us/draws/pen", "space"),
            ("us/draws/pen", "left"),
            ("us/draws/pen", "enter"),
            ("us/draws/pen", "backspace"),
            ("us/draws/aim", "space"),
        ] {
            assert_eq!(unfit(word, stroke), Some(Unfit::Moves), "{word} {stroke}");
        }
        for word in ["us/notes/link", "us/notes/save", "bold"] {
            assert_eq!(unfit(word, "x"), Some(Unfit::Types), "{word}");
        }
        assert!(matches!(
            unfit("us/draws/pen", "ctrl-c"),
            Some(Unfit::Edits(_))
        ));
    }

    #[test]
    fn what_edits_moves_or_types_is_no_shortcut() {
        let held = comes(Keyboard::Linux);
        let unfit = |stroke: &str| unfit(Does::Search, &key(stroke), &held);
        assert!(matches!(unfit("ctrl-c"), Some(Unfit::Edits(_))));
        assert!(matches!(unfit("ctrl-shift-z"), Some(Unfit::Edits(_))));
        for moves in ["left", "shift-down", "enter", "home"] {
            assert_eq!(unfit(moves), Some(Unfit::Moves), "{moves}");
        }
        for types in ["a", "shift-a", "7", "/", "space"] {
            assert_eq!(unfit(types), Some(Unfit::Types), "{types}");
        }
        for fit in [
            "ctrl-shift-c",
            "alt-a",
            "f5",
            "shift-f5",
            "ctrl-n",
            "ctrl-left",
            "ctrl-~",
            "ctrl-!",
        ] {
            assert_eq!(unfit(fit), None, "{fit}");
        }
        for no_number in ["ctrl-j", "ctrl-!"] {
            let by_number = super::unfit(Does::TabByNumber, &key(no_number), &held);
            assert_eq!(by_number, Some(Unfit::NoNumber), "{no_number}");
        }
        let page = comes(Keyboard::Page);
        let in_a_page = super::unfit(Does::Search, &key("ctrl-n"), &page);
        assert_eq!(in_a_page, Some(Unfit::Browsers));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn the_launchers_key_is_one_the_system_can_hold() {
        let held = comes(Keyboard::here());
        let unfit = |stroke: &str| unfit(Does::Launcher, &key(stroke), &held);
        for given in [
            "ctrl-alt-k",
            "ctrl-shift-space",
            "alt-,",
            "ctrl-!",
            "ctrl-~",
        ] {
            assert_eq!(unfit(given), None, "{given}");
        }
        assert_eq!(unfit("ctrl-ü"), Some(Unfit::NotFromOutside));
    }

    #[test]
    fn a_launchers_key_reads_back_as_it_was_written() {
        for stroke in [
            "ctrl-alt-k",
            "alt-space",
            "ctrl-,",
            "cmd-shift-left",
            "f9",
            "ctrl-1",
            "ctrl-!",
            "ctrl-alt-~",
            "ctrl-+",
        ] {
            let chord = write_chord(&key(stroke));
            assert_eq!(read_chord(&chord), Some(key(stroke)), "{chord}");
        }
        assert_eq!(write_chord(&key("ctrl-alt-k")), "Ctrl+Alt+K");
        assert_eq!(write_chord(&key("ctrl-!")), "Ctrl+Shift+1");
        for (typed, stroke) in [
            ("Ctrl + Alt + KeyK", "ctrl-alt-k"),
            ("cmd+Shift+Left", "cmd-shift-left"),
            ("Alt+Digit3", "alt-3"),
            ("Ctrl+Shift+1", "ctrl-!"),
        ] {
            assert_eq!(read_chord(typed), Some(key(stroke)), "{typed}");
        }
        for unread in ["", "Ctrl+", "Ctrl+Nowhere", "Hyper+K"] {
            assert_eq!(read_chord(unread), None, "{unread:?}");
        }
    }

    #[test]
    fn the_launchers_key_is_there_only_where_the_app_is_in_separate_windows() {
        let prefs = |layout: Layout, chord: Option<&str>| Prefs {
            layout: Some(layout),
            launcher_shortcut: chord.map(str::to_owned),
            ..Prefs::load()
        };
        let launcher = |prefs: &Prefs| Held::of(prefs, false).launcher().map(str::to_owned);
        let chosen = Some("Ctrl+Alt+K");
        assert_eq!(launcher(&prefs(Layout::Sidebar, chosen)), None);
        assert_eq!(
            launcher(&prefs(Layout::Headless, chosen)).as_deref(),
            chosen
        );
        assert_eq!(launcher(&prefs(Layout::Headless, Some(""))), None);
        let unread = prefs(Layout::Headless, Some("Ctrl+Nowhere"));
        assert_eq!(launcher(&unread).as_deref(), Some("Ctrl+Nowhere"));
        let labels = Held::of(&unread, false).labels(Does::Launcher);
        assert_eq!(labels, ["Ctrl+Nowhere"], "what was typed is what is told");
    }
}
