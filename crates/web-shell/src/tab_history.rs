//! The tab's own list of where the person has been, so the browser's Back and Forward, its keys and a phone browser's
//! edge swipe walk the screens of the app (`contract::TabHistory`).
//!
//! The app's visits are the one record. The list mirrors how many screens the app has each way, one entry a screen,
//! and an entry holds its place in the list and nothing else, so the address stays the one the tab was opened by. The
//! page hears where the person went and hands it to the app as steps (`Signal::Walked`); the app moves, answers how
//! many screens it has each way now, and the page goes to the entry with that many behind it. The entries stand
//! before the person presses Back, since the browser takes the press without asking the page: it leaves the app
//! only where no screen is left to go back to.
//!
//! A browser skips an entry added since the person last pressed something, and one press of Back then skips every entry
//! of the page and leaves it. So entries are added only after a press, and one that comes late is no loss: the page
//! goes on to an entry it has already where it can. A page opened by a link and never touched has none, and Back leads
//! where the link was pressed.
//!
//! Nothing else in the page writes the list. An address changed by `Location` adds an entry the list knows nothing of.

use ducktape_host::contract::{Inbound, Signal, TabHistory};
use ducktape_host::history::Steps;
use std::cell::RefCell;
use std::ops::RangeInclusive;
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast as _, JsValue};

/// Where the tab stands in its list, and what of it the app has yet to hear.
#[derive(Debug, Default)]
struct List {
    /// The entry the tab shows, counted from the one the page was opened in.
    at: usize,
    /// The last entry known to be there. A tab loaded again can't tell what lies ahead of it, and says none.
    top: usize,
    /// The entry the page asked the browser for, until it stands there.
    asked: Option<usize>,
    /// How many screens the person went that the app was not handed yet, back when negative.
    owed: isize,
    /// Whether the browser drew the way there.
    drawn: bool,
    /// Whether the person pressed something since they last went through the list.
    pressed: bool,
    app: App,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum App {
    /// It is finding out which screen it opens on.
    #[default]
    Opening,
    /// It was handed steps and has not answered.
    Walking,
    Stands(Steps),
}

/// What the page does next.
#[derive(Debug, PartialEq, Eq)]
enum Act {
    Walk { by: isize, drawn: bool },
    Add(RangeInclusive<usize>),
    Go(isize),
}

impl List {
    fn loaded_at(at: usize) -> Self {
        Self {
            at,
            top: at,
            ..Self::default()
        }
    }

    /// The app has so many screens each way, as it says of itself. While it walks, only its answer counts.
    fn stands(&mut self, steps: Steps) -> Vec<Act> {
        match self.app {
            App::Walking => Vec::new(),
            App::Opening | App::Stands(_) => self.walked(steps),
        }
    }

    /// The app has moved as it was handed, and has so many screens each way now.
    fn walked(&mut self, steps: Steps) -> Vec<Act> {
        self.app = App::Stands(steps);
        match self.owed {
            0 => self.follow(),
            _ => self.hands_over(),
        }
    }

    fn hands_over(&mut self) -> Vec<Act> {
        self.app = App::Walking;
        vec![Act::Walk {
            by: std::mem::take(&mut self.owed),
            drawn: std::mem::take(&mut self.drawn),
        }]
    }

    fn pressed(&mut self) -> Vec<Act> {
        self.pressed = true;
        self.follow()
    }

    /// The tab shows entry `to`: the one the page asked for, or where the person went, from there if they went
    /// before the browser had taken the page to it.
    fn popped(&mut self, to: usize, drawn: bool) -> Vec<Act> {
        let asked = self.asked.take();
        let from = asked.unwrap_or(self.at);
        self.at = to;
        self.top = self.top.max(to);
        if asked != Some(to) {
            self.owed += to as isize - from as isize;
            self.drawn = drawn;
            self.pressed = false;
        }
        match (self.app, self.owed) {
            (App::Stands(_), 0) => self.follow(),
            (App::Stands(_), _) => self.hands_over(),
            (App::Opening | App::Walking, _) => Vec::new(),
        }
    }

    /// The browser took no entry `at`, so the one before is the last.
    fn refused(&mut self, at: usize) {
        self.at = at.saturating_sub(1);
        self.top = self.at;
        self.pressed = false;
    }

    /// To the entry with as many behind it as the app has screens to go back, and the ones missing added first.
    fn follow(&mut self) -> Vec<Act> {
        let App::Stands(steps) = self.app else {
            return Vec::new();
        };
        if self.asked.is_some() {
            return Vec::new();
        }
        let most = Steps::IN_A_TAB;
        let back = steps.back.min(most.back);
        let whole = back + steps.forward.min(most.forward);
        let has_gone_elsewhere = back > self.at && whole != self.top;
        let adds = self.pressed && (whole > self.top || has_gone_elsewhere);
        let mut acts = Vec::new();
        if adds {
            acts.push(Act::Add(self.at + 1..=whole));
            self.at = whole;
            self.top = whole;
        }
        let reached = back.min(self.top);
        if reached != self.at {
            acts.push(Act::Go(reached as isize - self.at as isize));
            self.asked = Some(reached);
        }
        acts
    }
}

struct Tab {
    list: List,
    is_loaded_again: bool,
    inbound: Option<Inbound>,
    /// What the app is handed once it hears.
    unsent: Option<Signal>,
}

thread_local! {
    static TAB: RefCell<Option<Tab>> = const { RefCell::new(None) };
}

impl Tab {
    fn acts(&mut self, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Walk { by, drawn } => self.sends(Signal::Walked { by, drawn }),
                Act::Add(entries) => {
                    if let Err((entry, error)) = add(entries) {
                        web_sys::console::error_2(&"the browser took no entry".into(), &error);
                        self.list.refused(entry);
                        return;
                    }
                }
                Act::Go(by) => {
                    if let Err(error) = history().and_then(|list| list.go_with_delta(by as i32)) {
                        web_sys::console::error_2(&"the browser did not go".into(), &error);
                    }
                }
            }
        }
    }

    fn sends(&mut self, signal: Signal) {
        match &self.inbound {
            Some(inbound) => inbound.send(signal),
            None => self.unsent = Some(signal),
        }
    }
}

fn moves(step: impl FnOnce(&mut List) -> Vec<Act>) {
    TAB.with_borrow_mut(|tab| {
        if let Some(tab) = tab {
            let acts = step(&mut tab.list);
            tab.acts(acts);
        }
    });
}

fn history() -> Result<web_sys::History, JsValue> {
    crate::node::page().history()
}

fn add(entries: RangeInclusive<usize>) -> Result<(), (usize, JsValue)> {
    for entry in entries {
        history()
            .and_then(|list| list.push_state(&JsValue::from(entry as u32), ""))
            .map_err(|error| (entry, error))?;
    }
    Ok(())
}

/// The entry `state` names, `None` where it is no entry of this page's.
fn entry_of(state: &JsValue) -> Option<usize> {
    Some(state.as_f64()? as usize)
}

/// Takes what follows `#` out of the tab's address, in the entry the tab stands at.
pub(crate) fn drop_fragment() {
    let dropped = crate::node::page().location().href().and_then(|address| {
        let list = history()?;
        let address = address.split('#').next();
        list.replace_state_with_url(&list.state()?, "", address)
    });
    if let Err(error) = dropped {
        web_sys::console::error_2(&"the address keeps its fragment".into(), &error);
    }
}

/// Reads where the tab stands and follows it from now on: the page's first act, since a person may press Back while
/// the app is on its way.
pub(crate) fn follow() {
    if let Err(error) = followed() {
        web_sys::console::error_2(&"the tab's history is not followed".into(), &error);
    }
}

fn followed() -> Result<(), JsValue> {
    let list = history()?;
    let stood = entry_of(&list.state()?);
    let at = stood.unwrap_or_default();
    if stood.is_none() {
        list.replace_state(&JsValue::from(at as u32), "")?;
    }
    let popped = |event: web_sys::Event| {
        let Some(event) = event.dyn_ref::<web_sys::PopStateEvent>() else {
            return;
        };
        let Some(to) = entry_of(&event.state()) else {
            return;
        };
        let drawn = js_sys::Reflect::get(event, &"hasUAVisualTransition".into());
        let drawn = drawn.is_ok_and(|drawn| drawn.is_truthy());
        moves(|list| list.popped(to, drawn));
    };
    let pressed = |event: web_sys::Event| {
        let key = event.dyn_ref::<web_sys::KeyboardEvent>();
        let is_no_press = key.is_some_and(|key| key.key() == "Escape");
        if !is_no_press {
            moves(List::pressed);
        }
    };
    let page = crate::node::page();
    let popped = Closure::<dyn Fn(web_sys::Event)>::new(popped);
    page.add_event_listener_with_callback("popstate", popped.as_ref().unchecked_ref())?;
    popped.forget();
    let pressed = Closure::<dyn Fn(web_sys::Event)>::new(pressed);
    for press in ["pointerup", "keydown"] {
        let heard = pressed.as_ref().unchecked_ref();
        page.add_event_listener_with_callback_and_bool(press, heard, true)?;
    }
    pressed.forget();
    TAB.set(Some(Tab {
        list: List::loaded_at(at),
        is_loaded_again: stood.is_some(),
        inbound: None,
        unsent: None,
    }));
    Ok(())
}

/// The app hears where the person goes from now on.
pub(crate) fn hear(inbound: Inbound) {
    TAB.with_borrow_mut(|tab| {
        if let Some(tab) = tab {
            if let Some(signal) = tab.unsent.take() {
                inbound.send(signal);
            }
            tab.inbound = Some(inbound);
        }
    });
}

/// The list as the app reads and tells it.
pub(crate) struct TabList;

impl TabHistory for TabList {
    fn stands(&self, steps: Steps) {
        moves(|list| list.stands(steps));
    }

    fn walked(&self, steps: Steps) {
        moves(|list| list.walked(steps));
    }

    fn is_loaded_again(&self) -> bool {
        TAB.with_borrow(|tab| tab.as_ref().is_some_and(|tab| tab.is_loaded_again))
    }
}

#[cfg(test)]
mod tests;
