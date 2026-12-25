//! The Settings tab, one scrolled page under the account's name: Account, This phone, Networks, Appearance, Memory,
//! Camera and microphone (the network's views allowed them, each with Remove, while there is one) and About, the version
//! at its foot. A network's row opens its page, a view's row the view; Add a device and Add a network… open sheets.

use super::drawn::{AccountDrawn, Heading};
use super::look::{self, Palette};
use super::{Root, about, home, join, network, networks, notifications};
use ducktape_host::a11y::Control as _;
use ducktape_host::backend::{Appearance, RecoveryWords, Retype, has_address};
use ducktape_host::contract::{self, KeyLevel, KeyStorage};
use ducktape_host::haptics::{self, Haptics};
use ducktape_host::locale::{Both, Phrase, Tongue, Words};
use ducktape_host::ruler::{Marks, Ruler};
use ducktape_host::runtime::devices::{self, Allowed};
use ducktape_host::runtime::{RailRow, intern};
use ducktape_host::session::{
    DYNAMIC_TYPE_BODY, NetworkAction, Shared, TextSize, networks_of, view_bytes_typed, view_mib,
};
use ducktape_host::text_input::TextInput;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, svg,
};
use view_wire::methods::Haptic;

/// What the tab draws from its slices: the heading, the rail's rows and the rest of what it shows.
#[derive(Clone)]
pub(super) struct Shown {
    pub(super) heading: Heading,
    pub(super) rows: Vec<RailRow>,
    pub(super) drawn: AccountDrawn,
    pub(super) device_removed: bool,
    pub(super) ruler: Ruler,
}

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
    let most = Tongue::of(cx).says("This phone's most", "이 휴대폰의 최대치");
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
                let typed = input.read(cx).value().to_string();
                match view_bytes_typed(&typed) {
                    Ok(bytes) => {
                        root.view_memory_refused = None;
                        root.shared
                            .prefs
                            .update(cx, |prefs, cx| prefs.set_view_bytes(bytes, cx));
                    }
                    Err(refused) => root.view_memory_refused = Some(refused),
                }
                cx.notify();
            }
            InputEvent::Focus => join::keyboard(window, Some(Default::default())),
            InputEvent::Blur => join::keyboard(window, None),
        },
    );
    (input, keys, heard)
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
        .child(caption(said, palette))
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
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    look::text(look::BODY, FontWeight::NORMAL, palette.foreground())
                        .child(Words::as_is(screen)),
                )
                .child(caption(devices::titled(held).said(t), palette)),
        )
        .child(remove.on_click(cx.listener(move |root, _, _, _| {
            root.device_removed = true;
            devices::grants().remove(&view);
        })))
}

fn view_memory(memory: ViewMemory<'_>, palette: Palette, t: Tongue) -> Div {
    let most = view_mib(ducktape_host::backend::device_view_bytes());
    let under = match memory.refused {
        Some(refused) => look::text(look::CAPTION, FontWeight::NORMAL, palette.danger())
            .id("account/view-memory-refused")
            .control(Role::Alert, refused.said(t))
            .child(refused.said(t))
            .into_any_element(),
        None => caption(
            t.says(
                format!(
                    "The most one program's view may hold. Empty is this phone's most, {most} MiB. A view opened after a change uses it."
                ),
                format!(
                    "프로그램 하나의 화면이 쓸 수 있는 최대 메모리입니다. 비워 두면 이 휴대폰의 최대치인 {most} MiB입니다. 바꾼 값은 그 뒤에 여는 화면부터 적용됩니다."
                ),
            ),
            palette,
        )
        .into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(look::gap::XS))
        .py(px(look::gap::SM))
        .px(px(look::GUTTER))
        .border_b_1()
        .border_color(palette.border())
        .child(join::field(
            memory.input,
            Default::default(),
            "account/view-memory",
            t.says("Program memory, MiB", "프로그램 메모리, MiB"),
            true,
            memory.focused,
            memory.refused.is_some(),
            palette,
        ))
        .child(under)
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
        device_removed,
        ruler,
    } = shown;
    let lists_devices = device_removed || !drawn.allowed.is_empty();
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
                    look::text(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                        .truncate()
                        .child(name),
                )
                .child(
                    caption(home::caption(&heading, under, t), palette)
                        .font_family(ducktape_host::fonts::FAMILY_MONO)
                        .truncate(),
                ),
        );
    let account_program = drawn.view_of(abi::role::PROGRAMS, &rows);
    let mut program: Vec<Stateful<Div>> = Vec::new();
    if let Some(view) = account_program {
        let sections = [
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
                t.says("Policies and invites", "권한 정책과 초대"),
                t.says(
                    "Who may write what you own, and invites.",
                    "내 것을 누가 쓸 수 있는지, 그리고 초대입니다.",
                ),
                "policies",
            ),
        ];
        for (id, icon, title, said, route) in sections {
            let section = row(
                id,
                icon,
                title.clone(),
                Some(caption(said, palette)),
                palette,
            );
            let open = cx.listener(move |root, _, _, cx| root.open_at(view, route, cx));
            program.push(opens(section, title, palette).on_click(open));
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
        let section = row(id, "icons/key-round.svg", title.clone(), None, palette);
        let open = cx.listener(move |root, _, _, cx| {
            root.open(view, cx);
        });
        program.push(opens(section, title, palette).on_click(open));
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
        let add = row(
            "account/add-device",
            "icons/smartphone.svg",
            title.clone(),
            Some(caption(said, palette)),
            palette,
        );
        opens(add, title, palette)
            .on_click(cx.listener(|root, _, window, cx| root.show_approve(window, cx)))
    });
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
    let phone = row(
        "account/phone",
        "icons/smartphone.svg",
        Words::as_is(crate::os::phone()),
        key.map(|key| caption(key, palette)),
        palette,
    );
    let (kept, ok) = match storage {
        Some(Ok(storage)) => (
            t.says(
                format!("{} · keyring {}", words(storage, t), drawn.keyring),
                format!("{} · 키체인 {}", words(storage, t), drawn.keyring),
            ),
            ok(storage),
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
    let mut storage = row(
        "account/key-storage",
        "icons/lock.svg",
        t.says("Key storage", "키 보관"),
        Some(caption(kept, palette)),
        palette,
    );
    if ok {
        storage = storage.child(badge(t.says("OK", "안전"), palette));
    }
    let share = t.says("Share the app's log", "앱 로그 공유");
    let share_log = row(
        "account/share-log",
        "icons/file-text.svg",
        share.clone(),
        Some(caption(
            t.says(
                "The app's log and a record of how much each screen used this phone. Send it with a bug.",
                "앱 로그와, 화면마다 이 휴대폰을 얼마나 썼는지 적은 기록입니다. 버그를 알릴 때 함께 보내세요.",
            ),
            palette,
        )),
        palette,
    )
    .control(Role::Button, share)
    .active(|style| style.opacity(look::PRESSED))
    .on_click(cx.listener(|root, _, _, cx| root.share_log(cx)));
    let another = t.says("Add a network…", "네트워크 추가…");
    let add_network = row_with_lead(
        "account/add-network",
        lead("icons/plus.svg", look::SMALL_BUTTON, palette.muted()),
        named(another.clone(), FontWeight::NORMAL, palette.foreground()),
        None,
        palette,
    )
    .control(Role::Button, another)
    .active(|style| style.opacity(look::PRESSED))
    .on_click(cx.listener(|root, _, window, cx| root.act(NetworkAction::Add, window, cx)));
    let on = shared.prefs.read(cx).get().debug;
    let debug_mode = t.says("Debug mode", "디버그 모드");
    let debug = row(
        "account/debug",
        "icons/gauge.svg",
        debug_mode.clone(),
        Some(caption(
            t.says(
                "What each program costs, under Memory.",
                "프로그램마다 쓰는 자원을 메모리 아래에 보여 줍니다.",
            ),
            palette,
        )),
        palette,
    )
    .control(Role::Switch, debug_mode)
    .aria_toggled(on.into())
    .active(|style| style.opacity(look::PRESSED))
    .child(toggle(on, palette))
    .on_click(haptics::turns(cx.listener(move |root, _, _, cx| {
        root.shared
            .prefs
            .update(cx, |prefs, cx| prefs.set_debug(!on, cx));
    })));
    let policy = t.says("Privacy policy", "개인정보 처리방침");
    let privacy = row(
        "account/privacy",
        "icons/file-text.svg",
        policy.clone(),
        None,
        palette,
    );
    let privacy = opens(privacy, policy, palette)
        .on_click(|_, _, cx| contract::open_web_page(contract::PRIVACY_POLICY, cx));
    let version = look::text(look::CAPTION, FontWeight::NORMAL, palette.faint())
        .id("account/version")
        .debug_selector(|| "account/version".to_owned())
        .font_family(ducktape_host::fonts::FAMILY_MONO)
        .text_center()
        .pt(px(20.))
        .pb(px(look::gap::XL))
        .px(px(look::GUTTER))
        .child(Words::as_is(format!(
            "ducktape mobile {}",
            env!("CARGO_PKG_VERSION")
        )));
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(header)
        .child(
            div()
                .id("account")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .when(!program.is_empty(), |page| {
                    page.child(about::section(t.says("Account", "계정"), None, palette))
                })
                .children(program)
                .children(add)
                .children(make_a_recovery_key(
                    on_an_account.then_some(recovery),
                    palette,
                    cx,
                ))
                .children(type_the_recovery_key(retype, palette, cx))
                .child(about::section(
                    t.says("This phone", "이 휴대폰"),
                    None,
                    palette,
                ))
                .children(notifications::refused(palette, cx))
                .child(phone)
                .child(storage)
                .child(share_log)
                .child(about::section(
                    t.says("Networks", "네트워크"),
                    None,
                    palette,
                ))
                .children(network_rows(&drawn, palette, cx))
                .child(add_network)
                .child(about::section(t.says("Appearance", "모양"), None, palette))
                .child(appearance(shared, palette, cx))
                .child(text_size(shared, &ruler, palette, window, cx))
                .child(look_rows(shared, palette, cx))
                .children(haptics_rows(shared, palette, cx))
                .child(debug)
                .child(about::section(t.says("Memory", "메모리"), None, palette))
                .child(view_memory(memory, palette, t))
                .children(costs)
                .when(lists_devices, |page| {
                    page.child(about::section(
                        t.says("Camera and microphone", "카메라와 마이크"),
                        None,
                        palette,
                    ))
                    .child(allowed_about(
                        &drawn.networks.network,
                        &drawn.allowed,
                        palette,
                        t,
                    ))
                    .children(
                        (drawn.allowed.iter()).map(|allowed| allowed_view(allowed, palette, cx)),
                    )
                })
                .child(about::section(t.says("About", "정보"), None, palette))
                .child(privacy)
                .child(version),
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
    row(
        id,
        icon,
        name.clone(),
        Some(caption(said, palette)),
        palette,
    )
    .control(Role::Switch, name)
    .aria_toggled(on.into())
    .active(|style| style.opacity(look::PRESSED))
    .child(toggle(on, palette))
    .on_click(haptics::turns(cx.listener(move |root, _, _, cx| {
        root.shared
            .prefs
            .update(cx, |prefs, cx| prefs.set_haptics(turned, cx));
    })))
}

fn appearance(shared: &Shared, palette: Palette, cx: &mut Context<Root>) -> Div {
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
        .child(picker("appearance", now, choices, true, palette, set, cx))
        .child(
            look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .mt(px(look::gap::SM))
                .child(t.says(
                    format!(
                        "Light and dark come from {}'s setting. Every program follows it too.",
                        crate::os::SYSTEM
                    ),
                    format!(
                        "밝게와 어둡게는 {} 설정을 따릅니다. 모든 프로그램도 함께 따릅니다.",
                        crate::os::SYSTEM
                    ),
                )),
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
    let now = shared.prefs.read(cx).get().text_size.points();
    let marks = Marks {
        values: sizes,
        at: sizes.iter().position(|at| *at == now).unwrap_or_default(),
    };
    let prefs = shared.prefs.clone();
    let picks = std::rc::Rc::new(move |at: usize, cx: &mut gpui_kit::App| {
        let size = TextSize::of_points(Some(sizes[at]));
        prefs.update(cx, |prefs, cx| prefs.set_text_size(size, cx));
    });
    let name = t.says("Text size", "글자 크기");
    div()
        .pt(px(look::gap::MD))
        .pb(px(look::gap::LG))
        .px(px(look::GUTTER))
        .flex()
        .flex_col()
        .gap(px(look::gap::SM))
        .border_b_1()
        .border_color(palette.border())
        .child(look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(name.clone()))
        .child(ruler.drawn("account/text-size", name, marks, picks, window, cx))
        .child(
            div()
                .text_size(px(now as f32))
                .line_height(px(now as f32 * 1.4))
                .text_color(palette.foreground())
                .child(t.says(
                    "Rooms and pages read at this size.",
                    "대화와 페이지의 글이 이 크기로 보입니다.",
                )),
        )
}

type Set<T> = fn(&Root, T, &mut Context<Root>);

fn picker<T: Copy + PartialEq + 'static, const N: usize>(
    group: &str,
    now: T,
    choices: [(T, Both<&'static str>, Option<gpui_kit::Hsla>); N],
    worded: bool,
    palette: Palette,
    set: Set<T>,
    cx: &mut Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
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
            let mut choice = div()
                .id(id)
                .control(Role::RadioButton, title.said(t))
                .aria_toggled(chosen.into())
                .debug_selector(move || selector.to_string())
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(look::gap::XXS))
                .active(|style| style.opacity(look::PRESSED))
                .children(swatch.map(|colour| {
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .bg(colour)
                        .when(chosen, |dot| dot.border_2().border_color(ink))
                }))
                .when(worded, |choice| {
                    choice.child(look::text(look::SECONDARY, weight, ink).child(title.said(t)))
                });
            let pick = cx.listener(move |root, _, _, cx| set(root, value, cx));
            choice = choice.on_click(haptics::picks(chosen, pick));
            if at > 0 {
                choice = choice.border_l_1().border_color(palette.border_strong());
            }
            if chosen {
                choice = choice.bg(palette.primary());
            }
            choice
        });
    div()
        .h(px(look::SMALL_BUTTON))
        .flex()
        .border_1()
        .border_color(palette.border_strong())
        .children(cells)
}

fn look_rows(shared: &Shared, palette: Palette, cx: &mut Context<Root>) -> Div {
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
    let row = |label: Words, picker: Div| {
        div()
            .flex()
            .flex_col()
            .gap(px(look::gap::XXS))
            .child(look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(label))
            .child(picker)
    };
    let is_original = chosen == design::Look::default();
    let reset_ink = match is_original {
        true => palette.muted(),
        false => palette.primary(),
    };
    let original = t.says("Reset to Original", "원래대로 되돌리기");
    let reset = div()
        .id("look/reset")
        .control(Role::Button, original.clone())
        .debug_selector(|| "look/reset".to_owned())
        .when(!is_original, |reset| {
            reset
                .on_click(cx.listener(move |root, _, _, cx| set(root, design::Look::default(), cx)))
        })
        .child(look::text(look::SECONDARY, FontWeight::MEDIUM, reset_ink).child(original));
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
            t.says("Colours", "색 구성"),
            picker("look/preset", chosen, presets, true, palette, set, cx),
        ))
        .child(row(
            t.says("Accent", "강조 색"),
            picker("look/accent", chosen, accents, false, palette, set, cx),
        ))
        .child(row(
            t.says("Greys", "회색 톤"),
            picker("look/greys", chosen, greys, true, palette, set, cx),
        ))
        .child(
            row(
                t.says("Contrast", "대비"),
                picker("look/contrast", chosen, contrast, true, palette, set, cx),
            )
            .when(system_contrast, |row| {
                row.child(
                    look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(t.says(
                        "Your device asks for more contrast, so Standard draws as Crisp.",
                        "기기 설정에서 대비를 높여 두어, 표준으로 두면 선명하게 보입니다.",
                    )),
                )
            }),
        )
        .child(row(
            t.says("Emphasis", "강조"),
            picker("look/emphasis", chosen, emphasis, true, palette, set, cx),
        ))
        .child(reset)
}

pub(super) fn toggle(on: bool, palette: Palette) -> Div {
    let ground = match on {
        true => palette.primary(),
        false => palette.border_strong(),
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

#[cfg(feature = "recovery")]
fn make_a_recovery_key(
    words: Option<RecoveryWords>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Option<Stateful<Div>> {
    words.map(|words| {
        let t = Tongue::of(cx);
        let title = t.says("Make a recovery key", "복구 키 만들기");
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
        row(
            "account/recovery-key",
            "icons/key-round.svg",
            title.clone(),
            Some(caption(said, palette)),
            palette,
        )
        .control(Role::Button, title)
        .active(|style| style.opacity(look::PRESSED))
        .child(chevron(palette))
        .on_click(cx.listener(|root, _, _, cx| {
            root.shared
                .account
                .update(cx, |account, cx| account.recovery_key_make(cx))
        }))
    })
}

#[cfg(not(feature = "recovery"))]
fn make_a_recovery_key(
    _: Option<RecoveryWords>,
    _: Palette,
    _: &mut Context<Root>,
) -> Option<Stateful<Div>> {
    None
}

#[cfg(feature = "recovery")]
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
                    "Open messages with your recovery key",
                    "복구 키로 메시지도 열 수 있게 하기",
                ),
                t.says(
                    "Type its words once, and they open your old encrypted messages too.",
                    "단어를 한 번 입력하면 예전 암호화 메시지도 이 단어로 열 수 있습니다.",
                ),
            ),
            Retype::Move => (
                t.says("Move your recovery key", "복구 키 옮기기"),
                t.says(
                    "Type its words once, so a quantum computer can't forge it.",
                    "양자 컴퓨터도 위조할 수 없도록 단어를 한 번 입력합니다.",
                ),
            ),
        };
        row(
            "account/recovery-key-move",
            "icons/key-round.svg",
            named.clone(),
            Some(caption(said, palette)),
            palette,
        )
        .control(Role::Button, named)
        .active(|style| style.opacity(look::PRESSED))
        .child(chevron(palette))
        .on_click(cx.listener(|root, _, _, cx| {
            root.shared
                .account
                .update(cx, |account, cx| account.recover_show(cx))
        }))
    })
}

#[cfg(not(feature = "recovery"))]
fn type_the_recovery_key(
    _: Option<Retype>,
    _: Palette,
    _: &mut Context<Root>,
) -> Option<Stateful<Div>> {
    None
}

/// `row` pressed for what it opens, named `title`.
pub(super) fn opens(row: Stateful<Div>, title: Words, palette: Palette) -> Stateful<Div> {
    row.control(Role::Button, title)
        .active(|style| style.opacity(look::PRESSED))
        .child(chevron(palette))
}

fn chevron(palette: Palette) -> gpui_kit::Svg {
    svg()
        .path("icons/chevron-right.svg")
        .size(px(look::ICON_ROW))
        .flex_none()
        .text_color(palette.faint())
}

/// How wide the column of a row's icon is.
pub(super) const LEAD: f32 = 24.;

pub(super) fn row(
    id: &'static str,
    icon: &'static str,
    title: Words,
    caption: Option<Div>,
    palette: Palette,
) -> Stateful<Div> {
    let lead = lead(icon, LEAD, palette.muted());
    let title = named(title, FontWeight::NORMAL, palette.foreground());
    row_with_lead(id, lead, title, caption, palette)
}

/// `icon` in the middle of a column `width` wide, so the titles of rows with one width start together.
pub(super) fn lead(icon: &'static str, width: f32, ink: Hsla) -> Div {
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

pub(super) fn named(title: Words, weight: FontWeight, ink: Hsla) -> Div {
    look::text(look::BODY, weight, ink).truncate().child(title)
}

pub(super) fn row_with_lead(
    id: &'static str,
    lead: Div,
    title: Div,
    caption: Option<Div>,
    palette: Palette,
) -> Stateful<Div> {
    let tall = caption.is_some();
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.))
        .debug_selector(move || format!("{id}/title"))
        .child(title)
        .children(caption);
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
        .child(lead)
        .child(words);
    ducktape_host::render::detent(row)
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
            Some(trouble) => Some(
                caption(trouble, palette)
                    .text_color(palette.danger())
                    .debug_selector(move || format!("{id}/trouble")),
            ),
            None => has_address(&node.url).then(|| {
                let host = caption(Words::as_is(node.host().to_owned()), palette);
                host.debug_selector(move || format!("{id}/host"))
            }),
        };
        let mark = networks::mark(&label, &known.mark, look::SMALL_BUTTON, palette);
        let label = Words::as_is(label);
        let title = named(label.clone(), FontWeight::MEDIUM, palette.foreground());
        let row = row_with_lead(id, mark, title, said, palette).when(known.current(), |row| {
            row.child(badge(t.says("Current", "현재"), palette))
        });
        let open = cx.listener(move |root, _, _, cx| root.show_network(key, cx));
        rows.push(opens(row, label, palette).on_click(open));
    }
    rows
}

pub(super) fn caption(text: Words, palette: Palette) -> Div {
    look::text(look::CAPTION, FontWeight::NORMAL, palette.muted()).child(text)
}

pub(super) fn badge(label: Words, palette: Palette) -> AnyElement {
    div()
        .h(px(look::BADGE))
        .flex_none()
        .px(px(look::gap::XS))
        .flex()
        .items_center()
        .bg(palette.success_soft())
        .child(look::text(look::TINY, FontWeight::MEDIUM, palette.success()).child(label))
        .into_any_element()
}

fn words(storage: &KeyStorage, t: Tongue) -> Words {
    let android = |english: &str, korean: &str| match storage.sealed {
        true => t.says(
            format!("Sealed by Android Keystore, {english}"),
            format!("Android Keystore로 봉인, {korean}"),
        ),
        false => t.says(
            format!("Android Keystore, {english}"),
            format!("Android Keystore, {korean}"),
        ),
    };
    match storage.level {
        KeyLevel::SecureEnclave => t.says(
            "Sealed by the Secure Enclave, hardware-backed",
            "Secure Enclave로 봉인, 하드웨어로 보호",
        ),
        KeyLevel::Keychain => t.says(
            "iOS Keychain, this device only, software-backed",
            "iOS 키체인, 이 기기에만, 소프트웨어로 보호",
        ),
        KeyLevel::KeystoreStrongBox => {
            android("hardware-backed (StrongBox)", "하드웨어로 보호 (StrongBox)")
        }
        KeyLevel::KeystoreTee => android("hardware-backed (TEE)", "하드웨어로 보호 (TEE)"),
        KeyLevel::KeystoreSoftware => android("software-backed", "소프트웨어로 보호"),
        KeyLevel::OsKeyring => t.says("The system keyring", "시스템 키체인"),
        KeyLevel::File => t.says("A key file", "키 파일"),
        KeyLevel::Browser => t.says("This browser, not extractable", "이 브라우저, 꺼낼 수 없음"),
    }
}

fn ok(storage: &KeyStorage) -> bool {
    matches!(
        storage.level,
        KeyLevel::KeystoreTee | KeyLevel::KeystoreStrongBox | KeyLevel::SecureEnclave
    )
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
        assert!(!ok(&keychain));
        let tee = kept(KeyLevel::KeystoreTee, true);
        assert_eq!(
            words(&tee, Tongue::English),
            "Sealed by Android Keystore, hardware-backed (TEE)"
        );
        assert!(ok(&tee));
        assert_eq!(
            words(&tee, Tongue::Korean),
            "Android Keystore로 봉인, 하드웨어로 보호 (TEE)"
        );
    }
}
