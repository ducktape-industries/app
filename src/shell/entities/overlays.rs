//! What is open over one window's desk, and the words for it: the dialogs
//! on a scrim (Spotlight, Settings, Approve), the network switcher and the
//! bar's menus. Only the console's and a dialog window's open anything; a
//! pop-out's stays shut.
//! Its methods are the one writer; it closes itself when the network is
//! left (its `Session` observer).
use super::{Net, Session, SessionState};
use gpui_kit::{App, Context, Entity, Subscription};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overlay {
    Spotlight,
    Approve,
    Consent(u64),
    Settings(SettingsPage),
    Network,
    Menu(Popover),
}

impl Overlay {
    pub(crate) fn sort(self) -> Self {
        match self {
            Self::Settings(_) => Self::Settings(SettingsPage::default()),
            Self::Consent(_) => Self::Consent(0),
            other => other,
        }
    }

    pub(crate) fn alone(self) -> bool {
        !matches!(
            self,
            Self::Network | Self::Menu(Popover::Node | Popover::Group(_) | Popover::NetworkTile(_))
        )
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Settings(_) => "Settings",
            Self::Approve => "Add a device",
            Self::Consent(_) => "Confirm",
            Self::Menu(Popover::Account) => "Account",
            Self::Menu(Popover::Notifications) => "Notifications",
            Self::Network => "Networks",
            _ => "Ducktape",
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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    #[default]
    Appearance,
    Notifications,
    Networks,
    Updates,
    #[cfg(not(target_arch = "wasm32"))]
    Sessions,
    About,
    View {
        program: &'static str,
        route: Option<&'static str>,
    },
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
    CreateAccount,
    Lock,
    Appearance(crate::backend::Appearance),
    Help,
    FillWindow,
    HoldWindow,
    KeepOnTop,
    Another(&'static str),
    Notifications,
    Account,
    Link(String),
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
            Spot::CreateAccount => "create-account".into(),
            Spot::Lock => "lock".into(),
            Spot::Appearance(Appearance::Light) => "appearance/light".into(),
            Spot::Appearance(Appearance::Dark) => "appearance/dark".into(),
            Spot::Appearance(Appearance::System) => "appearance/system".into(),
            Spot::Help => "help".into(),
            Spot::FillWindow => "fill-window".into(),
            Spot::HoldWindow => "move-window".into(),
            Spot::KeepOnTop => "keep-on-top".into(),
            Spot::Notifications => "notifications".into(),
            Spot::Account => "account".into(),
        }
    }
}

/// One row Spotlight lists: what it is (`kind`), its words, what running it does, and the
/// part of the list it sits in when nothing is typed (`section`), and its network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpotRow {
    pub(crate) kind: String,
    pub(crate) title: String,
    pub(crate) meta: String,
    pub(crate) spot: Spot,
    pub(crate) held: bool,
    pub(crate) section: Option<&'static str>,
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

pub(crate) struct Overlays {
    session: Entity<Session>,
    open: Option<Overlay>,
    page: SettingsPage,
    hosted: Option<Hosted>,
    covered: Option<SettingsPage>,
    left_by_keys: bool,
    _session: Subscription,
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
                this.set(None, cx);
            }
        });
        Self {
            session: session.clone(),
            open: None,
            page: SettingsPage::default(),
            hosted: None,
            covered: None,
            left_by_keys: false,
            _session: observing,
        }
    }

    pub(crate) fn get(&self) -> &Option<Overlay> {
        &self.open
    }

    /// Takes `open`; notifies when it moved. Anything opening forgets that
    /// the keys left the last menu.
    fn set(&mut self, open: Option<Overlay>, cx: &mut Context<Self>) {
        if open.is_some() {
            self.left_by_keys = false;
        }
        if self.open == open {
            return;
        }
        let node = |open: Option<Overlay>| open == Some(Overlay::Menu(Popover::Node));
        let watched = node(open);
        if node(self.open) != watched {
            self.session
                .update(cx, |session, cx| session.node_watched(watched, cx));
        }
        if let Some(Overlay::Settings(page)) = open
            && !matches!(page, SettingsPage::View { .. })
        {
            self.page = page;
        }
        if !matches!(open, Some(Overlay::Consent(_))) {
            self.covered = None;
        }
        self.hosted = match open {
            Some(Overlay::Consent(_)) if self.covered.is_some() => self.hosted,
            Some(Overlay::Settings(SettingsPage::View { program, .. })) => match self.hosted {
                Some(hosted) if hosted.program == program => Some(hosted),
                _ => Some(Hosted {
                    program,
                    instance: crate::ui::layout::fresh_instance(),
                    body: None,
                }),
            },
            _ => None,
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

    pub(crate) fn follow_consent(&mut self, front: Option<(u64, u64)>, cx: &mut Context<Self>) {
        let _timed = timed();
        let hosting = self.hosted.map(|hosted| hosted.instance);
        match (self.open, front) {
            (None | Some(Overlay::Consent(_)), Some((ask, _))) => {
                self.set(Some(Overlay::Consent(ask)), cx)
            }
            (None | Some(Overlay::Consent(_)), None) => {
                let back = self.covered.take().map(Overlay::Settings);
                self.set(back, cx)
            }
            (Some(Overlay::Settings(page)), Some((ask, asker))) if hosting == Some(asker) => {
                self.covered = Some(page);
                self.set(Some(Overlay::Consent(ask)), cx)
            }
            _ => {}
        }
    }

    pub(crate) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.open(Overlay::Settings(self.page), cx);
    }

    pub(crate) fn hosted(&self) -> Option<Hosted> {
        self.hosted
    }

    pub(crate) fn measured_hosted(&mut self, body: (f32, f32), cx: &mut Context<Self>) {
        if let Some(hosted) = &mut self.hosted
            && hosted.body != Some(body)
        {
            hosted.body = Some(body);
            cx.notify();
        }
    }

    pub(crate) fn open_page(this: &Entity<Self>, page: SettingsPage, net: &Net, cx: &mut App) {
        this.update(cx, |overlays, cx| {
            overlays.open(Overlay::Settings(page), cx)
        });
        if let SettingsPage::View {
            route: Some(route), ..
        } = page
        {
            Self::route_hosted(this, route.to_owned(), net, cx);
        }
    }

    pub(crate) fn route_hosted(this: &Entity<Self>, route: String, net: &Net, cx: &mut App) {
        if let Some(hosted) = this.read(cx).hosted() {
            crate::runtime::route_to(&net.network, hosted.program, hosted.instance, route);
        }
    }

    pub(crate) fn close(&mut self, overlay: Overlay, cx: &mut Context<Self>) {
        let _timed = timed();
        let open = match (self.open, overlay) {
            (Some(Overlay::Settings(_)), Overlay::Settings(_))
            | (Some(Overlay::Menu(_)), Overlay::Menu(_)) => true,
            (open, overlay) => open == Some(overlay),
        };
        if open {
            let back = match overlay {
                Overlay::Consent(_) => self.covered.take().map(Overlay::Settings),
                _ => None,
            };
            self.set(back, cx);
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
        overlays.update(cx, |it, cx| it.open_settings(cx));
        assert_eq!(open(cx), Some(Overlay::Settings(SettingsPage::Networks)));
        overlays.update(cx, |it, cx| it.toggle(Overlay::Menu(Popover::Node), cx));
        overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
        assert_eq!(open(cx), Some(Overlay::Menu(Popover::Node)));
        overlays.update(cx, |it, cx| it.close(Overlay::Menu(Popover::Account), cx));
        assert_eq!(open(cx), None);
    }

    #[gpui_kit::test]
    fn a_view_page_keeps_one_seat_per_program_while_it_shows(cx: &mut TestAppContext) {
        let (_, overlays) = overlays(cx);
        let view = |program, route| {
            Overlay::Settings(SettingsPage::View {
                program,
                route: Some(route),
            })
        };
        let hosted = |cx: &mut TestAppContext| overlays.read_with(cx, |it, _| it.hosted());
        overlays.update(cx, |it, cx| {
            it.open(Overlay::Settings(SettingsPage::Networks), cx)
        });
        assert_eq!(hosted(cx), None);
        overlays.update(cx, |it, cx| it.open(view("settings", "account"), cx));
        let first = hosted(cx).expect("a seat for the view");
        assert_eq!((first.program, first.body), ("settings", None));
        overlays.update(cx, |it, cx| it.measured_hosted((580., 646.), cx));
        overlays.update(cx, |it, cx| it.open(view("settings", "agents"), cx));
        let routed = Hosted {
            body: Some((580., 646.)),
            ..first
        };
        assert_eq!(hosted(cx), Some(routed), "the same seat, routed");
        overlays.update(cx, |it, cx| it.open(view("valset", "here"), cx));
        let other = hosted(cx).expect("a seat for the other view");
        assert_ne!(other.instance, first.instance);
        overlays.update(cx, |it, cx| {
            it.close(Overlay::Settings(SettingsPage::About), cx)
        });
        assert_eq!(hosted(cx), None);
        overlays.update(cx, |it, cx| it.open_settings(cx));
        assert_eq!(
            overlays.read_with(cx, |it, _| *it.get()),
            Some(Overlay::Settings(SettingsPage::Networks)),
            "Settings reopens on the last of its own pages"
        );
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
