//! The Settings tab, one scrolled page under the account's name: Account, This phone, Networks, Appearance, Memory,
//! Camera and microphone (the network's views allowed them, each with Remove, while there is one) and About. A network's
//! row opens its page, a view's row the view; Add a device and Add a network… open sheets; this phone's key and the
//! version are copied by a press on their row.

use super::drawn::{AccountDrawn, Heading};
use super::field::{Field, Under};
use super::look::{self, Labelled as _, Palette, Spoken as _};
use super::row::{self, Line, Row};
use super::steady::Steady;
use super::{Root, about, app_icon, home, join, lock, network, networks, notifications};
use ducktape_host::a11y::{self, Control as _, Patch};
use ducktape_host::backend::app_log::Launches;
use ducktape_host::backend::{Appearance, RecoveryWords, Retype, has_address};
use ducktape_host::contract::{self, KeyLevel, KeyStorage};
use ducktape_host::haptics::{Haptics, Pressed as _};
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::runtime::devices::{self, Allowed};
use ducktape_host::runtime::pages::Named;
use ducktape_host::runtime::{intern, pages};
use ducktape_host::session::{
    DYNAMIC_TYPE_BODY, NetworkAction, Shared, TextSize, networks_of, view_bytes_typed, view_mib,
};
use ducktape_host::soft_keyboard;
use ducktape_host::text_input::TextInput;
use gpui_kit::base::input::InputMode;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AccessibleAction, AppContext as _, Context, Div, Entity, FocusHandle, FontWeight,
    InteractiveElement as _, ParentElement as _, Role, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use view_wire::menus::Menu;
use view_wire::methods::Haptic;

/// What the tab draws from its slices: the heading and the rest of what it shows.
#[derive(Clone)]
pub(super) struct Shown {
    pub(super) heading: Heading,
    pub(super) drawn: AccountDrawn,
    pub(super) devices_shown: bool,
    pub(super) app_log: Option<&'static Launches>,
    pub(super) shares_log: bool,
    pub(super) scroll: ScrollHandle,
    pub(super) text_size_place: Steady,
    pub(super) stops: Stops,
}

/// The one Tab stop of each choice on the tab, whichever of its answers is picked, and Text size's
/// number, which takes the keys from its Reset.
#[derive(Clone)]
pub(super) struct Stops {
    appearance: FocusHandle,
    app_icon: FocusHandle,
    text_size: FocusHandle,
    preset: FocusHandle,
    accent: FocusHandle,
    highlight: FocusHandle,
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
            text_size: stop(),
            preset: stop(),
            accent: stop(),
            highlight: stop(),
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

    fn every() -> impl Iterator<Item = Self> {
        let keeps_networks = ducktape_host::session::keeps_networks();
        (Self::EVERY.into_iter()).filter(move |part| keeps_networks | (*part != Self::Networks))
    }

    fn named(self) -> Named {
        let (key, name, beside) = match self {
            Self::Account => (
                "account",
                crate::sentences::account,
                crate::sentences::add_device_recovery,
            ),
            Self::Phone => (
                "phone",
                crate::sentences::this_phone,
                crate::sentences::notifications_keys_log,
            ),
            Self::Networks => (
                "networks",
                crate::sentences::networks,
                crate::sentences::add_leave_order,
            ),
            Self::Appearance => (
                "appearance",
                crate::sentences::appearance,
                crate::sentences::theme_dark_mode_colours_text,
            ),
            Self::Memory => (
                "memory",
                crate::sentences::memory,
                crate::sentences::most_program_may_use,
            ),
            Self::Devices => (
                "devices",
                crate::sentences::camera_and_microphone,
                crate::sentences::programs_you_allowed,
            ),
            Self::About => (
                "about",
                crate::sentences::about,
                crate::sentences::version_privacy_policy,
            ),
        };
        Named { key, name, beside }
    }

    pub(super) fn of_key(key: &str) -> Option<Self> {
        Self::every().find(|part| part.named().key == key)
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
    let named = Part::every().map(Part::named);
    pages::publish(named.chain(pages::recovery_words()), Tongue::of(cx));
}

const THE_MOST: Phrase = crate::sentences::this_phones_most;

/// The Program memory field as the tab draws it, and in debug mode what each open program costs.
pub(super) struct ViewMemory<'a> {
    pub(super) input: &'a Entity<InputState>,
    pub(super) focused: bool,
    pub(super) refused: Option<Phrase>,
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
        self.view_memory_refused = typed.as_ref().err().cloned();
        cx.notify();
        let Ok(bytes) = typed else {
            return;
        };
        let prefs = self.shared.prefs.clone();
        let changes = prefs.read(cx).get().view_bytes != bytes;
        if changes {
            prefs.update(cx, |prefs, cx| prefs.set_view_bytes(bytes, cx));
            let saved = phrase!(saved);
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
        true => say!(t, no_screen_from_network_may, network),
        false => say!(t, screens_from_network_you_have, network),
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
        say!(t, remove),
        join::Kind::Small,
        None,
        false,
        palette,
    )
    .aria_label(SharedString::from(say!(t, remove_screen, screen)));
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
        None => Under::Hint(say!(t, most_one_programs_view_may, most)),
    };
    let field = Field {
        input: memory.input,
        keys: Default::default(),
        id: "account/view-memory",
        label: say!(t, program_memory_mib),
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
    let title = say!(t, create_or_link_account);
    let said = say!(t, this_phones_key_has_no, network);
    Row::new("account/set-up", "icons/circle-user.svg", title, palette)
        .under(said)
        .opens()
        .on_press(
            cx.listener(|root, _, _, cx| {
                root.join.update(cx, |join, cx| join.open_from_the_app(cx))
            }),
        )
}

/// The tab, `storage` what the key store said for the keyring in hand: its
/// big title, then the rows and sections, scrolled.
pub fn tab(
    shared: &Shared,
    shown: Shown,
    storage: Option<&Result<KeyStorage, Phrase>>,
    mut memory: ViewMemory<'_>,
    palette: Palette,
    cx: &mut Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let Shown {
        heading,
        drawn,
        devices_shown,
        app_log,
        shares_log,
        scroll,
        text_size_place,
        stops,
    } = shown;
    let lists_devices = devices_shown || !drawn.allowed.is_empty();
    let costs = memory.costs.take();
    let me = heading.me.clone();
    let reads_only = shared.account.read(cx).get().reads_only;
    let (face, name, under) = match me.clone() {
        Some((number, name)) => (
            Some(
                home::person(&name, &heading.face, 40., palette)
                    .debug_selector(|| "account/face".into()),
            ),
            Words::as_is(name),
            say!(t, account_number_network, number, network = heading.network),
        ),
        None => (
            None,
            match reads_only {
                true => ducktape_host::session::READ_ONLY.said(t),
                false => say!(t, no_account_yet),
            },
            Words::as_is(heading.network.clone()),
        ),
    };
    let bar = palette.in_a_bar();
    let header = div()
        .h(px(look::HEADER))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(look::gap::SM))
        .px(px(look::GUTTER))
        .children(face)
        .child(
            div()
                .debug_selector(|| "account/title".into())
                .flex_1()
                .min_w_0()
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
    let of_nobody = reads_only | drawn.without_an_account;
    let of_an_account = (!of_nobody).then(|| drawn.placed.menu(Menu::Account));
    let program: Vec<_> = (of_an_account.iter().flatten())
        .map(|its| row::of_a_program(its, palette, cx))
        .collect();
    let on_an_account = me.is_some();
    let recovery = shared.account.read(cx).get().recovery;
    let retype = shared.account.read(cx).get().retypes_words();
    let add = me.map(|_| {
        let title = say!(t, add_device);
        let said = say!(t, approve_new_device_by_code);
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
            say!(t, key_short_fingerprint_fingerprint, short, fingerprint)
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
            say!(
                t,
                storage_and_keyring,
                storage = words(storage, t),
                keyring = drawn.keyring
            ),
            storage.sealed,
        ),
        Some(Err(unread)) => (say!(t, its_level_unread, why = unread.said(t)), false),
        None => (say!(t, loading), false),
    };
    let storage = say!(t, key_storage);
    let storage = Row::new("account/key-storage", "icons/lock.svg", storage, palette)
        .under(kept)
        .badge(ok.then(|| say!(t, contrast_ok)))
        .words();
    let share_log = app_log.map(|log| {
        let share = say!(t, share_apps_log);
        let share_log = Row::new("account/share-log", "icons/file-text.svg", share, palette);
        match shares_log {
            true => {
                let said = say!(t, getting_log_ready);
                Patch::default()
                    .busy()
                    .disabled()
                    .on(share_log.under(said).button())
            }
            false => share_log
                .under(say!(t, apps_log_and_record_of))
                .button()
                .on_press(cx.listener(move |root, _, _, cx| root.share_log(log, cx))),
        }
    });
    let another = say!(t, add_network_dots);
    let plus = row::lead("icons/plus.svg", look::SMALL_BUTTON, palette.muted());
    let add_network = Row::led("account/add-network", plus, another, palette)
        .button()
        .on_press(cx.listener(|root, _, window, cx| root.act(NetworkAction::Add, window, cx)));
    let on = shared.prefs.read(cx).get().debug;
    let debug_mode = say!(t, debug_mode);
    let debug = Row::new("account/debug", "icons/gauge.svg", debug_mode, palette)
        .under(say!(t, what_each_program_costs_under))
        .switch(on)
        .on_press(cx.listener(move |root, _, _, cx| {
            root.shared
                .prefs
                .update(cx, |prefs, cx| prefs.set_debug(!on, cx));
        }));
    let policy = say!(t, privacy_policy);
    let privacy = Row::new("account/privacy", "icons/file-text.svg", policy, palette)
        .opens()
        .on_press(|_, _, cx| contract::open_web_page(contract::PRIVACY_POLICY, cx));
    let titled = say!(t, version);
    let version = Row::new("account/version", "icons/info.svg", titled, palette)
        .under(Words::as_is(version()))
        .copies(t)
        .on_press(cx.listener(|root, _, _, cx| root.copy(version(), cx)));
    let account = div()
        .when(!program.is_empty() | drawn.without_an_account, |page| {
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
        .children((!reads_only).then_some(storage))
        .children(lock::row(palette, cx))
        .children(share_log);
    let networks = div().when(ducktape_host::session::keeps_networks(), |page| {
        page.child(Part::Networks.heading(palette, t))
            .children(network_rows(&drawn, palette, cx))
            .child(add_network)
    });
    let looks = div()
        .child(Part::Appearance.heading(palette, t))
        .child(appearance(shared, &stops, palette, cx))
        .children(app_icon::picker(&stops.app_icon, palette, cx))
        .child(text_size(
            shared,
            &stops.text_size,
            &text_size_place,
            palette,
            cx,
        ))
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
        .child(text_size_place.drawn_right_before_the_page(&scroll, palette.letters()))
        .child(
            look::scrolls("account", say!(t, account), palette)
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
            say!(t, haptics),
            say!(t, light_tap_as_you_send),
            now.on,
            Haptics { on: !now.on, ..now },
            palette,
            cx,
        )
    });
    let murmur = has_a_murmur.then(|| {
        haptics_row(
            ("account/haptics/murmur", "icons/activity.svg"),
            say!(t, feel_answer_being_written),
            say!(t, faint_pulse_for_as_long),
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
        (Appearance::System, crate::sentences::system, None),
        (Appearance::Light, crate::sentences::light, None),
        (Appearance::Dark, crate::sentences::dark, None),
    ];
    let device = contract::os().facts().device_noun.said(t);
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
            ("appearance", say!(t, appearance), &stops.appearance),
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
                    say!(t, light_and_dark_come_from, device),
                ),
        )
}

type Step = fn(TextSize) -> TextSize;

fn stepper(
    shared: &Shared,
    drawn: TextSize,
    stop: &FocusHandle,
    palette: Palette,
    t: Tongue,
) -> Div {
    let [size, line] = palette.letters().of(look::BODY);
    let tall = px(look::SMALL_BUTTON).max(line + px(look::gap::LG));
    let pressed_in = px(look::HIT).max(tall);
    let steps = |step: Step| {
        let prefs = shared.prefs.clone();
        move |cx: &mut gpui_kit::App| {
            let from = prefs.read(cx).get().drawn_text_size();
            let to = step(from);
            if to != from {
                prefs.update(cx, |prefs, cx| prefs.set_text_size(Some(to), cx));
            }
        }
    };
    let cell = || {
        div()
            .h(tall)
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(palette.border_strong())
    };
    let button = |id: &'static str, name: Words, icon: &'static str, step: Step| {
        let is_at_its_end = step(drawn) == drawn;
        let mark = gpui_kit::svg()
            .path(icon)
            .size(px(look::ICON_ROW).max(size))
            .text_color(palette.foreground())
            .when(is_at_its_end, |mark| mark.opacity(look::PREPARING));
        let steps = steps(step);
        let button = div()
            .id(id)
            .control(Role::Button, name)
            .debug_selector(move || id.to_owned())
            .flex_1()
            .flex()
            .items_center()
            .child(cell().child(mark))
            .when(!is_at_its_end, |button| {
                button
                    .active(|style| style.opacity(look::PRESSED))
                    .on_press(move |_, _, cx| steps(cx))
            });
        let disabled = Patch {
            disabled: is_at_its_end,
            ..Patch::default()
        };
        disabled.on(a11y::keyboard(button, palette.foreground()))
    };
    let (more, fewer) = (steps(TextSize::larger), steps(TextSize::smaller));
    let (up, down) = (steps(TextSize::larger), steps(TextSize::smaller));
    let [smallest, .., largest] = DYNAMIC_TYPE_BODY;
    let number = div()
        .id("account/text-size")
        .control(Role::Slider, say!(t, text_size))
        .debug_selector(|| "account/text-size".to_owned())
        .aria_numeric_value(drawn.points() as f64)
        .aria_min_numeric_value(smallest as f64)
        .aria_max_numeric_value(largest as f64)
        .on_a11y_action(AccessibleAction::Increment, move |_, _, cx| more(cx))
        .on_a11y_action(AccessibleAction::Decrement, move |_, _, cx| fewer(cx))
        .on_key_down(move |event, _, cx| {
            match event.keystroke.key.as_str() {
                _ if event.keystroke.modifiers.modified() => return,
                "right" | "up" => up(cx),
                "left" | "down" => down(cx),
                _ => return,
            }
            cx.stop_propagation();
        })
        .track_focus(stop)
        .flex_1()
        .flex()
        .items_center()
        .child(
            cell()
                .border_x_0()
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .text_size(size)
                .line_height(line)
                .text_color(palette.foreground())
                .child(Words::as_is(drawn.points().to_string())),
        );
    div()
        .h(pressed_in)
        .my((tall - pressed_in) / 2.)
        .flex()
        .child(button(
            "account/text-size/smaller",
            say!(t, smaller_text),
            "icons/minus.svg",
            TextSize::smaller,
        ))
        .child(a11y::keyboard(number, palette.foreground()))
        .child(button(
            "account/text-size/larger",
            say!(t, larger_text),
            "icons/plus.svg",
            TextSize::larger,
        ))
}

fn text_size(
    shared: &Shared,
    stop: &FocusHandle,
    place: &Steady,
    palette: Palette,
    cx: &Context<Root>,
) -> Div {
    let t = Tongue::of(cx);
    let prefs = shared.prefs.read(cx).get();
    let drawn = prefs.drawn_text_size();
    let chosen = prefs.text_size.is_some();
    let system_size = !chosen && !drawn.is_default();
    let points = drawn.points() as f32;
    let [_, line] = palette.letters().of(look::SECONDARY);
    let reset = div()
        .id("account/text-size/reset")
        .control(Role::Button, say!(t, reset_text_size))
        .debug_selector(|| "account/text-size/reset".to_owned())
        .min_h(px(look::HIT))
        .my((line - px(look::HIT)).min(px(0.)) / 2.)
        .flex()
        .items_center()
        .child(
            palette
                .text(look::SECONDARY, FontWeight::MEDIUM, palette.primary())
                .child(say!(t, reset)),
        );
    let reset =
        a11y::keyboard(reset, palette.foreground()).on_press(cx.listener(|root, _, window, cx| {
            root.settings_stops.text_size.focus(window, cx);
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
                .says("account/text-size/title", say!(t, text_size)),
        )
        .child(place.keeps(stepper(shared, drawn, stop, palette, t)))
        .child(
            div()
                .text_size(px(points))
                .line_height(px(points * 1.4))
                .text_color(palette.foreground())
                .says("account/text-size/sample", say!(t, rooms_and_pages_read_at)),
        )
        .when(system_size, |column| {
            column.child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says(
                        "account/text-size/system",
                        say!(t, your_device_asks_for_this),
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
    choices: [(T, Phrase, Option<gpui_kit::Hsla>); N],
    worded: bool,
    palette: Palette,
    set: Set<T>,
    cx: &mut Context<Root>,
) -> Stateful<Div> {
    let t = Tongue::of(cx);
    let values = choices.each_ref().map(|(value, ..)| *value);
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
            let id = SharedString::from(format!("{group}/{}", title.english().to_lowercase()));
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
    use design::look::{Accent, Contrast, Emphasis, Greys, Highlight, Preset};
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
        (crate::sentences::original, Preset::Original),
        (crate::sentences::quiet, Preset::Quiet),
        (crate::sentences::paper, Preset::Paper),
        (crate::sentences::console, Preset::Console),
        (crate::sentences::tiles, Preset::Tiles),
    ]
    .map(|(title, preset)| {
        let swatch = Some(hsla(preset.palette(dark).accent));
        (design::Look { preset, ..chosen }, title, swatch)
    });
    let preset_accent = chosen.preset.palette(dark).accent;
    let ink_accent = chosen.palette(dark).foreground;
    let accents = [
        (crate::sentences::default, Accent::Preset),
        (crate::sentences::ink, Accent::Ink),
        (crate::sentences::indigo, Accent::Indigo),
        (crate::sentences::terracotta, Accent::Terracotta),
        (crate::sentences::green, Accent::Green),
        (crate::sentences::blue, Accent::Blue),
        (crate::sentences::purple, Accent::Purple),
    ]
    .map(|(title, accent)| {
        let colour = match accent {
            Accent::Preset => preset_accent,
            Accent::Ink => ink_accent,
            _ => accent.color(dark).unwrap_or(preset_accent),
        };
        (design::Look { accent, ..chosen }, title, Some(hsla(colour)))
    });
    let highlights = [
        (crate::sentences::blue, Highlight::Blue),
        (crate::sentences::purple, Highlight::Purple),
        (crate::sentences::pink, Highlight::Pink),
        (crate::sentences::cyan, Highlight::Cyan),
    ]
    .map(|(title, highlight)| {
        let swatch = Some(hsla(highlight.color(dark)));
        (
            design::Look {
                highlight,
                ..chosen
            },
            title,
            swatch,
        )
    });
    let greys = [
        (crate::sentences::warm, Greys::Warm),
        (crate::sentences::neutral, Greys::Neutral),
        (crate::sentences::cool, Greys::Cool),
    ]
    .map(|(title, greys)| (design::Look { greys, ..chosen }, title, None));
    let contrast = [
        (crate::sentences::soft, Contrast::Soft),
        (crate::sentences::standard, Contrast::Standard),
        (crate::sentences::crisp, Contrast::Crisp),
    ]
    .map(|(title, contrast)| (design::Look { contrast, ..chosen }, title, None));
    let emphasis = [
        (crate::sentences::regular, Emphasis::Regular),
        (crate::sentences::medium, Emphasis::Medium),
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
    let original = say!(t, reset_to_original);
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
            say!(t, colours),
            picker(
                ("look/preset", say!(t, colours), &stops.preset),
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
            say!(t, accent),
            picker(
                ("look/accent", say!(t, accent), &stops.accent),
                chosen,
                accents,
                false,
                palette,
                set,
                cx,
            ),
        ))
        .child(row(
            "look/highlight",
            say!(t, highlight),
            picker(
                ("look/highlight", say!(t, highlight), &stops.highlight),
                chosen,
                highlights,
                true,
                palette,
                set,
                cx,
            ),
        ))
        .child(row(
            "look/greys",
            say!(t, greys),
            picker(
                ("look/greys", say!(t, greys), &stops.greys),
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
                say!(t, contrast),
                picker(
                    ("look/contrast", say!(t, contrast), &stops.contrast),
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
                        .says("look/contrast/about", say!(t, your_device_asks_for_more)),
                )
            }),
        )
        .child(row(
            "look/emphasis",
            say!(t, emphasis),
            picker(
                ("look/emphasis", say!(t, emphasis), &stops.emphasis),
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
            true => say!(t, words_on_paper_that_add),
            false => say!(t, words_on_paper_that_add_device),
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
                .update(cx, |account, cx| account.back_up(cx))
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
                say!(t, open_messages_with_your_recovery),
                say!(t, type_them_once_and_they),
            ),
            Retype::Move => (
                say!(t, register_your_recovery_words_again),
                say!(t, type_them_once_so_quantum),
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
        let unheard = || Some((notifications::brief(known, cx)?, palette.danger()));
        let trouble = network::trouble(known, &drawn.networks, palette, t).or_else(unheard);
        let node = known.node_in_use();
        let said = match trouble {
            Some((trouble, ink)) => Some(Line::new(trouble, ink).at(format!("{id}/trouble"))),
            None => has_address(&node.url).then(|| {
                let host = Words::as_is(node.host().to_owned());
                Line::new(host, palette.muted()).at(format!("{id}/host"))
            }),
        };
        let mark = networks::mark(&label, &known.mark, look::SMALL_BUTTON, palette);
        let current = known.current().then(|| say!(t, current));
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
        KeyLevel::SecureEnclave => say!(t, sealed_by_secure_enclave_hardware),
        KeyLevel::Keychain => say!(t, ios_keychain_this_device_only),
        KeyLevel::OsKeyring => say!(t, system_keyring),
        KeyLevel::File => say!(t, key_file),
        KeyLevel::Browser => say!(t, this_browser_not_extractable),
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
            words(&keychain, Tongue::ENGLISH),
            "iOS Keychain, this device only, software-backed"
        );
        let enclave = kept(KeyLevel::SecureEnclave, true);
        assert_eq!(
            words(&enclave, Tongue::brought("ko")),
            "Secure Enclave로 봉인, 하드웨어로 보호"
        );
    }
}
