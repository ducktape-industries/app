//! A launch that finds another copy holding the profile and can't hand over to it: one small
//! window that says so, with Quit, while the profile's lock is waited on. Once it frees, the
//! launch goes on, and this window goes as the app's own stands; a wait that failed says what to
//! do there instead.

use super::ink::{self, Ink, Kind};
use crate::profile::{Busy, Profile};
use ducktape_host::locale::Tongue;
use ducktape_host::session::TextSize;
use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use gpui_kit::component::Root;
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, Render, Result, Task, Window, WindowHandle,
};

pub(super) fn wait(busy: Busy, cx: &mut App, then: impl FnOnce(Profile, &mut App) + 'static) {
    let activation = busy.activation().map(str::to_owned);
    let (freed, free) = oneshot::channel();
    let waiting = std::thread::Builder::new()
        .name("profile-wait".into())
        .spawn(move || drop(freed.send(busy.wait().map_err(|error| error.to_string()))));
    let waited = async move {
        waiting.map_err(|error| error.to_string())?;
        free.await.map_err(|ended| ended.to_string())?
    };
    showing(activation, waited, then, cx);
}

fn showing(
    activation: Option<String>,
    waited: impl Future<Output = Result<Profile, String>> + 'static,
    then: impl FnOnce(Profile, &mut App) + 'static,
    cx: &mut App,
) {
    let busy = cx.new(|_| BusyView { waits: true });
    let opening = open(busy.clone(), cx);
    cx.spawn(async move |cx| {
        let window = match opening.await {
            Ok(window) => Some(window),
            Err(error) => {
                tracing::error!(target: "ducktape::app", reason = "busy_window_failed", %error, "waiting for the profile with no window");
                None
            }
        };
        if cfg!(target_os = "macos") {
            cx.update(|cx| cx.activate(true));
        }
        if let Some(window) = window {
            let told = window.update(cx, |_, window, _| {
                super::windows::activate(window, activation.as_deref())
            });
            if let Ok(Err(error)) = told {
                tracing::warn!(target: "ducktape::app", reason = "activate_failed", %error, "the busy window was not brought to the front");
            }
        }
        let profile = match waited.await {
            Ok(profile) => profile,
            Err(error) => {
                tracing::error!(target: "ducktape::app", reason = "profile_wait_failed", %error, "the profile's lock was not waited on");
                cx.update(|cx| match window {
                    Some(_) => busy.update(cx, |busy, cx| {
                        busy.waits = false;
                        cx.notify();
                    }),
                    None => cx.quit(),
                });
                return;
            }
        };
        let (stood, mut stands) = mpsc::unbounded();
        let heard = cx.update(|cx| {
            let heard = cx.observe_new(move |_: &mut Root, _, _| drop(stood.unbounded_send(())));
            then(profile, cx);
            heard
        });
        stands.next().await;
        drop(heard);
        if let Some(window) = window {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    })
    .detach();
}

fn open(busy: Entity<BusyView>, cx: &mut App) -> Task<Result<WindowHandle<Root>>> {
    use gpui_kit::{Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
    let chosen = ducktape_host::backend::load_text_size().and_then(TextSize::step_at);
    let size_of_text = chosen.unwrap_or_else(|| TextSize::of_scale(cx.text_scale_factor()));
    let zoom = size_of_text.scale();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(440. * zoom), px(220. * zoom)),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some("Ducktape".into()),
            ..Default::default()
        }),
        is_resizable: false,
        app_id: Some("dev.ducktape.app".into()),
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        window.on_window_should_close(cx, |_, cx| {
            cx.quit();
            true
        });
        if let Err(error) = super::windows::set_resizable(window, false, None) {
            tracing::warn!(target: "ducktape::app", reason = "set_resizable_failed", %error, "the busy window's size was not fixed");
        }
        window.set_zoom(zoom, cx);
        cx.new(|cx| Root::new(busy, window, cx))
    })
}

struct BusyView {
    /// This launch goes on once the other copy quits.
    waits: bool,
}

impl Render for BusyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Tongue::of(cx);
        use gpui_kit::*;
        let dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let ink = Ink::of(ducktape_host::theme::chosen(cx), dark);
        let said = match self.waits {
            true => t.says(
                "Quit that one and this one opens by itself.",
                "그쪽을 종료하면 이쪽이 저절로 열립니다.",
            ),
            false => t.says(
                "Quit both, then open Ducktape again.",
                "둘 다 종료한 뒤 Ducktape를 다시 열어 주세요.",
            ),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(24.))
            .bg(ink.bg)
            .text_color(ink.ink)
            .child(ink::sans(500, 17.).child(ink::words(
                "busy/why",
                t.says(
                    "Another Ducktape is using this profile",
                    "다른 Ducktape가 이 프로필을 쓰고 있습니다",
                ),
            )))
            .child(
                ink::sans(400, 13.)
                    .text_color(ink.muted)
                    .child(ink::words("busy/next", said)),
            )
            .child(div().flex_1())
            .child(div().flex().justify_end().child(ink::button(
                "busy/quit",
                t.says("Quit", "종료"),
                Kind::Primary,
                |cx: &mut App| cx.quit(),
                false,
                &ink,
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Claim, Launch, claim_at};
    use gpui_kit::TestAppContext;
    use std::cell::Cell;
    use std::rc::Rc;

    #[gpui_kit::test]
    fn a_busy_launch_shows_quit_and_goes_on_once_the_profile_frees(cx: &mut TestAppContext) {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let holder = std::fs::File::create(config.path().join("lock")).unwrap();
        holder.try_lock().unwrap();
        let launch = Launch {
            args: Vec::new(),
            activation: Some("busy-1_TIME7".into()),
            notice: None,
        };
        let Claim::Busy(busy) = claim_at(config.path(), sockets.path(), &launch).unwrap() else {
            panic!("nothing took the second launch");
        };
        cx.update(gpui_kit::init);
        let (freed, free) = oneshot::channel();
        let waited = async move { Ok(free.await.expect("the test frees it")) };
        let went_on = Rc::new(Cell::new(false));
        let going = went_on.clone();
        cx.update(|cx| {
            let then = move |_: Profile, cx: &mut App| {
                going.set(true);
                let busy = cx.new(|_| BusyView { waits: true });
                let opening = open(busy, cx);
                cx.spawn(async move |_| opening.await.unwrap()).detach();
            };
            let activation = busy.activation().map(str::to_owned);
            showing(activation, waited, then, cx)
        });
        cx.run_until_parked();
        let window = cx.update(|cx| cx.windows()[0]);
        let nodes = cx
            .update_window(window, |_, window, cx| {
                ducktape_host::ax::natives::serve(cx);
                ducktape_host::render::draw_frame(window, cx);
                window.simulate_next_frame(cx);
                ducktape_host::render::draw_frame(window, cx);
                crate::shell::layers::tests::natives("shell", window, cx)
            })
            .unwrap();
        let quit = nodes
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["role"] == "Button" && node["name"] == "Quit");
        assert!(quit, "no Quit button in {nodes}");
        assert!(!went_on.get(), "it went on while the profile was held");
        let activated = super::super::windows::ACTIVATED.with_borrow(|told| told.clone());
        assert_eq!(
            activated.last().map(|(_, told)| told.as_deref()),
            Some(Some("busy-1_TIME7")),
            "the busy window did not end its launch's startup"
        );
        let waiting = std::thread::spawn(move || busy.wait().unwrap());
        drop(holder);
        let profile = waiting.join().unwrap();
        assert!(freed.send(profile).is_ok());
        cx.run_until_parked();
        assert!(went_on.get(), "the launch did not go on");
        let left = cx.update(|cx| cx.windows());
        assert_eq!(
            left.len(),
            1,
            "the busy window stayed, or went before the app's"
        );
        assert_ne!(left[0], window, "the busy window stayed");
    }

    #[gpui_kit::test]
    fn a_launch_that_cannot_wait_for_the_profile_says_what_to_do(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let waited = std::future::ready(Err("no locks here".to_owned()));
        cx.update(|cx| {
            let then = |_: Profile, _: &mut App| panic!("it went on without the profile");
            showing(None, waited, then, cx)
        });
        cx.run_until_parked();
        let window = cx.update(|cx| cx.windows()[0]);
        let nodes = cx
            .update_window(window, |_, window, cx| {
                ducktape_host::ax::natives::serve(cx);
                ducktape_host::render::draw_frame(window, cx);
                window.simulate_next_frame(cx);
                ducktape_host::render::draw_frame(window, cx);
                crate::shell::layers::tests::natives("shell", window, cx)
            })
            .unwrap();
        let nodes = nodes.to_string();
        assert!(nodes.contains("Quit both"), "{nodes}");
        assert!(!nodes.contains("no locks here"), "the log's words: {nodes}");
    }
}
