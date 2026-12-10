//! A window's address: what it shows, written so that any host opens it again, a view's or an
//! artifact's pane by its `duck://` link and the app's own windows by a `ducktape:` address.
use crate::shell::entities::{Overlay, Popover, SettingsPage};
use std::fmt;

/// The scheme of the app's own window addresses, such as `ducktape:settings/notifications`.
pub const ADDRESS_SCHEME: &str = "ducktape:";

/// What a window shows, as any host opens it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Address {
    /// A view's or an artifact's pane, by its link.
    Link(String),
    /// A network's console, by its chain; the one in front with none.
    Desk(Option<String>),
    /// The app's help.
    Help,
    /// What the app holds in memory.
    Memory,
    /// Settings, on one of its pages.
    Settings(SettingsAt),
    /// The launcher.
    Spotlight,
    /// "Add a device…".
    AddDevice,
    /// The consent ask in front.
    Consent,
    /// The account menu.
    Account,
    /// The notifications menu.
    Notifications,
}

/// A Settings page, as an address names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SettingsAt {
    /// One of the app's own pages.
    Page(SettingsPage),
    /// A view's settings, by its program, with the route the view is handed.
    View {
        program: String,
        route: Option<String>,
    },
}

impl Address {
    pub(crate) fn of_overlay(overlay: Overlay, chain: Option<String>) -> Self {
        match overlay {
            Overlay::Spotlight => Self::Spotlight,
            Overlay::Approve => Self::AddDevice,
            Overlay::Consent(_) => Self::Consent,
            Overlay::Settings(page) => Self::Settings(SettingsAt::of(page)),
            Overlay::Menu(Popover::Account) => Self::Account,
            Overlay::Menu(Popover::Notifications) => Self::Notifications,
            Overlay::Network
            | Overlay::Menu(Popover::Node | Popover::Group(_) | Popover::NetworkTile(_)) => {
                Self::Desk(chain)
            }
        }
    }

    pub(crate) fn read(text: &str) -> Option<Self> {
        let named = text.strip_prefix(ADDRESS_SCHEME)?;
        let (surface, rest) = match named.split_once('/') {
            Some((surface, rest)) => (surface, Some(rest)),
            None => (named, None),
        };
        match (surface, rest) {
            ("desk", None) => Some(Self::Desk(None)),
            ("desk", Some(chain)) => Some(Self::Desk(Some(chain.to_owned()))),
            ("settings", Some(page)) => SettingsAt::read(page).map(Self::Settings),
            ("help", None) => Some(Self::Help),
            ("memory", None) => Some(Self::Memory),
            ("spotlight", None) => Some(Self::Spotlight),
            ("add-device", None) => Some(Self::AddDevice),
            ("consent", None) => Some(Self::Consent),
            ("account", None) => Some(Self::Account),
            ("notifications", None) => Some(Self::Notifications),
            _ => None,
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(link) => formatter.write_str(link),
            Self::Desk(None) => write!(formatter, "{ADDRESS_SCHEME}desk"),
            Self::Desk(Some(chain)) => write!(formatter, "{ADDRESS_SCHEME}desk/{chain}"),
            Self::Help => write!(formatter, "{ADDRESS_SCHEME}help"),
            Self::Memory => write!(formatter, "{ADDRESS_SCHEME}memory"),
            Self::Settings(at) => write!(formatter, "{ADDRESS_SCHEME}settings/{at}"),
            Self::Spotlight => write!(formatter, "{ADDRESS_SCHEME}spotlight"),
            Self::AddDevice => write!(formatter, "{ADDRESS_SCHEME}add-device"),
            Self::Consent => write!(formatter, "{ADDRESS_SCHEME}consent"),
            Self::Account => write!(formatter, "{ADDRESS_SCHEME}account"),
            Self::Notifications => write!(formatter, "{ADDRESS_SCHEME}notifications"),
        }
    }
}

impl SettingsAt {
    pub(crate) fn of(page: SettingsPage) -> Self {
        match page {
            SettingsPage::View { program, route } => Self::View {
                program: program.to_owned(),
                route: route.map(str::to_owned),
            },
            page => Self::Page(page),
        }
    }

    fn read(text: &str) -> Option<Self> {
        let Some(view) = text.strip_prefix("view/") else {
            return page_named(text).map(Self::Page);
        };
        let (program, route) = match view.split_once('/') {
            Some((program, route)) => (program, Some(route).filter(|route| !route.is_empty())),
            None => (view, None),
        };
        let named = !program.is_empty();
        named.then(|| Self::View {
            program: program.replace("%2F", "/").replace("%25", "%"),
            route: route.map(str::to_owned),
        })
    }
}

impl fmt::Display for SettingsAt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Page(SettingsPage::View { program, route }) => view(formatter, program, *route),
            Self::View { program, route } => view(formatter, program, route.as_deref()),
            Self::Page(SettingsPage::Appearance) => formatter.write_str("appearance"),
            Self::Page(SettingsPage::Notifications) => formatter.write_str("notifications"),
            Self::Page(SettingsPage::Networks) => formatter.write_str("networks"),
            Self::Page(SettingsPage::Updates) => formatter.write_str("updates"),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Page(SettingsPage::Sessions) => formatter.write_str("sessions"),
            Self::Page(SettingsPage::About) => formatter.write_str("about"),
        }
    }
}

fn view(formatter: &mut fmt::Formatter<'_>, program: &str, route: Option<&str>) -> fmt::Result {
    let program = program.replace('%', "%25").replace('/', "%2F");
    match route {
        Some(route) => write!(formatter, "view/{program}/{route}"),
        None => write!(formatter, "view/{program}"),
    }
}

fn page_named(name: &str) -> Option<SettingsPage> {
    match name {
        "appearance" => Some(SettingsPage::Appearance),
        "notifications" => Some(SettingsPage::Notifications),
        "networks" => Some(SettingsPage::Networks),
        "updates" => Some(SettingsPage::Updates),
        #[cfg(not(target_arch = "wasm32"))]
        "sessions" => Some(SettingsPage::Sessions),
        "about" => Some(SettingsPage::About),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Address, SettingsAt};
    use crate::shell::entities::{Overlay, Popover, SettingsPage};

    #[test]
    fn every_app_address_reads_back_as_the_address_that_wrote_it() {
        let view = |route: Option<&str>| SettingsAt::View {
            program: "settings".into(),
            route: route.map(str::to_owned),
        };
        let addresses = [
            Address::Desk(None),
            Address::Desk(Some("duckpond-725bcad1".into())),
            Address::Help,
            Address::Memory,
            Address::Settings(SettingsAt::Page(SettingsPage::Appearance)),
            Address::Settings(SettingsAt::Page(SettingsPage::Notifications)),
            Address::Settings(SettingsAt::Page(SettingsPage::Networks)),
            Address::Settings(SettingsAt::Page(SettingsPage::Updates)),
            Address::Settings(SettingsAt::Page(SettingsPage::Sessions)),
            Address::Settings(SettingsAt::Page(SettingsPage::About)),
            Address::Settings(view(None)),
            Address::Settings(view(Some("account"))),
            Address::Settings(SettingsAt::View {
                program: "ducktape-industries/pages".into(),
                route: Some("agents/3".into()),
            }),
            Address::Spotlight,
            Address::AddDevice,
            Address::Consent,
            Address::Account,
            Address::Notifications,
        ];
        for address in addresses {
            assert_eq!(Address::read(&address.to_string()), Some(address));
        }
    }

    #[test]
    fn a_settings_window_is_addressed_by_its_page() {
        let notifications = Overlay::Settings(SettingsPage::Notifications);
        assert_eq!(
            Address::of_overlay(notifications, None).to_string(),
            "ducktape:settings/notifications"
        );
        let page = SettingsPage::View {
            program: "settings",
            route: Some("account"),
        };
        assert_eq!(
            Address::of_overlay(Overlay::Settings(page), None).to_string(),
            "ducktape:settings/view/settings/account"
        );
        let namespaced = SettingsPage::View {
            program: "ducktape-industries/pages",
            route: Some("agents"),
        };
        assert_eq!(
            Address::of_overlay(Overlay::Settings(namespaced), None).to_string(),
            "ducktape:settings/view/ducktape-industries%2Fpages/agents"
        );
    }

    #[test]
    fn a_menu_of_the_bar_is_addressed_as_the_console_it_hangs_from() {
        let chain = Some("duckpond-725bcad1".to_owned());
        let menus = [
            Overlay::Network,
            Overlay::Menu(Popover::Node),
            Overlay::Menu(Popover::NetworkTile(0)),
        ];
        for menu in menus {
            assert_eq!(
                Address::of_overlay(menu, chain.clone()),
                Address::Desk(chain.clone())
            );
        }
    }

    #[test]
    fn text_that_is_no_app_address_is_left_to_the_links() {
        let texts = [
            "duck://duckpond-725bcad1/chat/room/7",
            "https://example.com",
            "ducktape:",
            "ducktape:settings",
            "ducktape:settings/nowhere",
            "ducktape:settings/view/",
            "ducktape:help/more",
        ];
        for text in texts {
            assert_eq!(Address::read(text), None, "{text}");
        }
    }
}
