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
    /// The halo log's window.
    HaloLog,
    /// Settings, on one of its pages.
    Settings(Option<SettingsPage>),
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

pub fn open_web_window(
    address: &str,
    open_tab: impl FnOnce(&str),
) -> ducktape_host::contract::NewWindow {
    use ducktape_host::contract::NewWindow;
    if matches!(Address::read(address), Some(Address::Settings(_))) {
        return NewWindow::OverCurrent;
    }
    open_tab(address);
    NewWindow::Shown
}

impl Address {
    pub(crate) fn of_overlay(overlay: Overlay, chain: Option<String>) -> Self {
        match overlay {
            Overlay::Spotlight => Self::Spotlight,
            Overlay::Approve => Self::AddDevice,
            Overlay::Consent(_) => Self::Consent,
            Overlay::Settings(page) => Self::Settings(Some(page)),
            Overlay::Menu(Popover::Account) => Self::Account,
            Overlay::Menu(Popover::Notifications) => Self::Notifications,
            Overlay::Network
            | Overlay::Menu(
                Popover::Node
                | Popover::Group(_)
                | Popover::NetworkTile(_)
                | Popover::Tabs(_)
                | Popover::Window(_),
            ) => Self::Desk(chain),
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
            ("settings", Some("last")) => Some(Self::Settings(None)),
            ("settings", Some(page)) => page_named(page).map(|page| Self::Settings(Some(page))),
            ("help", None) => Some(Self::Help),
            ("memory", None) => Some(Self::Memory),
            ("halo-log", None) => Some(Self::HaloLog),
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
            Self::HaloLog => write!(formatter, "{ADDRESS_SCHEME}halo-log"),
            Self::Settings(None) => write!(formatter, "{ADDRESS_SCHEME}settings/last"),
            Self::Settings(Some(page)) => {
                write!(formatter, "{ADDRESS_SCHEME}settings/{}", page_name(*page))
            }
            Self::Spotlight => write!(formatter, "{ADDRESS_SCHEME}spotlight"),
            Self::AddDevice => write!(formatter, "{ADDRESS_SCHEME}add-device"),
            Self::Consent => write!(formatter, "{ADDRESS_SCHEME}consent"),
            Self::Account => write!(formatter, "{ADDRESS_SCHEME}account"),
            Self::Notifications => write!(formatter, "{ADDRESS_SCHEME}notifications"),
        }
    }
}

fn page_name(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::Appearance => "appearance",
        SettingsPage::Notifications => "notifications",
        SettingsPage::Spotlight => "spotlight",
        SettingsPage::Shortcuts => "shortcuts",
        SettingsPage::Devices => "devices",
        SettingsPage::Networks => "networks",
        SettingsPage::Updates => "updates",
        #[cfg(not(target_arch = "wasm32"))]
        SettingsPage::Sessions => "sessions",
        SettingsPage::About => "about",
    }
}

fn page_named(name: &str) -> Option<SettingsPage> {
    match name {
        "appearance" => Some(SettingsPage::Appearance),
        "notifications" => Some(SettingsPage::Notifications),
        "spotlight" => Some(SettingsPage::Spotlight),
        "shortcuts" => Some(SettingsPage::Shortcuts),
        "devices" => Some(SettingsPage::Devices),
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
    use super::Address;
    use crate::shell::entities::{Overlay, Popover, SettingsPage};

    #[test]
    fn every_app_address_reads_back_as_the_address_that_wrote_it() {
        let addresses = [
            Address::Desk(None),
            Address::Desk(Some("duckpond-725bcad1".into())),
            Address::Help,
            Address::Memory,
            Address::HaloLog,
            Address::Settings(None),
            Address::Settings(Some(SettingsPage::Appearance)),
            Address::Settings(Some(SettingsPage::Notifications)),
            Address::Settings(Some(SettingsPage::Spotlight)),
            Address::Settings(Some(SettingsPage::Shortcuts)),
            Address::Settings(Some(SettingsPage::Devices)),
            Address::Settings(Some(SettingsPage::Networks)),
            Address::Settings(Some(SettingsPage::Updates)),
            Address::Settings(Some(SettingsPage::Sessions)),
            Address::Settings(Some(SettingsPage::About)),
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
    fn web_settings_never_asks_the_browser_for_a_tab() {
        use ducktape_host::contract::NewWindow;
        for page in [
            None,
            Some(SettingsPage::Appearance),
            Some(SettingsPage::About),
        ] {
            let address = Address::Settings(page).to_string();
            let opened = super::open_web_window(&address, |_| panic!("unexpected tab"));
            assert_eq!(opened, NewWindow::OverCurrent);
        }
        for address in ["ducktape:help", "duck://test/chat", "ducktape:settings/x"] {
            let mut tab = None;
            let opened = super::open_web_window(address, |url| tab = Some(url.to_owned()));
            assert_eq!(opened, NewWindow::Shown);
            assert_eq!(tab.as_deref(), Some(address));
        }
    }

    #[test]
    fn a_settings_window_is_addressed_by_its_page() {
        let notifications = Overlay::Settings(SettingsPage::Notifications);
        assert_eq!(
            Address::of_overlay(notifications, None).to_string(),
            "ducktape:settings/notifications"
        );
    }

    #[test]
    fn a_menu_is_addressed_as_the_console_it_hangs_in() {
        let chain = Some("duckpond-725bcad1".to_owned());
        let menus = [
            Overlay::Network,
            Overlay::Menu(Popover::Node),
            Overlay::Menu(Popover::NetworkTile(0)),
            Overlay::Menu(Popover::Tabs(1)),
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
            "ducktape:settings/view/settings/account",
            "ducktape:help/more",
        ];
        for text in texts {
            assert_eq!(Address::read(text), None, "{text}");
        }
    }
}
