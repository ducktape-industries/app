//! What stands over the phone's page and holds the keys while it does: the scan, the consent sheet, an
//! alert, a sheet. The one on top takes them as it comes, Tab goes round inside it and Escape is Back;
//! gone, it gives them back to what had them on the page, while that is still the page.
//! And whether they are in the view that stays over every screen, which takes them by a press in it.

use super::sheet::Sheet;
use super::{Page, Root};
use ducktape_host::a11y;
use ducktape_host::render::KeysHome;
use gpui_kit::component::FocusTrapElement as _;
use gpui_kit::{
    AnyElement, App, Context, Div, FocusHandle, InteractiveElement as _, IntoElement as _,
    KeyBinding, MouseButton, ParentElement as _, SharedString, Stateful, Subscription,
    WeakFocusHandle, Window, actions,
};

actions!(phone, [GoBack]);

const OVER_THE_PAGE: &str = "PhoneOverThePage";

/// Escape, while something stands over the page, is Back.
pub(super) fn bind(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", GoBack, Some(OVER_THE_PAGE))]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cover {
    Scan,
    Consent(u64),
    Alert,
    Sheet(Sheet),
}

/// Where one cover has the keys: anywhere in it, and on its own card as it comes.
#[derive(Clone)]
pub(super) struct Hold {
    within: FocusHandle,
    card: FocusHandle,
}

impl Hold {
    pub(super) fn home(&self) -> KeysHome {
        self.within.clone().into()
    }

    fn new(cx: &App) -> Self {
        Self {
            within: cx.focus_handle(),
            card: cx.focus_handle(),
        }
    }

    /// `card`, a dialog, on the `scrim` called `id`: the only thing a reader is in, and where Tab
    /// goes round.
    pub(super) fn over(
        &self,
        id: SharedString,
        scrim: Stateful<Div>,
        card: Stateful<Div>,
    ) -> AnyElement {
        let card = untapped(a11y::modal(card)).track_focus(&self.card);
        untapped(scrim)
            .child(card)
            .focus_trap(id, &self.within)
            .into_any_element()
    }
}

/// `element`, which a tap gives no keys: a field over it keeps its keyboard.
fn untapped(element: Stateful<Div>) -> Stateful<Div> {
    element.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

pub(super) struct Covers {
    pub(super) scan: Hold,
    pub(super) consent: Hold,
    pub(super) alert: Hold,
    pub(super) sheet: Hold,
    ground: FocusHandle,
    on_top: Option<Cover>,
    page: Option<Page>,
    /// What had the keys on the page while nothing stood over it.
    held: Option<WeakFocusHandle>,
}

impl Covers {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            scan: Hold::new(cx),
            consent: Hold::new(cx),
            alert: Hold::new(cx),
            sheet: Hold::new(cx),
            ground: cx.focus_handle(),
            on_top: None,
            page: None,
            held: None,
        }
    }

    /// The page on screen: the keys stand on it where a control of the page before had them.
    pub(super) fn ground(&self, layer: Stateful<Div>) -> Stateful<Div> {
        untapped(layer).track_focus(&self.ground)
    }

    fn of(&self, cover: Cover) -> &Hold {
        match cover {
            Cover::Scan => &self.scan,
            Cover::Consent(_) => &self.consent,
            Cover::Alert => &self.alert,
            Cover::Sheet(_) => &self.sheet,
        }
    }
}

/// Where the keys are in the view that stays over every screen.
pub(super) struct OverAll {
    home: KeysHome,
    has_the_keys: bool,
}

impl OverAll {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Root>) -> (Self, [Subscription; 2]) {
        let way = cx.focus_handle();
        let told = [
            cx.on_focus_in(&way, window, |root, _, cx| root.keys_over_all(true, cx)),
            cx.on_focus_out(&way, window, |root, _, _, cx| root.keys_over_all(false, cx)),
        ];
        let has_the_keys = false;
        let home = way.into();
        (Self { home, has_the_keys }, told)
    }

    pub(super) fn home(&self) -> &KeysHome {
        &self.home
    }

    pub(super) fn has_the_keys(&self) -> bool {
        self.has_the_keys
    }
}

impl Root {
    fn keys_over_all(&mut self, are_there: bool, cx: &mut Context<Self>) {
        self.over_all.has_the_keys = are_there;
        if !are_there {
            self.over_all.home.left();
        }
        cx.notify();
    }

    /// Whether a control of the page has the keys. One that a press has just opened is drawn nowhere
    /// yet: it is the page's, unless the view over every screen may have moved the keys to it, or
    /// something stands over the page.
    pub(super) fn types_on_the_page(&self, window: &Window, cx: &App) -> bool {
        let ground = &self.covers.ground;
        let Some(held) = window.focused(cx).filter(|held| held != ground) else {
            return false;
        };
        let over_all = &self.over_all;
        let is_over_all = over_all.has_the_keys() || over_all.home.may_move_the_keys(window, cx);
        let may_be_elsewhere = is_over_all || self.cover(cx).is_some();
        ground.contains(&held, window) || !may_be_elsewhere
    }

    fn cover(&self, cx: &App) -> Option<Cover> {
        if self.scan.is_some() {
            return Some(Cover::Scan);
        }
        let sheet = self.sheet.map(Cover::Sheet);
        if self.drawn.joining(cx) {
            return sheet;
        }
        if let Some((ask, _)) = &self.consent {
            return Some(Cover::Consent(*ask));
        }
        if self.alert.is_some() {
            return Some(Cover::Alert);
        }
        sheet
    }

    /// `drawn`, all the window draws: Escape is Back in it while something stands over its page.
    pub(super) fn hears_escape(&self, drawn: Div, cx: &Context<Self>) -> Div {
        let covered = self.cover(cx).is_some() || self.drawer.is_some();
        let drawn = drawn.on_action(cx.listener(|root, _: &GoBack, _, cx| root.back(cx)));
        match covered {
            true => drawn.key_context(OVER_THE_PAGE),
            false => drawn,
        }
    }

    /// What had the keys is drawn no longer (a row its press took away, a step gone by, the page
    /// before): they stay in what stands over the page, else on the page, where Tab goes on. gpui
    /// says so as it draws and draws no frame for keys moved then, so they move once it has, unless
    /// something took them meanwhile.
    pub(super) fn keys_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lost = window.focused(cx);
        cx.defer_in(window, move |root, window, cx| {
            if window.focused(cx) != lost {
                return;
            }
            match root.cover(cx) {
                Some(cover) => root.covers.of(cover).card.focus(window, cx),
                None => root.covers.ground.focus(window, cx),
            }
        });
    }

    /// The keys follow what the frame just drawn shows, `page` under it.
    pub(super) fn keys_follow(
        &mut self,
        page: Option<Page>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cover = self.cover(cx);
        let was = std::mem::replace(&mut self.covers.on_top, cover);
        if let Some(cover) = cover {
            let hold = self.covers.of(cover);
            let entered = hold.within.contains_focused(window, cx);
            if was != Some(cover) && !entered {
                hold.card.focus(window, cx);
            }
            return;
        }
        let same_page = std::mem::replace(&mut self.covers.page, page) == page;
        let focused = window.focused(cx);
        if was.is_some() {
            let held = self.covers.held.take().and_then(|held| held.upgrade());
            match held.filter(|_| same_page) {
                Some(held) => held.focus(window, cx),
                None => window.blur(cx),
            }
        } else if let Some(focused) = focused.filter(|_| !same_page) {
            let on_the_page = self.covers.ground.contains(&focused, window);
            if !on_the_page {
                self.covers.ground.focus(window, cx);
            }
        }
    }

    /// Where the keys stand on a page with nothing over it, asked after every draw: as they go from
    /// one control to the next, those alone are drawn.
    pub(super) fn keys_stand(&mut self, window: &Window, cx: &App) {
        if self.covers.on_top.is_none() {
            self.covers.held = window.focused(cx).map(|held| held.downgrade());
        }
    }
}
