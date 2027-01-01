//! What is open over one window's desk, and the words for it: the dialogs
//! on a scrim (Spotlight, Settings, Approve), the network switcher and the
//! bar's menus, and which network Settings › Networks shows the page of.
//! A pop-out's opens Spotlight, pressed there, and Settings where they open
//! over the window in front; the rest open on the console or in a dialog window.
//! Its methods are the one writer; it closes itself when the network is
//! left (its `Session` observer).
use super::{Session, SessionState, Windows};
use ducktape_host::backend::{NetworkPlace, SpotlightFrom};
use ducktape_host::locale::Phrase;
use ducktape_host::runtime::pages;
use gpui_kit::{App, Context, Entity, Subscription};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overlay {
    Spotlight,
    Approve,
    Consent(u64),
    Card(u64),
    Settings(SettingsPage),
    Network,
    Menu(Popover),
}

impl Overlay {
    pub(crate) fn sort(self) -> Self {
        match self {
            Self::Settings(_) => Self::Settings(SettingsPage::default()),
            Self::Consent(_) => Self::Consent(0),
            Self::Card(_) => Self::Card(0),
            other => other,
        }
    }

    pub(crate) fn covers(self) -> bool {
        !matches!(self, Self::Network | Self::Menu(_))
    }

    pub(crate) fn title(self, t: ducktape_host::locale::Tongue) -> ducktape_host::locale::Words {
        match self {
            Self::Settings(_) => say!(t, settings),
            Self::Approve => say!(t, add_device),
            Self::Consent(_) => say!(t, confirm),
            Self::Card(_) => say!(t, link),
            Self::Network => say!(t, networks),
            _ => ducktape_host::locale::Words::as_is("Ducktape"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Popover {
    Node,
    Account,
    Notifications,
    Group(&'static str),
    /// A network rail tile's menu, by the tile's place.
    NetworkTile(usize),
    /// The windows a pane can turn to, from its strip.
    Tabs(u64),
    /// What a pane's strip does past closing it.
    Window(u64),
}

impl Popover {
    /// The pane whose strip it hangs from.
    pub(crate) fn pane(self) -> Option<u64> {
        match self {
            Self::Tabs(pane) | Self::Window(pane) => Some(pane),
            _ => None,
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Node => "node-status",
            Self::Account => "account-menu",
            Self::Notifications => "notifications",
            Self::Group(_) => "group-menu",
            Self::NetworkTile(_) => "network-tile-menu",
            Self::Tabs(_) => "pane-tabs-menu",
            Self::Window(_) => "pane-menu",
        }
    }

    pub(crate) fn name(self, t: ducktape_host::locale::Tongue) -> ducktape_host::locale::Words {
        match self {
            Self::Node => say!(t, node_status),
            Self::Account => say!(t, account),
            Self::Notifications => say!(t, notifications),
            Self::Group(group) => ducktape_host::locale::Words::as_is(group),
            Self::NetworkTile(_) => say!(t, network),
            Self::Tabs(_) => say!(t, open_windows),
            Self::Window(_) => say!(t, window_menu),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    #[default]
    Appearance,
    Notifications,
    Spotlight,
    Shortcuts,
    Networks,
    Updates,
    #[cfg(not(target_arch = "wasm32"))]
    Sessions,
    Devices,
    /// How this computer checks that it is its person.
    Check,
    About,
}

impl SettingsPage {
    const EVERY: &[Self] = &[
        Self::Appearance,
        Self::Notifications,
        Self::Spotlight,
        Self::Shortcuts,
        #[cfg(not(target_arch = "wasm32"))]
        Self::Updates,
        #[cfg(not(target_arch = "wasm32"))]
        Self::Sessions,
        Self::Check,
        Self::Devices,
        Self::Networks,
        Self::About,
    ];

    /// The pages this app offers.
    pub(crate) fn every() -> impl Iterator<Item = Self> {
        (Self::EVERY.iter().copied()).filter(|page| match page {
            Self::Networks => ducktape_host::session::keeps_networks(),
            Self::Check => pages::check().is_some(),
            _ => true,
        })
    }

    pub(crate) fn slug(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Notifications => "notifications",
            Self::Spotlight => "spotlight",
            Self::Shortcuts => "shortcuts",
            Self::Devices => "devices",
            Self::Check => pages::CHECK.key,
            Self::Networks => "networks",
            Self::Updates => "updates",
            #[cfg(not(target_arch = "wasm32"))]
            Self::Sessions => "sessions",
            Self::About => "about",
        }
    }

    /// The page a slug names, offered here or not: an address is read before the shell installs its services.
    pub(crate) fn of_slug(slug: &str) -> Option<Self> {
        (Self::EVERY.iter().copied()).find(|page| page.slug() == slug)
    }

    pub(crate) fn name(self) -> Phrase {
        match self {
            Self::Appearance => crate::sentences::appearance,
            Self::Notifications => crate::sentences::notifications,
            Self::Spotlight => crate::sentences::spotlight,
            Self::Shortcuts => crate::sentences::shortcuts,
            Self::Devices => crate::sentences::camera_and_mic,
            Self::Check => pages::CHECK.name,
            Self::Networks => crate::sentences::networks,
            Self::Updates => crate::sentences::updates,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Sessions => crate::sentences::outside_sessions,
            Self::About => crate::sentences::about,
        }
    }

    pub(crate) fn beside(self) -> Phrase {
        match self {
            Self::Appearance => crate::sentences::theme_dark_mode_colours_language,
            Self::Notifications => crate::sentences::banners_which_programs_may_notify,
            Self::Spotlight => crate::sentences::how_what_is_found_is,
            Self::Shortcuts => crate::sentences::keys,
            Self::Devices => crate::sentences::programs_you_allowed,
            Self::Check => pages::CHECK.beside,
            Self::Networks => crate::sentences::add_leave_order,
            Self::Updates => crate::sentences::version_channel,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Sessions => crate::sentences::agents_on_this_computer,
            Self::About => crate::sentences::version_log_privacy_policy,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hosted {
    pub(crate) program: &'static str,
    pub(crate) instance: u64,
    pub(crate) body: Option<(f32, f32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    Open(&'static str),
    Network(ducktape_host::session::NetworkAction),
    Settings,
    Page(SettingsPage),
    RecoveryWords,
    CreateAccount,
    Lock,
    Appearance(crate::backend::Appearance),
    Help,
    /// The window with the keys shown alone on a split desk, or the split again: `true` where it stands alone now.
    Alone(bool),
    Side(crate::ui::layout::Side),
    KeepOnTop(crate::shell::WindowKey),
    Another(&'static str),
    Notifications,
    Account,
    Link(String),
    Act(ActSpot),
    /// Whom Ask sends to from now on.
    Agent(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActSpot {
    pub(crate) chain: String,
    pub(crate) instance: u64,
    pub(crate) key: u64,
    /// The act's own word for itself, which its row's Enter says.
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) inputs: Vec<(String, String)>,
    pub(crate) values: Vec<String>,
}

impl ActSpot {
    pub(crate) fn asked(&self) -> Option<&(String, String)> {
        self.inputs.get(self.values.len())
    }
}

pub(crate) fn act_key(instance: u64, key: u64) -> String {
    format!("act/{}/{instance}/{key}", crate::runtime::acts::boot())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn act_of_key(key: &str) -> Option<(u64, u64)> {
    let mut parts = key.strip_prefix("act/")?.split('/');
    let boot = parts.next()?.parse::<u64>().ok()?;
    let instance = parts.next()?.parse::<u64>().ok()?;
    let act = parts.next()?.parse::<u64>().ok()?;
    let this_run = boot == crate::runtime::acts::boot();
    let whole = parts.next().is_none();
    (this_run && whole).then_some((instance, act))
}

fn network_key(action: &ducktape_host::session::NetworkAction) -> String {
    use ducktape_host::session::NetworkAction;
    match action {
        NetworkAction::Switch(url) => format!("network/{url}"),
        NetworkAction::Add => "add-network".into(),
        NetworkAction::Manage => "manage-networks".into(),
        NetworkAction::Apart(url) => format!("apart/{url}"),
        NetworkAction::Move(url, to) => format!("move/{url}/{to}"),
        NetworkAction::Forget(url) => format!("forget/{url}"),
        NetworkAction::Leave(url) => format!("leave/{url}"),
        NetworkAction::Verify(on) => format!("verify/{on}"),
    }
}

impl Spot {
    pub(crate) fn key(&self) -> String {
        use crate::backend::Appearance;
        match self {
            Spot::Open(program) | Spot::Another(program) => format!("program/{program}"),
            Spot::Network(action) => network_key(action),
            Spot::Link(link) => link.clone(),
            Spot::Settings => "settings".into(),
            Spot::Page(page) => format!("settings/{}", page.slug()),
            Spot::RecoveryWords => "recovery-words".into(),
            Spot::CreateAccount => "create-account".into(),
            Spot::Lock => "lock".into(),
            Spot::Appearance(Appearance::Light) => "appearance/light".into(),
            Spot::Appearance(Appearance::Dark) => "appearance/dark".into(),
            Spot::Appearance(Appearance::System) => "appearance/system".into(),
            Spot::Help => "help".into(),
            Spot::Alone(_) => "show-alone".into(),
            Spot::Side(side) => format!("move-{}", side.name()),
            Spot::KeepOnTop(_) => "keep-on-top".into(),
            Spot::Notifications => "notifications".into(),
            Spot::Account => "account".into(),
            Spot::Act(act) => act_key(act.instance, act.key),
            Spot::Agent(agent) => format!("ask/{agent}"),
        }
    }
}

/// One row Spotlight lists: what it is (`kind`), its words, the name it is found by beside its title
/// (`also`), what running it does, and its network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpotRow {
    pub(crate) kind: ducktape_host::locale::Phrase,
    pub(crate) title: ducktape_host::locale::Words,
    pub(crate) also: ducktape_host::locale::Words,
    pub(crate) meta: ducktape_host::locale::Words,
    pub(crate) spot: Spot,
    pub(crate) held: bool,
    pub(crate) network: Option<RowNetwork>,
}

/// The network a Spotlight row is of: the chain it runs on and the name it is shown by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowNetwork {
    pub(crate) chain: String,
    pub(crate) label: String,
    pub(crate) connected: bool,
}

/// What a picked Spotlight row runs, and the chain it runs on: none for the app's own rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Picked {
    pub(crate) chain: Option<String>,
    pub(crate) spot: Spot,
}

impl SpotRow {
    pub(crate) fn chain(&self) -> Option<&str> {
        self.network.as_ref().map(|network| network.chain.as_str())
    }

    pub(crate) fn picked(&self) -> Picked {
        Picked {
            chain: self.chain().map(str::to_owned),
            spot: self.spot.clone(),
        }
    }
}

/// The network whose page Settings shows, and whether it stands at the question before the network is forgotten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NetworkShown {
    pub(crate) place: NetworkPlace,
    pub(crate) forgets: Option<Forgets>,
}

/// Forgetting a network, asked first. `Leaving`: a window here is on it, as the question was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Forgets {
    Leaving,
    Unopened,
}

impl Forgets {
    pub(crate) fn of(place: &NetworkPlace, windows: &Windows, cx: &App) -> Self {
        match windows.is_on(place, cx) {
            true => Self::Leaving,
            false => Self::Unopened,
        }
    }
}

pub(crate) struct Overlays {
    open: Option<Overlay>,
    card: Option<Hosted>,
    page: SettingsPage,
    devices_opened: bool,
    network: Option<NetworkShown>,
    asks_to_use: Option<SpotlightFrom>,
    asked_in_the_launcher: Option<NetworkShown>,
    left_by_keys: bool,
    _session: Option<Subscription>,
}

impl Overlays {
    pub(crate) fn new(session: &Entity<Session>, cx: &mut Context<Self>) -> Self {
        let on = |session: &SessionState| {
            (
                session.connected,
                session.network.clone(),
                session.chain.clone(),
            )
        };
        let mut was = on(session.read(cx).get());
        let observing = cx.observe(session, move |this: &mut Self, session, cx| {
            let now = on(session.read(cx).get());
            let (connected, network, chain) = std::mem::replace(&mut was, now.clone());
            let left = (connected && !now.0) || network != now.1 || chain != now.2;
            if left {
                this.card = None;
                this.set(None, cx);
            }
        });
        Self {
            card: None,
            open: None,
            page: SettingsPage::default(),
            devices_opened: false,
            network: None,
            asks_to_use: None,
            asked_in_the_launcher: None,
            left_by_keys: false,
            _session: Some(observing),
        }
    }

    pub(crate) fn of_the_app() -> Self {
        Self {
            card: None,
            open: None,
            page: SettingsPage::default(),
            devices_opened: false,
            network: None,
            asks_to_use: None,
            asked_in_the_launcher: None,
            left_by_keys: false,
            _session: None,
        }
    }

    pub(crate) fn card(&self) -> Option<Hosted> {
        self.card
    }

    pub(crate) fn open_card(
        &mut self,
        program: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if self.waits_on_a_yes() {
            return None;
        }
        let instance = crate::ui::layout::fresh_instance();
        let card = Hosted {
            program,
            instance,
            body: None,
        };
        self.host_card(card, cx);
        Some(instance)
    }

    pub(super) fn host_card(&mut self, card: Hosted, cx: &mut Context<Self>) {
        self.card = Some(card);
        self.set(Some(Overlay::Card(card.instance)), cx);
    }

    pub(super) fn leave_card(&mut self, cx: &mut Context<Self>) {
        self.card = None;
        self.set(None, cx);
    }

    pub(crate) fn measure_card(&mut self, instance: u64, body: (f32, f32), cx: &mut Context<Self>) {
        let Some(card) = self.card.as_mut().filter(|card| card.instance == instance) else {
            return;
        };
        if card.body != Some(body) {
            card.body = Some(body);
            cx.notify();
        }
    }

    pub(crate) fn get(&self) -> &Option<Overlay> {
        &self.open
    }

    /// The person is back at the app, maybe from the OS's settings: the page that shows what those hold reads it again.
    pub(crate) fn came_back(&self, cx: &mut Context<Self>) {
        let shows_networks = self.open == Some(Overlay::Settings(SettingsPage::Networks));
        let nodes = ducktape_host::session::LocalNodes::of(cx).filter(|_| shows_networks);
        if let Some(nodes) = nodes {
            nodes.update(cx, |nodes, cx| nodes.reread_what_the_os_lets(cx));
        }
    }

    /// Takes `open`; notifies when it moved. Anything opening forgets that
    /// the keys left the last menu.
    fn set(&mut self, open: Option<Overlay>, cx: &mut Context<Self>) {
        let open = match (self.open, open) {
            (Some(Overlay::Consent(_)), None) => self.card.map(|card| Overlay::Card(card.instance)),
            (_, Some(Overlay::Card(_) | Overlay::Consent(_))) => open,
            _ => {
                self.card = None;
                open
            }
        };
        if open.is_some() {
            self.left_by_keys = false;
        }
        if self.open == open {
            return;
        }
        self.network = None;
        self.asks_to_use = None;
        let opens_networks = open == Some(Overlay::Settings(SettingsPage::Networks));
        let nodes = ducktape_host::session::LocalNodes::of(cx).filter(|_| opens_networks);
        if let Some(nodes) = nodes {
            nodes.update(cx, |nodes, cx| nodes.reread(cx));
        }
        let opens_notices = open == Some(Overlay::Settings(SettingsPage::Notifications));
        let registrar = push::Registered::of(cx).filter(|_| opens_notices);
        if let Some(registrar) = registrar {
            registrar.update(cx, |registrar, cx| registrar.look_again(cx));
        }
        self.devices_opened = match open {
            Some(Overlay::Settings(page)) => {
                self.page = page;
                self.devices_opened || page == SettingsPage::Devices
            }
            _ => false,
        };
        self.open = open;
        cx.notify();
    }

    pub(crate) fn toggle(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        let _timed = timed();
        let open = (self.open != Some(overlay)).then_some(overlay);
        self.set(open, cx);
    }

    pub(crate) fn open(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        let _timed = timed();
        self.set(Some(overlay), cx);
    }

    /// The consent ask whose card is open here.
    pub(crate) fn asking(&self) -> Option<u64> {
        match self.open {
            Some(Overlay::Consent(ask)) => Some(ask),
            _ => None,
        }
    }

    pub(crate) fn waits_on_a_yes(&self) -> bool {
        let is_a_question = matches!(self.open, Some(Overlay::Consent(_) | Overlay::Approve));
        let of_a_network = self.asks_to_forget() | self.asked_in_the_launcher.is_some();
        is_a_question | of_a_network | self.asks_to_use.is_some()
    }

    pub(crate) fn asks_to_use(&self) -> Option<&SpotlightFrom> {
        self.asks_to_use.as_ref()
    }

    pub(crate) fn ask_to_use(&mut self, from: SpotlightFrom, cx: &mut Context<Self>) {
        self.asks_to_use = Some(from);
        cx.notify();
    }

    pub(crate) fn answer_to_use(&mut self, cx: &mut Context<Self>) -> Option<SpotlightFrom> {
        cx.notify();
        self.asks_to_use.take()
    }

    pub(crate) fn asked_in_the_launcher(&self) -> Option<&NetworkShown> {
        self.asked_in_the_launcher.as_ref()
    }

    pub(crate) fn ask_in_the_launcher(
        &mut self,
        asked: Option<NetworkShown>,
        cx: &mut Context<Self>,
    ) {
        if self.asked_in_the_launcher != asked {
            self.asked_in_the_launcher = asked;
            cx.notify();
        }
    }

    fn asks_to_forget(&self) -> bool {
        (self.network.as_ref()).is_some_and(|network| network.forgets.is_some())
    }

    pub(crate) fn follow_consent(&mut self, card: Option<u64>, cx: &mut Context<Self>) {
        let _timed = timed();
        match (self.open, card) {
            (None | Some(Overlay::Card(_) | Overlay::Consent(_)), Some(ask)) => {
                self.set(Some(Overlay::Consent(ask)), cx)
            }
            (Some(Overlay::Consent(_)), None) => self.set(None, cx),
            _ => {}
        }
    }

    pub(crate) fn show_settings(
        this: &Entity<Self>,
        page: Option<SettingsPage>,
        any_device_allowed: bool,
        cx: &mut App,
    ) {
        let offered = page.filter(|page| SettingsPage::every().any(|offered| offered == *page));
        match offered {
            Some(page) => Self::open_page(this, page, cx),
            None => this.update(cx, |overlays, cx| {
                overlays.open_settings(any_device_allowed, cx)
            }),
        }
    }

    pub(crate) fn open_settings(&mut self, any_device_allowed: bool, cx: &mut Context<Self>) {
        let page = match self.page {
            SettingsPage::Devices if !self.lists_devices(any_device_allowed) => {
                SettingsPage::default()
            }
            page => page,
        };
        self.open(Overlay::Settings(page), cx);
    }

    pub(crate) fn lists_devices(&self, any_allowed: bool) -> bool {
        any_allowed || self.devices_opened
    }

    pub(crate) fn open_page(this: &Entity<Self>, page: SettingsPage, cx: &mut App) {
        this.update(cx, |overlays, cx| {
            if overlays.network.take().is_some() {
                cx.notify();
            }
            overlays.open(Overlay::Settings(page), cx)
        });
    }

    pub(crate) fn network(&self) -> Option<&NetworkShown> {
        self.network.as_ref()
    }

    pub(crate) fn show_network(this: &Entity<Self>, network: Option<NetworkPlace>, cx: &mut App) {
        let shown = network.map(|place| NetworkShown {
            place,
            forgets: None,
        });
        this.update(cx, |overlays, cx| overlays.shows(shown, cx));
    }

    /// The question before the network at `place` is forgotten, over its page.
    pub(crate) fn ask_to_forget(
        this: &Entity<Self>,
        place: NetworkPlace,
        forgets: Forgets,
        cx: &mut App,
    ) {
        let shown = NetworkShown {
            place,
            forgets: Some(forgets),
        };
        this.update(cx, |overlays, cx| overlays.shows(Some(shown), cx));
    }

    fn shows(&mut self, network: Option<NetworkShown>, cx: &mut Context<Self>) {
        if self.network != network {
            self.network = network;
            cx.notify();
        }
    }

    /// How many screens stand here over the window's own: what covers it, a network's page in it, and its question.
    pub(crate) fn steps_back(&self) -> usize {
        match self.open.is_some_and(Overlay::covers) {
            true => {
                1 + usize::from(self.card.is_some() && self.asking().is_some())
                    + usize::from(self.network.is_some())
                    + usize::from(self.asks_to_forget())
            }
            false => 0,
        }
    }

    /// Back out of the last of them, or of a menu, which is none; whether it was one.
    pub(crate) fn step_back(&mut self, cx: &mut Context<Self>) -> bool {
        let _timed = timed();
        let was_covered = self.steps_back() > 0;
        match self.network.take() {
            Some(asked) if asked.forgets.is_some() => {
                let page = NetworkShown {
                    forgets: None,
                    ..asked
                };
                self.shows(Some(page), cx);
            }
            Some(_) => cx.notify(),
            None => self.set(None, cx),
        }
        was_covered
    }

    pub(crate) fn close(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        let _timed = timed();
        let open = match (self.open, overlay) {
            (Some(Overlay::Settings(_)), Overlay::Settings(_))
            | (Some(Overlay::Menu(_)), Overlay::Menu(_)) => true,
            (open, overlay) => open == Some(overlay),
        };
        if open {
            self.set(None, cx);
        }
    }

    pub(crate) fn close_by_keys(&mut self, menu: Overlay, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.open == Some(menu) {
            self.set(None, cx);
            self.left_by_keys = true;
        }
    }

    pub(crate) fn take_left_by_keys(&mut self) -> bool {
        std::mem::take(&mut self.left_by_keys)
    }

    pub(crate) fn submit(
        &mut self,
        picked: Option<Picked>,
        cx: &mut Context<Self>,
    ) -> Option<Picked> {
        if picked.is_some() {
            self.close(Overlay::Spotlight, cx);
        }
        picked
    }
}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.overlay")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};

    fn overlays(cx: &mut TestAppContext) -> (Entity<Session>, Entity<Overlays>) {
        let session = cx.update(super::super::tests::session);
        session.update(cx, |session, cx| {
            session.seed(
                SessionState {
                    connected: true,
                    network: "testkit".into(),
                    chain: "testkit#1".into(),
                    ..SessionState::default()
                },
                cx,
            )
        });
        let overlays = cx.new(|cx| Overlays::new(&session, cx));
        (session, overlays)
    }

    #[gpui_kit::test]
    fn a_network_shown_in_settings_goes_back_to_the_list_whenever_settings_moves(
        cx: &mut TestAppContext,
    ) {
        let (_session, overlays) = overlays(cx);
        let place = NetworkPlace {
            network: "testkit".into(),
            founded: 1,
            genesis: None,
        };
        let shown = |cx: &mut TestAppContext| {
            overlays.read_with(cx, |it, _| it.network().map(|shown| shown.place.clone()))
        };
        let networks = Overlay::Settings(SettingsPage::Networks);
        overlays.update(cx, |it, cx| it.open(networks, cx));
        cx.update(|cx| Overlays::show_network(&overlays, Some(place.clone()), cx));
        assert_eq!(shown(cx), Some(place.clone()));
        cx.update(|cx| Overlays::open_page(&overlays, SettingsPage::Networks, cx));
        assert_eq!(shown(cx), None, "the Workspaces tab shows the list");
        cx.update(|cx| Overlays::show_network(&overlays, Some(place.clone()), cx));
        overlays.update(cx, |it, cx| it.close(networks, cx));
        assert_eq!(
            shown(cx),
            None,
            "Settings closed forgets the network it showed"
        );
    }

    #[gpui_kit::test]
    fn the_question_before_a_network_is_forgotten_is_one_step_over_its_page(
        cx: &mut TestAppContext,
    ) {
        let (_session, overlays) = overlays(cx);
        let place = NetworkPlace {
            network: "testkit".into(),
            founded: 1,
            genesis: None,
        };
        let networks = Overlay::Settings(SettingsPage::Networks);
        overlays.update(cx, |it, cx| it.open(networks, cx));
        cx.update(|cx| Overlays::show_network(&overlays, Some(place.clone()), cx));
        cx.update(|cx| Overlays::ask_to_forget(&overlays, place, Forgets::Leaving, cx));
        let stands = |cx: &mut TestAppContext| {
            overlays.read_with(cx, |it, _| {
                let asks = it.network().map(|shown| shown.forgets.is_some());
                (it.steps_back(), asks)
            })
        };
        let mut walked = vec![stands(cx)];
        for _ in 0..3 {
            overlays.update(cx, |it, cx| it.step_back(cx));
            walked.push(stands(cx));
        }
        let steps = [(3, Some(true)), (2, Some(false)), (1, None), (0, None)];
        assert_eq!(
            walked, steps,
            "× Back does not walk the question's own steps"
        );
        overlays.update(cx, |it, cx| it.open(networks, cx));
        assert_eq!(stands(cx), (1, None), "Settings opened again still asks");
    }

    #[gpui_kit::test]
    fn a_real_question_takes_the_card_out_of_reach_until_it_is_answered(cx: &mut TestAppContext) {
        let (_, overlays) = overlays(cx);
        overlays.update(cx, |it, cx| {
            let id = it.open_card("calendar", cx).unwrap();
            it.follow_consent(Some(53), cx);
            assert_eq!(it.steps_back(), 2);
            assert_eq!(it.open_card("shop", cx), None);
            it.close(Overlay::Card(id), cx);
            assert_eq!(it.asking(), Some(53));
            it.follow_consent(None, cx);
            assert_eq!(*it.get(), Some(Overlay::Card(id)));
            assert_eq!(it.card().unwrap().program, "calendar");
            assert!(it.step_back(cx));
            assert_eq!(it.card(), None);
            let fresh = it.open_card("calendar", cx).unwrap();
            it.close(Overlay::Card(id), cx);
            assert_eq!(*it.get(), Some(Overlay::Card(fresh)));
            it.follow_consent(Some(54), cx);
            assert!(it.step_back(cx));
            assert_eq!(*it.get(), Some(Overlay::Card(fresh)));
            it.close(Overlay::Card(fresh), cx);
            assert_eq!(it.card(), None);
        });
    }

    #[gpui_kit::test]
    fn settings_opens_on_its_last_page_and_closes_by_kind(cx: &mut TestAppContext) {
        let (_, overlays) = overlays(cx);
        let open = |cx: &mut TestAppContext| overlays.read_with(cx, |it, _| *it.get());
        overlays.update(cx, |it, cx| {
            it.open(Overlay::Settings(SettingsPage::Networks), cx)
        });
        overlays.update(cx, |it, cx| {
            it.close(Overlay::Settings(SettingsPage::About), cx)
        });
        assert_eq!(open(cx), None);
        overlays.update(cx, |it, cx| it.open_settings(false, cx));
        assert_eq!(open(cx), Some(Overlay::Settings(SettingsPage::Networks)));
        overlays.update(cx, |it, cx| it.toggle(Overlay::Menu(Popover::Node), cx));
        overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
        assert_eq!(open(cx), Some(Overlay::Menu(Popover::Node)));
        overlays.update(cx, |it, cx| it.close(Overlay::Menu(Popover::Account), cx));
        assert_eq!(open(cx), None);
    }

    #[gpui_kit::test]
    fn an_address_of_a_page_this_app_does_not_offer_opens_settings_on_another(
        cx: &mut TestAppContext,
    ) {
        let (_, overlays) = overlays(cx);
        for (reads_only, opens) in [
            (true, SettingsPage::Appearance),
            (false, SettingsPage::Networks),
        ] {
            ducktape_host::contract::testing::reads_only_for_test(reads_only);
            let named = SettingsPage::of_slug("networks");
            assert_eq!(named, Some(SettingsPage::Networks));
            cx.update(|cx| Overlays::show_settings(&overlays, named, false, cx));
            let open = overlays.read_with(cx, |it, _| *it.get());
            assert_eq!(open, Some(Overlay::Settings(opens)));
        }
    }

    #[gpui_kit::test]
    fn settings_reopens_on_camera_and_mic_only_while_a_view_is_allowed_one(
        cx: &mut TestAppContext,
    ) {
        let (_, overlays) = overlays(cx);
        let devices = Overlay::Settings(SettingsPage::Devices);
        let asked_for = |any_allowed: bool, cx: &mut TestAppContext| {
            overlays.update(cx, |it, cx| {
                it.open_settings(any_allowed, cx);
                *it.get()
            })
        };
        overlays.update(cx, |it, cx| it.open(devices, cx));
        assert_eq!(
            asked_for(false, cx),
            Some(devices),
            "Settings asked for again left the page it shows"
        );
        overlays.update(cx, |it, cx| it.close(devices, cx));
        assert_eq!(asked_for(true, cx), Some(devices));
        overlays.update(cx, |it, cx| it.close(devices, cx));
        assert_eq!(
            asked_for(false, cx),
            Some(Overlay::Settings(SettingsPage::default())),
            "Settings opened on a page its menu does not list"
        );
        assert!(!overlays.read_with(cx, |it, _| it.lists_devices(false)));
    }

    #[gpui_kit::test]
    fn a_menu_closes_by_keys_only_while_it_is_open(cx: &mut TestAppContext) {
        let (_, overlays) = overlays(cx);
        let bell = Overlay::Menu(Popover::Notifications);
        overlays.update(cx, |it, cx| it.open(bell, cx));
        overlays.update(cx, |it, cx| {
            it.open(Overlay::Settings(SettingsPage::Notifications), cx)
        });
        overlays.update(cx, |it, cx| it.close_by_keys(bell, cx));
        assert_eq!(
            overlays.read_with(cx, |it, _| *it.get()),
            Some(Overlay::Settings(SettingsPage::Notifications)),
            "the bell's belt closed Settings"
        );
        assert!(!overlays.update(cx, |it, _| it.take_left_by_keys()));
        overlays.update(cx, |it, cx| it.open(bell, cx));
        overlays.update(cx, |it, cx| it.close_by_keys(bell, cx));
        assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
        assert!(overlays.update(cx, |it, _| it.take_left_by_keys()));
        assert!(!overlays.update(cx, |it, _| it.take_left_by_keys()));
        overlays.update(cx, |it, cx| it.open(bell, cx));
        overlays.update(cx, |it, cx| it.close_by_keys(bell, cx));
        overlays.update(cx, |it, cx| it.open(Overlay::Spotlight, cx));
        assert!(
            !overlays.update(cx, |it, _| it.take_left_by_keys()),
            "an opening kept the last menu's word"
        );
    }

    #[gpui_kit::test]
    fn leaving_the_network_closes_the_overlay(cx: &mut TestAppContext) {
        let (session, overlays) = overlays(cx);
        let (seen, _observing) = crate::shell::entities::tests::notifies(&overlays, cx);
        let edit = |cx: &mut TestAppContext, edit: fn(&mut SessionState)| {
            session.update(cx, |session, cx| {
                let mut state = session.get().clone();
                edit(&mut state);
                session.seed(state, cx);
            });
        };
        overlays.update(cx, |it, cx| {
            it.open(Overlay::Settings(SettingsPage::Networks), cx)
        });
        edit(cx, |session| session.connecting = true);
        assert!(overlays.read_with(cx, |it, _| it.get().is_some()));
        assert_eq!(seen.get(), 1);
        edit(cx, |session| session.connected = false);
        assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
        overlays.update(cx, |it, cx| it.open(Overlay::Spotlight, cx));
        edit(cx, |session| {
            session.connected = true;
            session.network = "other".into();
        });
        assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
        overlays.update(cx, |it, cx| it.open(Overlay::Approve, cx));
        edit(cx, |session| session.chain = "other#2".into());
        assert_eq!(overlays.read_with(cx, |it, _| *it.get()), None);
        assert_eq!(seen.get(), 6);
    }
}
