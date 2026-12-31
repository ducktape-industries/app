//! The shell's state as entities the layers observe: the app-wide ones
//! every shell shares (`ducktape_host::session::Shared`: `Session`,
//! `Chain`, `Account`, `Screen`, `Rail`, `Notifications`, `Toast`,
//! `Prefs`, `Seats`) and the desktop's own, one set per window (`Windows`
//! holds those: `Desk`, `Overlays`, `Front`; and the app's one `Spotlight`), each
//! written by its own methods and by nothing else. `DeskSeats` tells the
//! shared `Seats` which panes the windows' desks hold.

pub(crate) mod actions;
mod arrangement;
mod chrome_drawn;
mod consoles;
mod desk;
mod dot;
mod front;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod gateway;
mod help_drawn;
mod nets;
mod open_networks;
mod overlay_drawn;
mod overlays;
mod pane_drawn;
mod programs_drawn;
mod root_drawn;
mod seat_slot;
mod seats;
#[cfg(not(target_arch = "wasm32"))]
mod sessions;
mod slot_feed;
mod spotlight;
mod spotlight_view;
mod tab_steps;
mod toast_drawn;
mod waited;
mod way_back;
mod windows;

pub(crate) use chrome_drawn::{
    Away, Bar, ChromeDrawn, ChromeFrame, ChromeSources, HeadDrawn, MenuStates, NetworkTile,
    NetworksDrawn, NodeStates, Refused,
};
pub(crate) use desk::Desk;
pub(crate) use dot::{DotDrawn, DotSources};
pub(crate) use ducktape_host::session::{
    Account, AccountEvent, AccountStep, Chain, Common, Derived, Founding, Known, Net, NodeAt,
    Notifications, Observed, Phase, Prefs, Progress, Rail, Reads, Screen, Seats, Session,
    SessionEvent, SessionState, Shared, Slice, Teardown, TeardownState, Toast, permission,
    spawn_on_runtime,
};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use ducktape_host::session::{AccountState, KnownState, Secret};
pub(crate) use front::{Front, Listed, Popped};
pub(crate) use help_drawn::{HelpDrawn, HelpSources};
pub(crate) use nets::{Nets, NetsEvent};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use overlay_drawn::UpdaterMoved;
pub(crate) use overlay_drawn::{
    DialogShown, DialogStates, NetworksShown, OverlayDrawn, OverlaySources, SpotlightList,
};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use overlays::act_of_key;
pub(crate) use overlays::{
    ActSpot, Forgets, Hosted, NetworkShown, Overlay, Overlays, Picked, Popover, RowNetwork,
    SettingsPage, Spot, SpotRow,
};
pub(crate) use pane_drawn::{PaneDrawn, PaneSources, Panes, StripDrawn, TabDrawn};
pub(crate) use programs_drawn::{ProgramsDrawn, ProgramsSources};
pub(crate) use root_drawn::{EndedDrawn, KeyStep, Removes, RootDrawn, RootSources};
pub(crate) use seat_slot::SeatSlot;
pub(crate) use seats::DeskSeats;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use sessions::Sessions;
pub(crate) use slot_feed::SlotFeed;
pub(crate) use spotlight::{
    AskDrawn, Asking, ListFor, Mode as SpotlightMode, Reached, SpotNetwork, Spotlight,
    SpotlightState, listed,
};
pub(crate) use spotlight_view::{
    Choice as SpotlightChoice, Hindered, Laid as SpotlightLaid, Shown as SpotlightShown,
    SpotlightView,
};
pub(crate) use tab_steps::{tell as tell_the_tab, walk};
pub(crate) use toast_drawn::{Stands, ToastDrawn, ToastSources};
pub(crate) use waited::{Waited, waited};
pub(crate) use way_back::WayBack;
#[cfg(target_os = "macos")]
pub(crate) use windows::open_page;
pub(crate) use windows::{OpenedUp, Posted, Questions, Raised, Windows, open_banner, posted};
#[cfg(test)]
mod account_tests;
#[cfg(test)]
mod arrangement_tests;
#[cfg(test)]
mod desk_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod gateway_tests;
#[cfg(test)]
mod nets_tests;
#[cfg(test)]
mod windows_tests;

use crate::shell::layouts::DrawnLayout;
use gpui_kit::{App, AppContext as _, Entity};

#[derive(Clone)]
pub(crate) struct Entities {
    shared: Shared,
    pub(crate) nets: Entity<Nets>,
    pub(crate) windows: Entity<Windows>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) sessions: Entity<Sessions>,
}

impl std::ops::Deref for Entities {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.shared
    }
}

impl Entities {
    pub(crate) fn new(shared: Shared, cx: &mut App) -> Self {
        crate::shell::keys::follow(&shared.common.prefs, cx);
        let nets = cx.new(|cx| Nets::new(shared.common.clone(), shared.net.clone(), cx));
        let windows =
            cx.new(|cx| Windows::new(shared.common.clone(), &shared.net, nets.clone(), cx));
        let desk_seats = cx.new(|cx| DeskSeats::new(&windows, &nets, cx));
        windows.update(cx, |windows, _| windows.followed_by(desk_seats));
        let slot_feed = cx.new(|cx| SlotFeed::new(&windows, &nets, cx));
        windows.update(cx, |windows, _| windows.fed_by(slot_feed));
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            sessions: windows.read(cx).sessions(),
            shared,
            nets,
            windows,
        }
    }

    pub(crate) fn on(&self, net: &Net) -> Self {
        Self {
            shared: Shared::of(&self.shared.common, net),
            ..self.clone()
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        roster: crate::runtime::Roster,
        center: crate::runtime::notify::CenterHandle,
        cx: &mut App,
    ) -> Self {
        Self::new(Shared::for_test(roster, center, cx), cx)
    }
}

#[derive(Clone)]
pub(crate) struct WindowEntities {
    pub(crate) kind: crate::shell::WindowKind,
    pub(crate) net: Net,
    pub(crate) desk: Entity<Desk>,
    pub(crate) overlays: Entity<Overlays>,
    pub(crate) sidebar: Entity<SeatSlot>,
    pub(crate) bell: Entity<SeatSlot>,
    pub(crate) over_all: Entity<SeatSlot>,
    pub(crate) window_width: Entity<Slice<f32>>,
    pub(crate) text_size_hovered: Entity<Slice<bool>>,
    pub(crate) layout: Entity<Derived<DrawnLayout>>,
    pub(crate) chrome: Entity<Derived<ChromeDrawn>>,
    pub(crate) networks: Entity<Derived<NetworksDrawn>>,
    pub(crate) head: Entity<Derived<HeadDrawn>>,
    pub(crate) frame: Entity<Derived<ChromeFrame>>,
    pub(crate) panes: Entity<Panes>,
    pub(crate) overlay: Entity<Derived<OverlayDrawn>>,
    pub(crate) root: Entity<Derived<RootDrawn>>,
    pub(crate) dot_drawn: Entity<Derived<DotDrawn>>,
    pub(crate) toast: Entity<Derived<ToastDrawn>>,
    pub(crate) stands: Stands,
    pub(crate) landing: ducktape_host::render::Landing,
    pub(crate) programs: Entity<Derived<ProgramsDrawn>>,
    pub(crate) help: Entity<Derived<HelpDrawn>>,
    pub(crate) dark: Entity<Derived<bool>>,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) use ducktape_host::session::tests::{notifies, session, source, status};

    pub(crate) fn entities(cx: &mut App) -> Entities {
        let entities = Entities::for_test(Default::default(), Default::default(), cx);
        entities.screen.update(cx, |screen, cx| {
            screen.set(Screen::Desk, cx);
        });
        entities
    }

    pub(crate) fn desk_of(
        app: &Entities,
        key: crate::runtime::WindowKey,
        cx: &gpui_kit::TestAppContext,
    ) -> Entity<Desk> {
        app.windows.read_with(cx, |windows, _| {
            windows.own(key).expect("its window").desk.clone()
        })
    }

    pub(crate) fn the_platform_reports_the_size_it_gave(
        app: &Entities,
        key: crate::runtime::WindowKey,
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let handle = (app.windows).read_with(cx, |windows, _| windows.handles()[&key]);
        cx.update(|cx| handle.update(cx, |_, window, cx| window.bounds_changed(cx)))
            .expect("an open window");
        cx.run_until_parked();
    }

    pub(crate) fn programs(
        app: &Entities,
        key: crate::runtime::WindowKey,
        cx: &gpui_kit::TestAppContext,
    ) -> Vec<&'static str> {
        desk_of(app, key, cx).read_with(cx, |desk, _| {
            (desk.get().panes.iter())
                .map(|pane| pane.content.word())
                .collect()
        })
    }

    pub(crate) fn active(app: &Entities, cx: &gpui_kit::TestAppContext) -> Option<&'static str> {
        app.windows.read_with(cx, |windows, _| windows.active())
    }
}
