//! The Settings tab (board `24-account-b`, the owner's pick of 2026-10-18;
//! J-922's Settings): one scrolled page of what the shell owns, nothing
//! pushed over it but the views it opens. Its big title is the account's name
//! by its avatar, "account N · network" under it; then Account: Profile and
//! keys, My agents, Policies and invites (the programs role's view, opened at
//! each route), every view of the group Settings, Add a device (while this
//! phone holds an account); This phone (the device, its key, where the key is
//! kept); Networks (every network this phone reached, one row each with its other
//! nodes: switch, verify, use or forget a node; on the network in hand, the quickchat agent;
//! Add a network…; This node: the validators role's view at `here`);
//! Appearance (System, Light or Dark, the look and its tune, where web links
//! open, and debug mode's switch); Memory (View memory, the most one view
//! may hold); Device sync (this phone's name and relay, the devices it is paired with, and
//! pairing: `device_sync.rs`); the app's version at the foot. Add a device and Add a network…
//! open as sheets over it (`Sheet::AddDevice`, `Sheet::Switch`). The Expo
//! dev build's Relay section is not here: a phone build is never one.
//!
//! It reads the session (the node, the network), the chain (the network's
//! founding time), the account (its name, this phone's key), the prefs and
//! what the key store said for the keyring in hand; it writes six prefs,
//! the appearance, the look, where web links open, debug mode, view
//! memory and the network's quickchat agent (the Expo build had none: it followed the system).

use super::drawn::{AccountDrawn, Heading};
use super::look::{self, Palette};
use super::{Root, about, home, join};
use ducktape_host::a11y::Control as _;
use ducktape_host::backend::Appearance;
use ducktape_host::contract::{KeyLevel, KeyStorage};
use ducktape_host::runtime::RailRow;
use ducktape_host::session::{
    KnownState, NetworkAction, SessionState, Shared, Surface, networks_of, view_bytes_typed,
    view_mib,
};
use ducktape_host::text_input::TextInput;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, svg,
};

/// What the tab draws from its slices: the heading, the rail's rows and the rest of what it shows.
#[derive(Clone)]
pub(super) struct Shown {
    pub(super) heading: Heading,
    pub(super) rows: Vec<RailRow>,
    pub(super) drawn: AccountDrawn,
}

/// The View memory field as the tab draws it: its text, whether it has the
/// keys, and why Enter refused what was typed.
pub(super) struct ViewMemory<'a> {
    pub(super) input: &'a Entity<InputState>,
    pub(super) focused: bool,
    pub(super) refused: Option<&'static str>,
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
    let input = cx.new(|cx| InputState::new(window, cx).placeholder("This phone's most"));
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

fn view_memory(memory: ViewMemory<'_>, palette: Palette) -> Div {
    let most = view_mib(ducktape_host::backend::device_view_bytes());
    let under = match memory.refused {
        Some(refused) => look::text(look::CAPTION, FontWeight::NORMAL, palette.danger())
            .id("account/view-memory-refused")
            .control(Role::Alert, refused)
            .child(refused)
            .into_any_element(),
        None => caption(
            format!(
                "The most one program's view may hold. Empty is this phone's most, {most} MiB. A view opened after a change uses it."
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
            "View memory, MiB",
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
    storage: Option<&Result<KeyStorage, String>>,
    memory: ViewMemory<'_>,
    sync: Option<Div>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let Shown {
        heading,
        rows,
        drawn,
    } = shown;
    let me = heading.me.clone();
    let (face, name, under) = match me.clone() {
        Some((number, name)) => (
            name.clone(),
            name,
            format!("account {number} · {}", heading.network),
        ),
        None => (
            String::new(),
            "No account yet".to_owned(),
            heading.network.clone(),
        ),
    };
    let header = div()
        .h(px(look::HEADER))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(look::gap::XXS))
        .px(px(look::gap::SM))
        .child(
            div()
                .size(px(look::HIT))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(home::avatar(&face, 40., palette)),
        )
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
                    caption(home::caption(&heading, under), palette)
                        .font_family(ducktape_host::fonts::FAMILY_MONO)
                        .truncate(),
                ),
        );
    let opens = |row: Stateful<Div>, title: &'static str| {
        row.control(Role::Button, title)
            .active(|style| style.opacity(look::PRESSED))
            .child(chevron(palette))
    };
    let roles = drawn.roles.clone();
    let bound = |role| {
        roles
            .as_ref()
            .and_then(|roles| roles.bound(role).ok().cloned())
    };
    let account_view = bound(abi::role::PROGRAMS).and_then(|view| home::row_of(&rows, &view));
    let node_view = bound(abi::role::VALIDATORS).and_then(|view| home::row_of(&rows, &view));
    let account_program = account_view.as_ref().map(|shown| shown.program);
    let mut program: Vec<Stateful<Div>> = Vec::new();
    if let Some(view) = account_program {
        let sections = [
            (
                "account/profile",
                "icons/key-round.svg",
                "Profile and keys",
                "Your picture, name and keys.",
                "account",
            ),
            (
                "account/agents",
                "icons/circle-user.svg",
                "My agents",
                "The agents your account manages.",
                "agents",
            ),
            (
                "account/policies",
                "icons/lock.svg",
                "Policies and invites",
                "Who may write what you own, and invites.",
                "policies",
            ),
        ];
        for (id, icon, title, said, route) in sections {
            let section = row(id, icon, title, Some(caption(said, palette)), palette);
            let open = cx.listener(move |root, _, _, cx| root.open_at(view, route, cx));
            program.push(opens(section, title).on_click(open));
        }
    }
    let grouped: Vec<_> = (rows.iter())
        .filter(|row| {
            let ships_a_view = row.ships == ducktape_host::runtime::Ships::View;
            row.in_settings() && ships_a_view && Some(row.program) != account_program
        })
        .map(|row| (row.program, ducktape_host::runtime::intern(&row.label)))
        .collect();
    for (view, title) in grouped {
        let id = ducktape_host::runtime::intern(&format!("account/view/{view}"));
        let section = row(id, "icons/key-round.svg", title, None, palette);
        let open = cx.listener(move |root, _, _, cx| {
            root.open(view, cx);
        });
        program.push(opens(section, title).on_click(open));
    }
    let this_node = node_view.map(|shown| {
        let view = shown.program;
        let said = "Its storage and traffic, in Nodes.";
        let node = row(
            "account/this-node",
            "icons/server.svg",
            "This node",
            Some(caption(said, palette)),
            palette,
        );
        let open = cx.listener(move |root, _, _, cx| root.open_at(view, "here", cx));
        opens(node, "This node").on_click(open)
    });
    let on_an_account = me.is_some();
    let words_to_move = shared.account.read(cx).get().recovery_to_move;
    let add = me.map(|_| {
        let said = "Approve a new device by the code it shows.";
        let add = row(
            "account/add-device",
            "icons/smartphone.svg",
            "Add a device",
            Some(caption(said, palette)),
            palette,
        );
        opens(add, "Add a device")
            .on_click(cx.listener(|root, _, window, cx| root.show_approve(window, cx)))
    });
    let key = noded_client::hex::hex_decode(&drawn.signer_key)
        .ok()
        .filter(|key| !key.is_empty())
        .map(|key| {
            format!(
                "key {} · fingerprint {}",
                design::short_hex(&drawn.signer_key),
                noded_client::join::fingerprint(&key)
            )
        });
    let phone = row(
        "account/phone",
        "icons/smartphone.svg",
        crate::os::phone(),
        key.map(|key| caption(key, palette)),
        palette,
    );
    let (kept, ok) = match storage {
        Some(Ok(storage)) => (
            format!("{} · keyring {}", words(storage), drawn.keyring),
            ok(storage),
        ),
        Some(Err(unread)) => (
            format!("{} · its level unread: {unread}", crate::os::KEY_STORE),
            false,
        ),
        None => (crate::os::KEY_STORE.to_owned(), false),
    };
    let mut storage = row(
        "account/key-storage",
        "icons/lock.svg",
        "Key storage",
        Some(caption(kept, palette)),
        palette,
    );
    if ok {
        storage = storage.child(badge("OK", palette));
    }
    let share_log = row(
        "account/share-log",
        "icons/file-text.svg",
        "Share the app's log",
        Some(caption(
            "This launch's log and the one before, to send with a bug.",
            palette,
        )),
        palette,
    )
    .control(Role::Button, "Share the app's log")
    .active(|style| style.opacity(look::PRESSED))
    .on_click(cx.listener(|root, _, _, cx| root.share_log(cx)));
    let quickchat_agent = quickchat_agent_rows(shared, &heading, &drawn, palette, cx);
    let networks = managed_networks(
        &drawn.known,
        &drawn.networks,
        drawn.founded,
        quickchat_agent,
        palette,
        cx,
    );
    let add_network = row(
        "account/add-network",
        "icons/plus.svg",
        "Add a network…",
        Some(caption(
            "Keeps this phone's key; join the other network by code.",
            palette,
        )),
        palette,
    );
    let add_network = opens(add_network, "Add a network…")
        .on_click(cx.listener(|root, _, window, cx| root.act(NetworkAction::Add, window, cx)));
    let on = shared.prefs.read(cx).get().debug;
    let debug = row(
        "account/debug",
        "icons/gauge.svg",
        "Debug mode",
        Some(caption(
            "What each program costs, on the Open tab.",
            palette,
        )),
        palette,
    )
    .control(Role::Switch, "Debug mode")
    .aria_toggled(on.into())
    .active(|style| style.opacity(look::PRESSED))
    .child(toggle(on, palette))
    .on_click(cx.listener(move |root, _, _, cx| {
        root.shared
            .prefs
            .update(cx, |prefs, cx| prefs.set_debug(!on, cx));
    }));
    let version = look::text(look::CAPTION, FontWeight::NORMAL, palette.faint())
        .id("account/version")
        .debug_selector(|| "account/version".to_owned())
        .font_family(ducktape_host::fonts::FAMILY_MONO)
        .text_center()
        .pt(px(20.))
        .pb(px(look::gap::XL))
        .px(px(look::GUTTER))
        .child(format!("ducktape mobile {}", env!("CARGO_PKG_VERSION")));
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
                    page.child(about::section("Account", None, palette))
                })
                .children(program)
                .children(add)
                .children(make_a_recovery_key(on_an_account, palette, cx))
                .children(move_the_recovery_key(words_to_move, palette, cx))
                .child(about::section("This phone", None, palette))
                .child(phone)
                .child(storage)
                .child(share_log)
                .child(about::section("Networks", None, palette))
                .children(networks)
                .child(add_network)
                .children(this_node)
                .child(about::section("Appearance", None, palette))
                .child(appearance(shared, palette, cx))
                .child(look_rows(shared, palette, cx))
                .child(debug)
                .child(about::section("Memory", None, palette))
                .child(view_memory(memory, palette))
                .when_some(sync, |page, sync| {
                    page.child(about::section("Device sync", None, palette))
                        .child(sync)
                })
                .child(version),
        )
}

fn appearance(shared: &Shared, palette: Palette, cx: &mut Context<Root>) -> Div {
    let now = shared.prefs.read(cx).get().appearance;
    let choices = [
        (Appearance::System, "System", None),
        (Appearance::Light, "Light", None),
        (Appearance::Dark, "Dark", None),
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
        .child(picker("appearance", now, choices, true, palette, set, cx))
        .child(
            look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                .mt(px(look::gap::SM))
                .child(format!(
                    "Light and dark come from {}'s setting. Every program follows it too.",
                    crate::os::SYSTEM
                )),
        )
}

type Set<T> = fn(&Root, T, &mut Context<Root>);

fn picker<T: Copy + PartialEq + 'static, const N: usize>(
    group: &str,
    now: T,
    choices: [(T, &'static str, Option<gpui_kit::Hsla>); N],
    worded: bool,
    palette: Palette,
    set: Set<T>,
    cx: &mut Context<Root>,
) -> Div {
    let cells = choices
        .into_iter()
        .enumerate()
        .map(|(at, (value, title, swatch))| {
            let chosen = value == now;
            let (ink, weight) = match chosen {
                true => (palette.primary_foreground(), FontWeight::MEDIUM),
                false => (palette.muted(), FontWeight::NORMAL),
            };
            let id = SharedString::from(format!("{group}/{}", title.to_lowercase()));
            let selector = id.clone();
            let mut choice = div()
                .id(id)
                .control(Role::RadioButton, title)
                .aria_toggled(chosen.into())
                .debug_selector(move || selector.to_string())
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(look::gap::XXS))
                .active(|style| style.opacity(look::PRESSED))
                .children(swatch.map(|colour| div().size(px(10.)).rounded_full().bg(colour)))
                .when(worded, |choice| {
                    choice.child(look::text(look::SECONDARY, weight, ink).child(title))
                })
                .on_click(cx.listener(move |root, _, _, cx| set(root, value, cx)));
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
    let chosen = shared.prefs.read(cx).get().look;
    let dark = gpui_kit::component::Theme::global(cx).is_dark();
    let set: Set<design::Look> = |root, picked, cx| {
        root.shared
            .prefs
            .update(cx, |prefs, cx| prefs.set_look(picked, cx));
    };
    let presets = [
        Preset::Original,
        Preset::Quiet,
        Preset::Paper,
        Preset::Console,
        Preset::Tiles,
    ]
    .map(|preset| {
        let swatch = Some(hsla(preset.palette(dark).accent));
        (design::Look { preset, ..chosen }, preset.name(), swatch)
    });
    let preset_accent = chosen.preset.palette(dark).accent;
    let ink_accent = chosen.palette(dark).foreground;
    let accents = [
        ("Default", Accent::Preset),
        ("Ink", Accent::Ink),
        ("Indigo", Accent::Indigo),
        ("Terracotta", Accent::Terracotta),
        ("Green", Accent::Green),
        ("Blue", Accent::Blue),
        ("Purple", Accent::Purple),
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
        ("Warm", Greys::Warm),
        ("Neutral", Greys::Neutral),
        ("Cool", Greys::Cool),
    ]
    .map(|(title, greys)| (design::Look { greys, ..chosen }, title, None));
    let contrast = [
        ("Soft", Contrast::Soft),
        ("Standard", Contrast::Standard),
        ("Crisp", Contrast::Crisp),
    ]
    .map(|(title, contrast)| (design::Look { contrast, ..chosen }, title, None));
    let emphasis = [("Regular", Emphasis::Regular), ("Medium", Emphasis::Medium)]
        .map(|(title, emphasis)| (design::Look { emphasis, ..chosen }, title, None));
    let row = |label: &'static str, picker: Div| {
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
    let reset = div()
        .id("look/reset")
        .control(Role::Button, "Reset to Original")
        .debug_selector(|| "look/reset".to_owned())
        .when(!is_original, |reset| {
            reset
                .on_click(cx.listener(move |root, _, _, cx| set(root, design::Look::default(), cx)))
        })
        .child(
            look::text(look::SECONDARY, FontWeight::MEDIUM, reset_ink).child("Reset to Original"),
        );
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
            "Colours",
            picker("look/preset", chosen, presets, true, palette, set, cx),
        ))
        .child(row(
            "Accent",
            picker("look/accent", chosen, accents, false, palette, set, cx),
        ))
        .child(row(
            "Greys",
            picker("look/greys", chosen, greys, true, palette, set, cx),
        ))
        .child(row(
            "Contrast",
            picker("look/contrast", chosen, contrast, true, palette, set, cx),
        ))
        .child(row(
            "Emphasis",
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
    on_an_account: bool,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Option<Stateful<Div>> {
    on_an_account.then(|| {
        let said = "24 words on paper, that add a device when no other is at hand.";
        row(
            "account/recovery-key",
            "icons/key-round.svg",
            "Make a recovery key",
            Some(caption(said, palette)),
            palette,
        )
        .control(Role::Button, "Make a recovery key")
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
fn make_a_recovery_key(_: bool, _: Palette, _: &mut Context<Root>) -> Option<Stateful<Div>> {
    None
}

#[cfg(feature = "recovery")]
fn move_the_recovery_key(
    words_to_move: bool,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Option<Stateful<Div>> {
    words_to_move.then(|| {
        let said = "Type its 24 words once, so a quantum computer can't forge it.";
        row(
            "account/recovery-key-move",
            "icons/key-round.svg",
            "Move your recovery key",
            Some(caption(said, palette)),
            palette,
        )
        .control(Role::Button, "Move your recovery key")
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
fn move_the_recovery_key(_: bool, _: Palette, _: &mut Context<Root>) -> Option<Stateful<Div>> {
    None
}

fn chevron(palette: Palette) -> gpui_kit::Svg {
    svg()
        .path("icons/chevron-right.svg")
        .size(px(look::ICON_ROW))
        .flex_none()
        .text_color(palette.faint())
}

pub(super) fn row(
    id: &'static str,
    icon: &'static str,
    title: impl Into<SharedString>,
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
        .child(
            look::text(look::BODY, FontWeight::NORMAL, palette.foreground())
                .truncate()
                .child(title.into()),
        )
        .children(caption);
    div()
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
        .child(
            div().w(px(24.)).flex_none().flex().justify_center().child(
                svg()
                    .path(icon)
                    .size(px(look::ICON_ROW))
                    .text_color(palette.muted()),
            ),
        )
        .child(words)
}

fn quickchat_agent_rows(
    shared: &Shared,
    heading: &Heading,
    drawn: &AccountDrawn,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Vec<Stateful<Div>> {
    let chain = heading.chain.clone();
    let chosen = shared.prefs.read(cx).get().quickchat_agents.of(&chain);
    let answering = (drawn.answering.clone()).map(|answering| answering.read);
    let said = match &answering {
        None => "Reading the agents that answer you…".to_owned(),
        Some(Err(why)) => format!("The agents that answer you could not be read: {why}"),
        Some(Ok(agents)) if agents.is_empty() => {
            "No agent on this network answers you yet.".to_owned()
        }
        Some(Ok(_)) => "New quickchats on this network open with this agent.".to_owned(),
    };
    let head = row(
        "account/quickchat-agent",
        "icons/circle-user.svg",
        "Quickchat agent",
        Some(caption(said, palette)),
        palette,
    );
    let agents = answering.and_then(Result::ok).unwrap_or_default();
    let mut rows = vec![head];
    for agent in agents {
        let on = Some(agent.number) == chosen;
        let id =
            ducktape_host::runtime::intern(&format!("account/quickchat-agent/{}", agent.number));
        let (chain, number) = (chain.clone(), agent.number);
        let mut choice = row(
            id,
            "icons/circle-user.svg",
            agent.name.clone(),
            None,
            palette,
        )
        .control(Role::RadioButton, SharedString::from(agent.name))
        .aria_toggled(on.into())
        .active(|style| style.opacity(look::PRESSED))
        .on_click(cx.listener(move |root, _, _, cx| {
            root.shared.prefs.update(cx, |prefs, cx| {
                prefs.set_quickchat_agent(&chain, number, cx)
            });
        }));
        if on {
            choice = choice.child(badge("Chosen", palette));
        }
        rows.push(choice);
    }
    rows
}

fn managed_networks(
    known: &KnownState,
    session: &SessionState,
    founded: Option<u64>,
    mut quickchat_agent: Vec<Stateful<Div>>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Vec<Stateful<Div>> {
    let mut rows = Vec::new();
    for (at, network) in networks_of(known, session).into_iter().enumerate() {
        let node = network.node_in_use().clone();
        let said = match (network.current(), founded) {
            (true, Some(founded)) => format!("{} · founded {}", node.host(), day(founded)),
            _ => node.host().to_owned(),
        };
        let id = ducktape_host::runtime::intern(&format!("account/network/{at}"));
        let mut head = row(
            id,
            "icons/server.svg",
            network.label(),
            Some(caption(said, palette).font_family(ducktape_host::fonts::FAMILY_MONO)),
            palette,
        );
        if network.current() {
            head = head.child(badge("Current", palette));
        }
        let mut verification = None;
        for action in network.offers(Surface::Manager, false) {
            match action {
                NetworkAction::Verify(to) => {
                    verification = Some(verify_row(to, palette, cx));
                }
                action => {
                    head = head
                        .control(Role::Button, SharedString::from(network.label()))
                        .active(|style| style.opacity(look::PRESSED))
                        .on_click(cx.listener(move |root, _, window, cx| {
                            root.act(action.clone(), window, cx)
                        }));
                }
            }
        }
        rows.push(head);
        rows.extend(verification);
        if network.current() {
            rows.append(&mut quickchat_agent);
        }
        for node in &network.nodes {
            let id = ducktape_host::runtime::intern(&format!("account/node/{}", node.url));
            let mut line = row(
                id,
                "icons/server.svg",
                node.host().to_owned(),
                None,
                palette,
            );
            if network.in_hand.as_deref() == Some(node.url.as_str()) {
                line = line.child(badge("In use", palette));
            }
            for action in network.node_offers(node) {
                match action {
                    NetworkAction::Forget(url) => line = line.child(forget(&url, palette, cx)),
                    action => {
                        line = line
                            .control(
                                Role::Button,
                                SharedString::from(format!("Use {}", node.host())),
                            )
                            .active(|style| style.opacity(look::PRESSED))
                            .on_click(cx.listener(move |root, _, window, cx| {
                                root.act(action.clone(), window, cx)
                            }));
                    }
                }
            }
            rows.push(line);
        }
    }
    rows
}

fn verify_row(to: bool, palette: Palette, cx: &mut Context<Root>) -> Stateful<Div> {
    row(
        "account/verification",
        "icons/server.svg",
        "Verify everything",
        Some(caption(
            "On: download and check full programs. Off: trust this node and load views only.",
            palette,
        )),
        palette,
    )
    .control(Role::Switch, "Verify everything")
    .aria_toggled((!to).into())
    .active(|style| style.opacity(look::PRESSED))
    .child(toggle(!to, palette))
    .on_click(
        cx.listener(move |root, _, window, cx| root.act(NetworkAction::Verify(to), window, cx)),
    )
}

fn forget(url: &str, palette: Palette, cx: &mut Context<Root>) -> Stateful<Div> {
    let id = ducktape_host::runtime::intern(&format!("account/forget/{url}"));
    let action = NetworkAction::Forget(url.to_owned());
    look::text(look::CAPTION, FontWeight::MEDIUM, palette.muted())
        .id(id)
        .debug_selector(move || id.to_owned())
        .control(Role::Button, SharedString::from(format!("Forget {url}")))
        .flex_none()
        .child("Forget")
        .on_click(cx.listener(move |root, _, window, cx| {
            cx.stop_propagation();
            root.act(action.clone(), window, cx)
        }))
}

fn caption(text: impl Into<SharedString>, palette: Palette) -> Div {
    look::text(look::CAPTION, FontWeight::NORMAL, palette.muted()).child(text.into())
}

fn badge(label: &'static str, palette: Palette) -> AnyElement {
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

fn words(storage: &KeyStorage) -> String {
    let android = |level: &str| match storage.sealed {
        true => format!("Sealed by Android Keystore, {level}"),
        false => format!("Android Keystore, {level}"),
    };
    match storage.level {
        KeyLevel::SecureEnclave => "Sealed by the Secure Enclave, hardware-backed".to_owned(),
        KeyLevel::Keychain => "iOS Keychain, this device only, software-backed".to_owned(),
        KeyLevel::KeystoreStrongBox => android("hardware-backed (StrongBox)"),
        KeyLevel::KeystoreTee => android("hardware-backed (TEE)"),
        KeyLevel::KeystoreSoftware => android("software-backed"),
        KeyLevel::OsKeyring => "The system keyring".to_owned(),
        KeyLevel::File => "A key file".to_owned(),
        KeyLevel::Browser => "This browser, not extractable".to_owned(),
    }
}

fn ok(storage: &KeyStorage) -> bool {
    matches!(
        storage.level,
        KeyLevel::KeystoreTee | KeyLevel::KeystoreStrongBox | KeyLevel::SecureEnclave
    )
}

fn day(ms: u64) -> String {
    let seconds = i64::try_from(ms / 1000).unwrap_or(i64::MAX);
    let local = seconds.saturating_add(ducktape_host::runtime::local_offset(seconds));
    ducktape_host::runtime::day(u64::try_from(local).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_storage_reads_as_the_expo_builds_words() {
        let kept = |level, sealed| KeyStorage { sealed, level };
        let keychain = kept(KeyLevel::Keychain, false);
        assert_eq!(
            words(&keychain),
            "iOS Keychain, this device only, software-backed"
        );
        assert!(!ok(&keychain));
        let tee = kept(KeyLevel::KeystoreTee, true);
        assert_eq!(
            words(&tee),
            "Sealed by Android Keystore, hardware-backed (TEE)"
        );
        assert!(ok(&tee));
    }
}
