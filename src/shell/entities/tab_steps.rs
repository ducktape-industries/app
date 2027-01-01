//! The desk in a browser's tab, whose own Back and Forward walk the screens here (`contract::TabHistory`): how many
//! there are each way in the console, told each time that changes, and the steps the person takes in the tab's list.
//! A step back closes what covers the window, a network's page in Settings before Settings; else it is ← of the
//! launcher's step (`WayBack`), or the desk's visit before. A step forward is the desk's visit ahead.

use super::consoles::signed_in;
use super::{Derived, Reads, Screen, WayBack, WindowEntities, Windows};
use ducktape_host::contract::os;
use ducktape_host::history::Steps;
use ducktape_host::session::read_once;
use gpui_kit::{App, AppContext as _, Entity};

pub(crate) fn tell(windows: &Entity<Windows>, cx: &mut App) {
    let Some(tab) = os().tab_history() else {
        return;
    };
    let read = windows.clone();
    let steps = cx.new(|cx| Derived::new(move |reads| steps(&read, reads), cx));
    let told = steps.clone();
    let stands = move |cx: &App| {
        if let Some(steps) = *told.read(cx).get() {
            tab.stands(steps);
        }
    };
    stands(cx);
    cx.observe(&steps, move |_, cx| stands(cx)).detach();
}

pub(crate) fn walk(windows: &Entity<Windows>, by: isize, cx: &mut App) {
    for _ in 0..by.unsigned_abs() {
        match by < 0 {
            true => back(windows, cx),
            false => forward(windows, cx),
        }
    }
    if let Some(tab) = os().tab_history() {
        let steps = read_once(|reads| steps(windows, reads), cx);
        tab.walked(steps.unwrap_or_default());
    }
}

/// `None` while the app finds out which screen it opens on.
fn steps(windows: &Entity<Windows>, reads: &Reads) -> Option<Steps> {
    let windows = reads.read(windows);
    let own = windows.own(windows.console()?)?;
    let screen = *reads.read(&own.net.screen).get();
    let connecting = reads.read(&own.net.session).get().connecting;
    let under = match screen {
        Screen::Desk => reads.read(&own.desk).steps(),
        _ => Steps {
            back: WayBack::from(&own.net, reads).map_or(0, WayBack::steps),
            forward: 0,
        },
    };
    let is_found = match screen {
        Screen::Desk => windows.has_taken_up(),
        _ => screen.stands(connecting),
    };
    let steps = match reads.read(&own.overlays).steps_back() {
        0 => under,
        over => Steps {
            back: under.back + over,
            forward: 0,
        },
    };
    is_found.then_some(steps)
}

fn console(windows: &Entity<Windows>, cx: &App) -> Option<WindowEntities> {
    let windows = windows.read(cx);
    windows.own(windows.console()?).cloned()
}

fn back(windows: &Entity<Windows>, cx: &mut App) {
    let Some(own) = console(windows, cx) else {
        return;
    };
    let was_covered = own
        .overlays
        .update(cx, |overlays, cx| overlays.step_back(cx));
    if was_covered {
        return;
    }
    match read_once(|reads| WayBack::from(&own.net, reads), cx) {
        Some(way) => way.take(&own.net, cx),
        None if signed_in(&own.net, cx) => {
            (own.desk).update(cx, |desk, cx| desk.back_in_window(cx))
        }
        None => {}
    }
}

fn forward(windows: &Entity<Windows>, cx: &mut App) {
    let Some(own) = console(windows, cx) else {
        return;
    };
    let is_covered = own.overlays.read(cx).steps_back() > 0;
    if signed_in(&own.net, cx) && !is_covered {
        own.desk.update(cx, |desk, cx| desk.forward_in_window(cx));
    }
}

#[cfg(test)]
mod tests;
