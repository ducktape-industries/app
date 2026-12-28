//! The Settings tab, one scrolled page under the account's name: Account, This phone, Networks, Appearance, Memory,
//! Camera and microphone (the network's views allowed them, each with Remove, while there is one) and About. A network's
//! row opens its page, a view's row the view; Add a device and Add a network… open sheets; this phone's key and the
//! version are copied by a press on their row.

use super::drawn::{AccountDrawn, Heading};
use super::field::{Field, Under};
use super::look::{self, Labelled as _, Palette, Spoken as _};
use super::row::{self, Line, Row};
use super::{Root, about, app_icon, home, join, network, networks, notifications};
use ducktape_host::a11y::{self, Control as _, Patch};
use ducktape_host::backend::app_log::Launches;
use ducktape_host::backend::{Appearance, RecoveryWords, Retype, has_address};
use ducktape_host::contract::{self, KeyLevel, KeyStorage};
use ducktape_host::haptics::{Haptics, Pressed as _};
use ducktape_host::locale::{Both, Phrase, Tongue, Words, phrase};
use ducktape_host::ruler::{Marks, Ruler};
use ducktape_host::runtime::devices::{self, Allowed};
use ducktape_host::runtime::pages::Named;
use ducktape_host::runtime::{RailRow, intern, pages};
use ducktape_host::session::{
    DYNAMIC_TYPE_BODY, NetworkAction, Shared, TextSize, networks_of, view_bytes_typed, view_mib,
};
use ducktape_host::soft_keyboard;
use ducktape_host::text_input::TextInput;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, FocusHandle, FontWeight, InteractiveElement as _,
    ParentElement as _, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use view_wire::methods::Haptic;

/// What the tab draws from its slices: the heading, the rail's rows and the rest of what it shows.
#[derive(Clone)]
pub(super) struct Shown {
    pub(super) heading: Heading,
    pub(super) rows: Vec<RailRow>,
    pub(super) drawn: AccountDrawn,
    pub(super) devices_shown: bool,
    pub(super) app_log: Option<&'static Launches>,
    pub(super) shares_log: bool,
    pub(super) scroll: ScrollHandle,
    pub(super) ruler: Ruler,
    pub(super) stops: Stops,
}

/// The one Tab stop of each choice on the tab, whichever of its answers is picked.
#[derive(Clone)]
pub(super) struct Stops {
    appearance: FocusHandle,
    app_icon: FocusHandle,
    preset: FocusHandle,
    accent: FocusHandle,
    greys: FocusHandle,
    contrast: FocusHandle,
    emphasis: FocusHandle,
}

impl Stops {
    pub(super) fn new(cx: &gpui_kit::App) -> Self {
        let stop = || cx.focus_handle().tab_stop(true);
        Self {
            appearance: stop(),
            app_icon: stop(),
            preset: stop(),
            accent: stop(),
            greys: stop(),
            contrast: stop(),
            emphasis: stop(),
        }
    }
}

/// What the tab scrolls, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Account,
    Phone,
    Networks,
    Appearance,
    Memory,
    Devices,
    About,
}

impl Part {
    const EVERY: [Self; 7] = [
        Self::Account,
        Self::Phone,
        Self::Networks,
        Self::Appearance,
        Self::Memory,
        Self::Devices,
        Self::About,
    ];

    fn named(self) -> Named {
        let (key, name, beside) = match self {
            Self::Account => (
                "account",
                Both::new("Account", "계정"),
                Both::new("add a device, recovery", "기기 추가, 복구"),
            ),
            Self::Phone => (
                "phone",
                Both::new("This phone", "이 휴대폰"),
                Both::new("notifications, keys, log", "알림, 키, 로그"),
            ),
            Self::Networks => (
                "networks",
                Both::new("Networks", "네트워크"),
                Both::new("add, leave, order", "추가, 나가기, 순서"),
            ),
            Self::Appearance => (
                "appearance",
                Both::new("Appearance", "모양"),
                Both::new(
                    "theme, dark mode, colours, text size, vibration",
                    "테마, 다크 모드, 색, 글자 크기, 진동",
                ),
            ),
            Self::Memory => (
                "memory",
                Both::new("Memory", "메모리"),
                Both::new("the most a program may use", "프로그램이 쓸 수 있는 최대치"),
            ),
            Self::Devices => (
                "devices",
                Both::new("Camera and microphone", "카메라와 마이크"),
                Both::new("programs you allowed", "사용을 허락한 프로그램"),
            ),
            Self::About => (
                "about",
                Both::new("About", "정보"),
                Both::new("version, privacy policy", "버전, 개인정보 처리방침"),
            ),
        };
        Named { key, name, beside }
    }

    pub(super) fn of_key(key: &str) -> Option<Self> {
        Self::EVERY.into_iter().find(|part| part.named().key == key)
    }

    fn heading(self, palette: Palette, t: Tongue) -> Div {
        let Named { key, name, .. } = self.named();
        about::section(
            format!("account/section/{key}"),
            name.said(t),
            None,
            palette,
        )
    }
}

pub(super) fn tell_own_pages(cx: &gpui_kit::App) {
    let named = Part::EVERY.map(Part::named).into_iter();
    pages::publish(named.chain([pages::RECOVERY_WORDS]), Tongue::of(cx));
}

const THE_MOST: Both<&'static str> = Both::new("This phone's most", "이 휴대폰의 최대치");

/// The Program memory field as the tab draws it, and in debug mode what each open program costs.
pub(super) struct ViewMemory<'a> {
    pub(super) input: &'a Entity<InputState>,
    pub(super) focused: bool,
    pub(super) refused: Option<Both<&'static str>>,
    pub(super) costs: Option<Div>,
}

pub(super) fn view_memory_field(
    shared: &Shared,
    window: &mut Window,
    cx: &mut Context<Root>,
) -> (
    Entity<InputState>,
    Entity<TextInput<InputMode>>,
    Subscription,
) {
    let most = THE_MOST.said(Tongue::of(cx));
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(most));
    let chosen = shared.prefs.read(cx).get().view_bytes;
    let held = chosen.map(view_mib).unwrap_or_default();
    input.update(cx, |input, cx| input.set_value(held, window, cx));
    let keys = TextInput::new(&input, Default::default(), cx);
    let heard = cx.subscribe_in(
        &input,
        window,
        |root, input, event: &InputEvent, window, cx| match event {
            InputEvent::Change => {
                root.view_memory_refused = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                root.keep_view_memory(input, cx);
                if root.view_memory_refused.is_none() {
                    window.blur(cx);
                }
            }
            InputEvent::Focus => {
                soft_keyboard::raise(input.entity_id(), Default::default(), window)
            }
            InputEvent::Blur => {
                soft_keyboard::let_go(input.entity_id(), window, cx);
                root.keep_view_memory(input, cx);
            }
        },
    );
    (input, keys, heard)
}

impl Root {
    /// What the Program memory field holds as it is left or Return is pressed: kept and said so, or
    /// why it is not.
    fn keep_view_memory(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let typed = view_bytes_typed(&input.read(cx).value());
        self.view_memory_refused = typed.err();
        cx.notify();
        let Ok(bytes) = typed else {
            return;
        };
        let prefs = self.shared.prefs.clone();
        let changes = prefs.read(cx).get().view_bytes != bytes;
        if changes {
            prefs.update(cx, |prefs, cx| prefs.set_view_bytes(bytes, cx));
            let saved = phrase("Saved", "저장됨");
            (self.shared.toast).update(cx, |toast, cx| toast.done(saved, cx));
        }
    }
}

pub(super) fn version() -> String {
    let version = env!("CARGO_PKG_VERSION");
    match option_env!("DUCKTAPE_APP_COMMIT_TIME") {
        Some(build) => format!("{version} ({build})"),
        None => version.into(),
    }
}

fn allowed_about(network: &str, allowed: &[Allowed], palette: Palette, t: Tongue) -> Div {
    let said = match allowed.is_empty() {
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
    div()
        .debug_selector(|| "account/devices".to_owned())
        .py(px(look::gap::SM))
        .px(px(look::GUTTER))
        .child(caption(palette).says("account/devices/about", said))
}

fn allowed_view((view, held): &Allowed, palette: Palette, cx: &Context<Root>) -> Div {
    let t = Tongue::of(cx);
    let screen = view.screen();
    let remove = join::button(
        intern(&format!("account/devices/{}", view.program)),
        t.says("Remove", "제거"),
        join::Kind::Small,
        None,
        false,
        palette,
    )
    .aria_label(SharedString::from(
        t.says(format!("Remove {screen}"), format!("{screen} 허용 제거")),
    ));
    let holds = devices::titled(held).said(t);
    let screen = Words::as_is(screen);
    let id = SharedString::from(format!("account/devices/{}/held", view.program));
    let what = div()
        .id(id)
        .label(Words::joined([screen.clone(), holds.clone()], ". "))
        .flex_1()
        .min_w_0()
        .child(
            palette
                .text(look::BODY, FontWeight::NORMAL, palette.foreground())
                .child(screen),
        )
        .child(caption(palette).child(holds));
    let view = view.clone();
    div()
        .min_h(px(look::CONTROL))
        .flex()
        .items_center()
        .gap(px(look::gap::LG))
        .py(px(look::gap::SM))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
        .child(what)
        .child(remove.on_press(cx.listener(move |root, _, _, _| {
            root.devices_shown = true;
            devices::grants().remove(&view);
        })))
}

fn view_memory(memory: ViewMemory<'_>, palette: Palette, cx: &Context<Root>) -> Div {
    let t = Tongue::of(cx);
    let most = view_mib(ducktape_host::backend::device_view_bytes());
    let under = match memory.refused {
        Some(refused) => Under::Refused(refused.said(t)),
        None => Under::Hint(t.says(
            format!(
                "The most one program's view may hold. Empty is this phone's most, {most} MiB. A view opened after a change uses it."
            ),
            format!(
                "프로그램 하나의 화면이 쓸 수 있는 최대 메모리입니다. 비워 두면 이 휴대폰의 최대치인 {most} MiB입니다. 바꾼 값은 그 뒤에 여는 화면부터 적용됩니다."
            ),
        )),
    };
    let field = Field {
        input: memory.input,
        keys: Default::default(),
        id: "account/view-memory",
        label: t.says("Program memory, MiB", "프로그램 메모리, MiB"),
        placeholder: Some(THE_MOST.said(t)),
        mono: true,
        focused: memory.focused,
        required: false,
        private: false,
        under,
    };
    div()
        .py(px(look::gap::SM))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
        .child(field.drawn(palette, cx))
}

fn set_up_an_account(network: &str, palette: Palette, cx: &Context<Root>) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let title = t.says("Create or link an account", "계정 만들기 또는 연결");
    let said = t.says(
        format!("This phone's key has no account on {network}."),
        format!("이 휴대폰의 키에는 {network} 계정이 없습니다."),
    );
    Row::new("account/set-up", "icons/circle-user.svg", title, palette)
        .under(said)
        .opens()
        .on_press(cx.listener(|root, _, _, cx| {
            root.join.update(cx, |join, cx| join.open_from_settings(cx))
        }))
}

/// The tab, `storage` what the key store said for the keyring in hand: its
/// big title, then the rows and sections, scrolled.
pub fn tab(
    shared: &Shared,
    shown: Shown,
    storage: Option<&Result<KeyStorage, Phrase>>,
    mut memory: ViewMemory<'_>,
    palette: Palette,
    window: &Window,
    cx: &mut Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let Shown {
        heading,
        rows,
        drawn,
        devices_shown,
        app_log,
        shares_log,
        scroll,
        ruler,
        stops,
    } = shown;
    let lists_devices = devices_shown || !drawn.allowed.is_empty();
    let costs = memory.costs.take();
    let me = heading.me.clone();
    let (face, name, under) = match me.clone() {
        Some((number, name)) => (
            home::person(&name, &heading.face, 40., palette)
                .debug_selector(|| "account/face".into()),
            Words::as_is(name),
            t.says(
                format!("account {number} · {}", heading.network),
                format!("계정 {number} · {}", heading.network),
            ),
        ),
        None => (
            home::avatar("", 40., palette),
            t.says("No account yet", "아직 계정이 없습니다"),
            Words::as_is(heading.network.clone()),
        ),
    };
    let bar = palette.in_a_bar();
    let header = div()
        .h(px(look::HEADER))
        .flex_none()
        .flex()
        .items_center()
        .px(px(look::GUTTER))
        .child(div().flex_none().child(face))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px(px(look::gap::SM))
                .flex()
                .flex_col()
                .justify_center()
                .child(
                    bar.line(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                        .heads("account/title", 1, name),
                )
                .child(
                    bar.line(look::CAPTION, FontWeight::NORMAL, palette.muted())
                        .font_family(ducktape_host::fonts::FAMILY_MONO)
                        .says("account/under", home::caption(&heading, under, t)),
                ),
        );
    let account_program = drawn.view_of(abi::role::PROGRAMS, &rows);
    let mut program: Vec<Stateful<Div>> = Vec::new();
    if let Some(view) = account_program {
        let sections = [
            (
                "account/invite",
                "icons/user-plus.svg",
                t.says("Invite someone", "사람 초대"),
                t.says(
                    "A link or QR code that lets one person in.",
                    "한 사람이 들어올 수 있는 링크나 QR 코드를 만듭니다.",
                ),
                "invites",
            ),
            (
                "account/profile",
                "icons/key-round.svg",
                t.says("Profile and keys", "프로필과 키"),
                t.says("Your picture, name and keys.", "내 사진, 이름, 키입니다."),
                "account",
            ),
            (
                "account/agents",
                "icons/circle-user.svg",
                t.says("My agents", "내 에이전트"),
                t.says(
                    "The agents your account manages.",
                    "내 계정이 관리하는 에이전트입니다.",
                ),
                "agents",
            ),
            (
                "account/policies",
                "icons/lock.svg",
                t.says("Policies", "권한 정책"),
                t.says(
                    "Who may write what you own.",
                    "내 것을 누가 쓸 수 있는지 정합니다.",
                ),
                "policies",
            ),
        ];
        for (id, icon, title, said, route) in sections {
            let section = Row::new(id, icon, title, palette).under(said);
            let open = cx.listener(move |root, _, _, cx| root.open_at(view, route, cx));
            program.push(section.opens().on_press(open));
        }
    }
    let grouped: Vec<_> = (rows.iter())
        .filter(|row| {
            let ships_a_view = row.ships == ducktape_host::runtime::Ships::View;
            let in_settings = row.door == ducktape_host::runtime::Door::Settings;
            in_settings && ships_a_view && Some(row.program) != account_program
        })
        .map(|row| (row.program, Words::as_is(row.label.clone())))
        .collect();
    for (view, title) in grouped {
        let id = ducktape_host::runtime::intern(&format!("account/view/{view}"));
        let section = Row::new(id, "icons/key-round.svg", title, palette);
        let open = cx.listener(move |root, _, _, cx| {
            root.open(view, cx);
        });
        program.push(section.opens().on_press(open));
    }
    let on_an_account = me.is_some();
    let recovery = shared.account.read(cx).get().recovery;
    let retype = shared.account.read(cx).get().retypes_words();
    let add = me.map(|_| {
        let title = t.says("Add a device", "기기 추가");
        let said = t.says(
            "Approve a new device by the code it shows.",
            "새 기기에 나온 코드로 그 기기를 승인합니다.",
        );
        Row::new("account/add-device", "icons/smartphone.svg", title, palette)
            .under(said)
            .opens()
            .on_press(cx.listener(|root, _, window, cx| root.show_approve(window, cx)))
    });
    let add = match drawn.without_an_account {
        true => Some(set_up_an_account(&heading.network, palette, cx)),
        false => add,
    };
    let key = noded_client::hex::hex_decode(&drawn.signer_key)
        .ok()
        .filter(|key| !key.is_empty())
        .map(|key| {
            let short = design::short_hex(&drawn.signer_key);
            let fingerprint = noded_client::join::fingerprint(&key);
            t.says(
                format!("key {short} · fingerprint {fingerprint}"),
                format!("키 {short} · 지문 {fingerprint}"),
            )
        });
    let phone = Words::as_is(crate::os::phone());
    let phone =
        Row::new("account/phone", "icons/smartphone.svg", phone, palette).under(key.clone());
    let phone = match key {
        Some(key) => phone
            .copies(t)
            .on_press(cx.listener(move |root, _, _, cx| root.copy(key.to_string(), cx))),
        None => phone.words(),
    };
    let (kept, ok) = match storage {
        Some(Ok(storage)) => (
            t.says(
                format!("{} · keyring {}", words(storage, t), drawn.keyring),
                format!("{} · 키체인 {}", words(storage, t), drawn.keyring),
            ),
            storage.sealed,
        ),
        Some(Err(unread)) => (
            t.says(
                format!(
                    "{} · its level unread: {}",
                    crate::os::KEY_STORE,
                    unread.of(t)
                ),
                format!(
                    "{} · 보관 수준을 읽지 못했습니다: {}",
                    crate::os::KEY_STORE,
                    unread.of(t)
                ),
            ),
            false,
        ),
        None => (Words::as_is(crate::os::KEY_STORE), false),
    };
    let storage = t.says("Key storage", "키 보관");
    let storage = Row::new("account/key-storage", "icons/lock.svg", storage, palette)
        .under(kept)
        .badge(ok.then(|| t.says("OK", "안전")))
        .words();
    let share_log = app_log.map(|log| {
        let share = t.says("Share the app's log", "앱 로그 공유");
        let share_log = Row::new("account/share-log", "icons/file-text.svg", share, palette);
        match shares_log {
            true => {
                let said = t.says("Getting the log ready…", "로그를 준비하는 중…");
                Patch::default()
                    .busy()
                    .disabled()
                    .on(share_log.under(said).button())
            }
            false => share_log
                .under(t.says(
                    "The app's log and a record of how much each screen used this phone. Send it with a bug.",
                    "앱 로그와, 화면마다 이 휴대폰을 얼마나 썼는지 적은 기록입니다. 버그를 알릴 때 함께 보내세요.",
                ))
                .button()
                .on_press(cx.listener(move |root, _, _, cx| root.share_log(log, cx))),
        }
    });
    let another = t.says("Add a network…", "네트워크 추가…");
    let plus = row::lead("icons/plus.svg", look::SMALL_BUTTON, palette.muted());
    let add_network = Row::led("account/add-network", plus, another, palette)
        .button()
        .on_press(cx.listener(|root, _, window, cx| root.act(NetworkAction::Add, window, cx)));
    let on = shared.prefs.read(cx).get().debug;
    let debug_mode = t.says("Debug mode", "디버그 모드");
    let debug = Row::new("account/debug", "icons/gauge.svg", debug_mode, palette)
        .under(t.says(
            "What each program costs, under Memory.",
            "프로그램마다 쓰는 자원을 메모리 아래에 보여 줍니다.",
        ))
        .switch(on)
        .on_press(cx.listener(move |root, _, _, cx| {
            root.shared
                .prefs
                .update(cx, |prefs, cx| prefs.set_debug(!on, cx));
        }));
    let policy = t.says("Privacy policy", "개인정보 처리방침");
    let privacy = Row::new("account/privacy", "icons/file-text.svg", policy, palette)
        .opens()
        .on_press(|_, _, cx| contract::open_web_page(contract::PRIVACY_POLICY, cx));
    let titled = t.says("Version", "버전");
    let version = Row::new("account/version", "icons/info.svg", titled, palette)
        .under(Words::as_is(version()))
        .copies(t)
        .on_press(cx.listener(|root, _, _, cx| root.copy(version(), cx)));
    let account = div()
        .when(!program.is_empty(), |page| {
            page.child(Part::Account.heading(palette, t))
        })
        .children(program)
        .children(add)
        .children(make_a_recovery_key(
            on_an_account.then_some(recovery),
            palette,
            cx,
        ))
        .children(type_the_recovery_key(retype, palette, cx));
    let this_phone = div()
        .child(Part::Phone.heading(palette, t))
        .children(notifications::refused(palette, cx))
        .child(phone)
        .child(storage)
        .children(share_log);
    let networks = div()
        .child(Part::Networks.heading(palette, t))
        .children(network_rows(&drawn, palette, cx))
        .child(add_network);
    let looks = div()
        .child(Part::Appearance.heading(palette, t))
        .child(appearance(shared, &stops, palette, cx))
        .children(app_icon::picker(&stops.app_icon, palette, cx))
        .child(text_size(shared, &ruler, palette, window, cx))
        .child(look_rows(shared, &stops, palette, cx))
        .children(haptics_rows(shared, palette, cx))
        .child(debug);
    let held = div()
        .child(Part::Memory.heading(palette, t))
        .child(view_memory(memory, palette, cx))
        .children(costs);
    let devices = div().when(lists_devices, |page| {
        page.child(Part::Devices.heading(palette, t))
            .child(allowed_about(
                &drawn.networks.network,
                &drawn.allowed,
                palette,
                t,
            ))
            .children((drawn.allowed.iter()).map(|allowed| allowed_view(allowed, palette, cx)))
    });
    let about = div()
        .child(Part::About.heading(palette, t))
        .child(privacy)
        .child(version);
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(header)
        .child(
            look::scrolls("account", t.says("Account", "계정"), palette)
                .track_scroll(&scroll)
                .flex_1()
                .child(account)
                .child(this_phone)
                .child(networks)
                .child(looks)
                .child(held)
                .child(devices)
                .child(about),
        )
}

fn haptics_rows(shared: &Shared, palette: Palette, cx: &mut Context<Root>) -> Vec<Stateful<Div>> {
    let t = Tongue::of(cx);
    let phone = ducktape_host::contract::os();
    let now = shared.prefs.read(cx).get().haptics;
    let has_a_murmur = now.on && phone.feels(Haptic::Murmur);
    let every = phone.feels(Haptic::Tap).then(|| {
        haptics_row(
            ("account/haptics", "icons/vibrate.svg"),
            t.says("Haptics", "떨림"),
            t.says(
                "A light tap as you send, react or finish something.",
                "보내거나 반응을 붙이거나 일을 끝낼 때 손끝에 가볍게 톡 합니다.",
            ),
            now.on,
            Haptics { on: !now.on, ..now },
            palette,
            cx,
        )
    });
    let murmur = has_a_murmur.then(|| {
        haptics_row(
            ("account/haptics/murmur", "icons/activity.svg"),
            t.says("Feel an answer being written", "답이 써지는 손끝"),
            t.says(
                "A faint pulse for as long as an agent writes.",
                "에이전트의 답이 써지는 동안 아주 옅게 이어집니다.",
            ),
            now.murmur,
            Haptics {
                murmur: !now.murmur,
                ..now
            },
            palette,
            cx,
        )
    });
    every.into_iter().chain(murmur).collect()
}

fn haptics_row(
    (id, icon): (&'static str, &'static str),
    name: Words,
    said: Words,
    on: bool,
    turned: Haptics,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Stateful<Div> {
    let row = Row::new(id, icon, name, palette).under(said).switch(on);
    row.on_press(cx.listener(move |root, _, _, cx| {
        root.shared
            .prefs
            .update(cx, |prefs, cx| prefs.set_haptics(turned, cx));
    }))
}

fn appearance(shared: &Shared, stops: &Stops, palette: Palette, cx: &mut Context<Root>) -> Div {
    let t = Tongue::of(cx);
    let now = shared.prefs.read(cx).get().appearance;
    let choices = [
        (Appearance::System, Both::new("System", "시스템"), None),
        (Appearance::Light, Both::new("Light", "밝게"), None),
        (Appearance::Dark, Both::new("Dark", "어둡게"), None),
    ];
    let set: Set<Appearance> = |root, mode, cx| {
        root.shared
            .prefs
            .update(cx, |prefs, cx| prefs.set_appearance(mode, cx));
    };
    div()
        .pt(px(look::gap::XXS))
        .pb(px(look::gap::LG))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
        .child(ducktape_host::theme::Keeps)
        .child(picker(
            (
                "appearance",
                t.says("Appearance", "모양"),
                &stops.appearance,
            ),
            now,
            choices,
            true,
            palette,
            set,
            cx,
        ))
        .child(
            palette
                .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .mt(px(look::gap::SM))
                .says(
                    "appearance/about",
                    t.says(
                        format!(
                            "Light and dark come from {}'s setting. Every program follows it too.",
                            crate::os::SYSTEM
                        ),
                        format!(
                            "밝게와 어둡게는 {} 설정을 따릅니다. 모든 프로그램도 함께 따릅니다.",
                            crate::os::SYSTEM
                        ),
                    ),
                ),
        )
}

fn text_size(
    shared: &Shared,
    ruler: &Ruler,
    palette: Palette,
    window: &Window,
    cx: &Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let sizes = &DYNAMIC_TYPE_BODY;
    let prefs = shared.prefs.read(cx).get();
    let now = prefs.drawn_text_size().points();
    let chosen = prefs.text_size.is_some();
    let system_size = !chosen && !prefs.drawn_text_size().is_default();
    let marks = Marks {
        values: sizes,
        at: prefs.drawn_text_size().nearest_step(),
    };
    let prefs = shared.prefs.clone();
    let picks = std::rc::Rc::new(move |at: usize, cx: &mut gpui_kit::App| {
        let size = TextSize::at(sizes[at]);
        prefs.update(cx, |prefs, cx| prefs.set_text_size(size, cx));
    });
    let name = t.says("Text size", "글자 크기");
    let [_, line] = palette.letters().of(look::SECONDARY);
    let reset = div()
        .id("account/text-size/reset")
        .control(
            Role::Button,
            t.says("Reset text size", "글자 크기 원래대로"),
        )
        .debug_selector(|| "account/text-size/reset".to_owned())
        .min_h(px(look::HIT))
        .my((line - px(look::HIT)).min(px(0.)) / 2.)
        .flex()
        .items_center()
        .child(
            palette
                .text(look::SECONDARY, FontWeight::MEDIUM, palette.primary())
                .child(t.says("Reset", "원래대로")),
        );
    let reset =
        a11y::keyboard(reset, palette.foreground()).on_press(cx.listener(|root, _, window, cx| {
            root.text_ruler.focus(window, cx);
            root.shared
                .prefs
                .update(cx, |prefs, cx| prefs.set_text_size(None, cx));
        }));
    div()
        .pt(px(look::gap::MD))
        .pb(px(look::gap::LG))
        .px(px(look::GUTTER))
        .flex()
        .flex_col()
        .gap(px(look::gap::SM))
        .border_b_1()
        .border_color(palette.border())
        .child(
            palette
                .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .says("account/text-size/title", name.clone()),
        )
        .child(
            ruler
                .drawn("account/text-size", name, marks, picks, window, cx)
                .debug_selector(|| "account/text-size".to_owned()),
        )
        .child(
            div()
                .text_size(px(now as f32))
                .line_height(px(now as f32 * 1.4))
                .text_color(palette.foreground())
                .says(
                    "account/text-size/sample",
                    t.says(
                        "Rooms and pages read at this size.",
                        "대화와 페이지의 글이 이 크기로 보입니다.",
                    ),
                ),
        )
        .when(system_size, |column| {
            column.child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says(
                        "account/text-size/system",
                        t.says(
                            "Your device asks for this size.",
                            "기기 설정에서 고른 글자 크기입니다.",
                        ),
                    ),
            )
        })
        .when(chosen, |column| column.child(reset))
}

type Set<T> = fn(&Root, T, &mut Context<Root>);

/// The most answers in words that a small phone has room for side by side at any size of letters
/// that does not stack them itself ([`Palette::stacked`]).
const WORDS_ABREAST: usize = 3;

/// One choice among `choices`: a radio group called `name`, its answer `now` the Tab stop. It is
/// drawn 36 high and pressed in the 44 around that.
fn picker<T: Copy + PartialEq + 'static, const N: usize>(
    (group, name, stop): (&'static str, Words, &FocusHandle),
    now: T,
    choices: [(T, Both<&'static str>, Option<gpui_kit::Hsla>); N],
    worded: bool,
    palette: Palette,
    set: Set<T>,
    cx: &mut Context<Root>,
) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let values = choices.map(|(value, ..)| value);
    let at = values.iter().position(|value| *value == now);
    let crowded = worded && N > WORDS_ABREAST && palette.larger();
    let stacked = crowded || palette.stacked();
    let cells = choices
        .into_iter()
        .enumerate()
        .map(|(at, (value, title, swatch))| {
            let chosen = value == now;
            let (ink, weight) = match chosen {
                true => (palette.primary_foreground(), FontWeight::MEDIUM),
                false => (palette.muted(), FontWeight::NORMAL),
            };
            let id = SharedString::from(format!(
                "{group}/{}",
                title.of(Tongue::English).to_lowercase()
            ));
            let selector = id.clone();
            let drawn = div()
                .min_h(px(look::SMALL_BUTTON))
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(look::gap::XXS))
                .border_1()
                .border_color(palette.border_strong())
                .when(at + 1 < N, |cell| match stacked {
                    true => cell.border_b_0(),
                    false => cell.border_r_0(),
                })
                .when(chosen, |cell| cell.bg(palette.primary()))
                .children(swatch.map(|colour| {
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .bg(colour)
                        .when(chosen, |dot| dot.border_2().border_color(ink))
                }))
                .when(worded, |cell| {
                    cell.child(
                        palette
                            .text(look::SECONDARY, weight, ink)
                            .child(title.said(t)),
                    )
                });
            let pick = cx.listener(move |root, _, _, cx| set(root, value, cx));
            let choice = div()
                .id(id)
                .control(Role::RadioButton, title.said(t))
                .aria_toggled(chosen.into())
                .debug_selector(move || selector.to_string())
                .flex()
                .items_center()
                .map(|choice| match stacked {
                    true => choice.w_full().min_h(px(look::HIT)),
                    false => choice.flex_1().h_full(),
                })
                .active(|style| style.opacity(look::PRESSED))
                .child(drawn)
                .on_press(pick);
            a11y::roving_item(choice, chosen.then_some(stop), palette.foreground())
        });
    let picks = cx.listener(move |root, at: &usize, _, cx| set(root, values[*at], cx));
    let group = div()
        .id(group)
        .control(Role::RadioGroup, name)
        .flex()
        .map(|group| match stacked {
            true => group.flex_col(),
            false => group
                .h(px(look::HIT))
                .my(px((look::SMALL_BUTTON - look::HIT) / 2.)),
        })
        .children(cells);
    let arrows = match stacked {
        true => gpui_kit::accesskit::Orientation::Vertical,
        false => gpui_kit::accesskit::Orientation::Horizontal,
    };
    let active = [at.unwrap_or_default(), N];
    a11y::roving(group, stop, arrows, active, move |at, window, cx| {
        picks(&at, window, cx)
    })
}

fn look_rows(shared: &Shared, stops: &Stops, palette: Palette, cx: &mut Context<Root>) -> Div {
    use design::look::{Accent, Contrast, Emphasis, Greys, Preset};
    use ducktape_host::theme::hsla;
    let t = Tongue::of(cx);
    let prefs = shared.prefs.read(cx).get();
    let chosen = prefs.look;
    let system_contrast = prefs.drawn_look().contrast != chosen.contrast;
    let dark = gpui_kit::component::Theme::global(cx).is_dark();
    let set: Set<design::Look> = |root, picked, cx| {
        root.shared
            .prefs
            .update(cx, |prefs, cx| prefs.set_look(picked, cx));
    };
    let presets = [
        (Both::new("Original", "기본"), Preset::Original),
        (Both::new("Quiet", "차분하게"), Preset::Quiet),
        (Both::new("Paper", "종이"), Preset::Paper),
        (Both::new("Console", "콘솔"), Preset::Console),
        (Both::new("Tiles", "타일"), Preset::Tiles),
    ]
    .map(|(title, preset)| {
        let swatch = Some(hsla(preset.palette(dark).accent));
        (design::Look { preset, ..chosen }, title, swatch)
    });
    let preset_accent = chosen.preset.palette(dark).accent;
    let ink_accent = chosen.palette(dark).foreground;
    let accents = [
        (Both::new("Default", "기본"), Accent::Preset),
        (Both::new("Ink", "잉크"), Accent::Ink),
        (Both::new("Indigo", "남색"), Accent::Indigo),
        (Both::new("Terracotta", "테라코타"), Accent::Terracotta),
        (Both::new("Green", "초록"), Accent::Green),
        (Both::new("Blue", "파랑"), Accent::Blue),
        (Both::new("Purple", "보라"), Accent::Purple),
    ]
    .map(|(title, accent)| {
        let colour = match accent {
            Accent::Preset => preset_accent,
            Accent::Ink => ink_accent,
            _ => accent.color(dark).unwrap_or(preset_accent),
        };
        (design::Look { accent, ..chosen }, title, Some(hsla(colour)))
    });
    let greys = [
        (Both::new("Warm", "따뜻하게"), Greys::Warm),
        (Both::new("Neutral", "중립"), Greys::Neutral),
        (Both::new("Cool", "차갑게"), Greys::Cool),
    ]
    .map(|(title, greys)| (design::Look { greys, ..chosen }, title, None));
    let contrast = [
        (Both::new("Soft", "부드럽게"), Contrast::Soft),
        (Both::new("Standard", "표준"), Contrast::Standard),
        (Both::new("Crisp", "선명하게"), Contrast::Crisp),
    ]
    .map(|(title, contrast)| (design::Look { contrast, ..chosen }, title, None));
    let emphasis = [
        (Both::new("Regular", "보통"), Emphasis::Regular),
        (Both::new("Medium", "굵게"), Emphasis::Medium),
    ]
    .map(|(title, emphasis)| (design::Look { emphasis, ..chosen }, title, None));
    let row = |id: &'static str, label: Words, picker: Stateful<Div>| {
        let label = palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
            .says(SharedString::from(format!("{id}/title")), label);
        div()
            .flex()
            .flex_col()
            .gap(px(look::gap::XXS))
            .child(label)
            .child(picker)
    };
    let is_original = chosen == design::Look::default();
    let reset_ink = match is_original {
        true => palette.muted(),
        false => palette.primary(),
    };
    let original = t.says("Reset to Original", "원래대로 되돌리기");
    let [_, line] = palette.letters().of(look::SECONDARY);
    let reset = div()
        .id("look/reset")
        .control(Role::Button, original.clone())
        .debug_selector(|| "look/reset".to_owned())
        .min_h(px(look::HIT))
        .my((line - px(look::HIT)).min(px(0.)) / 2.)
        .flex()
        .items_center()
        .child(
            palette
                .text(look::SECONDARY, FontWeight::MEDIUM, reset_ink)
                .child(original),
        );
    let reset = match is_original {
        true => Patch::default().disabled().on(reset),
        false => a11y::keyboard(reset, palette.foreground())
            .on_press(cx.listener(move |root, _, _, cx| set(root, design::Look::default(), cx))),
    };
    div()
        .pt(px(look::gap::XXS))
        .pb(px(look::gap::LG))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
        .flex()
        .flex_col()
        .gap(px(look::gap::LG))
        .child(row(
            "look/preset",
            t.says("Colours", "색 구성"),
            picker(
                ("look/preset", t.says("Colours", "색 구성"), &stops.preset),
                chosen,
                presets,
                true,
                palette,
                set,
                cx,
            ),
        ))
        .child(row(
            "look/accent",
            t.says("Accent", "강조 색"),
            picker(
                ("look/accent", t.says("Accent", "강조 색"), &stops.accent),
                chosen,
                accents,
                false,
                palette,
                set,
                cx,
            ),
        ))
        .child(row(
            "look/greys",
            t.says("Greys", "회색 톤"),
            picker(
                ("look/greys", t.says("Greys", "회색 톤"), &stops.greys),
                chosen,
                greys,
                true,
                palette,
                set,
                cx,
            ),
        ))
        .child(
            row(
                "look/contrast",
                t.says("Contrast", "대비"),
                picker(
                    ("look/contrast", t.says("Contrast", "대비"), &stops.contrast),
                    chosen,
                    contrast,
                    true,
                    palette,
                    set,
                    cx,
                ),
            )
            .when(system_contrast, |row| {
                row.child(
                    palette
                        .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                        .says(
                            "look/contrast/about",
                            t.says(
                                "Your device asks for more contrast, so Standard draws as Crisp.",
                                "기기 설정에서 대비를 높여 두어, 표준으로 두면 선명하게 보입니다.",
                            ),
                        ),
                )
            }),
        )
        .child(row(
            "look/emphasis",
            t.says("Emphasis", "강조"),
            picker(
                ("look/emphasis", t.says("Emphasis", "강조"), &stops.emphasis),
                chosen,
                emphasis,
                true,
                palette,
                set,
                cx,
            ),
        ))
        .child(reset)
}

fn make_a_recovery_key(
    words: Option<RecoveryWords>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Option<Stateful<Div>> {
    words.map(|words| {
        let t = Tongue::of(cx);
        let title = pages::RECOVERY_WORDS.name.said(t);
        let said = match words.open_messages {
            true => t.says(
                "Words on paper, that add a device and open your old encrypted messages when \
                 no other is at hand.",
                "종이에 적어 두는 단어입니다. 다른 기기가 없을 때 이 단어로 기기를 추가하고 예전 \
                 암호화 메시지도 엽니다.",
            ),
            false => t.says(
                "Words on paper, that add a device when no other is at hand.",
                "종이에 적어 두는 단어입니다. 다른 기기가 없을 때 이 단어로 기기를 추가합니다.",
            ),
        };
        Row::new(
            "account/recovery-key",
            "icons/key-round.svg",
            title,
            palette,
        )
        .under(said)
        .opens()
        .on_press(cx.listener(|root, _, _, cx| {
            root.shared
                .account
                .update(cx, |account, cx| account.recovery_key_make(cx))
        }))
    })
}

fn type_the_recovery_key(
    retype: Option<Retype>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Option<Stateful<Div>> {
    retype.map(|retype| {
        let t = Tongue::of(cx);
        let (named, said) = match retype {
            Retype::OpenMessages => (
                t.says(
                    "Open messages with your recovery words",
                    "복구 단어로 메시지도 열 수 있게 하기",
                ),
                t.says(
                    "Type them once, and they open your old encrypted messages too.",
                    "단어를 한 번 입력하면 예전 암호화 메시지도 이 단어로 열 수 있습니다.",
                ),
            ),
            Retype::Move => (
                t.says("Register your recovery words again", "복구 단어 다시 등록"),
                t.says(
                    "Type them once, so a quantum computer can't forge their key.",
                    "단어를 한 번 입력하면 양자 컴퓨터도 위조할 수 없는 키로 바뀝니다.",
                ),
            ),
        };
        Row::new(
            "account/recovery-key-move",
            "icons/key-round.svg",
            named,
            palette,
        )
        .under(said)
        .opens()
        .on_press(cx.listener(|root, _, _, cx| {
            root.shared
                .account
                .update(cx, |account, cx| account.recover_show(cx))
        }))
    })
}

fn network_rows(drawn: &AccountDrawn, palette: Palette, cx: &Context<Root>) -> Vec<Stateful<Div>> {
    let t = Tongue::of(cx);
    let mut rows = Vec::new();
    let known = networks_of(&drawn.known, &drawn.networks);
    for (at, known) in known.iter().enumerate() {
        let key = network::key(known);
        let label = known.label();
        let id = intern(&format!("account/network/{at}"));
        let trouble =
            network::trouble(known, &drawn.networks, t).or_else(|| notifications::brief(known, cx));
        let node = known.node_in_use();
        let said = match trouble {
            Some(trouble) => Some(Line::new(trouble, palette.danger()).at(format!("{id}/trouble"))),
            None => has_address(&node.url).then(|| {
                let host = Words::as_is(node.host().to_owned());
                Line::new(host, palette.muted()).at(format!("{id}/host"))
            }),
        };
        let mark = networks::mark(&label, &known.mark, look::SMALL_BUTTON, palette);
        let current = known.current().then(|| t.says("Current", "현재"));
        let row = Row::led(id, mark, Words::as_is(label), palette)
            .title_in(FontWeight::MEDIUM, palette.foreground())
            .lines(said)
            .badge(current)
            .opens();
        let open = cx.listener(move |root, _, _, cx| root.show_network(key, cx));
        rows.push(row.on_press(open));
    }
    rows
}

fn caption(palette: Palette) -> Div {
    palette.text(look::CAPTION, FontWeight::NORMAL, palette.muted())
}

fn words(storage: &KeyStorage, t: Tongue) -> Words {
    match storage.level {
        KeyLevel::SecureEnclave => t.says(
            "Sealed by the Secure Enclave, hardware-backed",
            "Secure Enclave로 봉인, 하드웨어로 보호",
        ),
        KeyLevel::Keychain => t.says(
            "iOS Keychain, this device only, software-backed",
            "iOS 키체인, 이 기기에만, 소프트웨어로 보호",
        ),
        KeyLevel::OsKeyring => t.says("The system keyring", "시스템 키체인"),
        KeyLevel::File => t.says("A key file", "키 파일"),
        KeyLevel::Browser => t.says("This browser, not extractable", "이 브라우저, 꺼낼 수 없음"),
    }
}

pub(super) fn day(ms: u64, t: Tongue) -> Words {
    let seconds = i64::try_from(ms / 1000).unwrap_or(i64::MAX);
    let local = seconds.saturating_add(ducktape_host::runtime::local_offset(seconds));
    ducktape_host::runtime::day(u64::try_from(local).unwrap_or(0), t)
}

pub(super) fn minute(seconds: i64, t: Tongue) -> Words {
    let local = seconds.saturating_add(ducktape_host::runtime::local_offset(seconds));
    ducktape_host::runtime::minute(u64::try_from(local).unwrap_or(0), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_storage_reads_as_the_expo_builds_words() {
        let kept = |level, sealed| KeyStorage { sealed, level };
        let keychain = kept(KeyLevel::Keychain, false);
        assert_eq!(
            words(&keychain, Tongue::English),
            "iOS Keychain, this device only, software-backed"
        );
        let enclave = kept(KeyLevel::SecureEnclave, true);
        assert_eq!(
            words(&enclave, Tongue::Korean),
            "Secure Enclave로 봉인, 하드웨어로 보호"
        );
    }
}
