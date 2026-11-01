//! The shortcut that calls up Spotlight from anywhere in the headless layout: ⌥Space on macOS,
//! Super+Space on Linux (a key grab on X11, the GlobalShortcuts portal on Wayland), held only
//! while that layout is picked; a press goes out as the tray's own pick.

use super::Pick;
use futures::channel::mpsc::UnboundedSender;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

#[cfg(target_os = "macos")]
const HELD: Modifiers = Modifiers::ALT;
#[cfg(not(target_os = "macos"))]
const HELD: Modifiers = Modifiers::META;

pub(super) enum Shortcut {
    Grab(Grab),
    #[cfg(target_os = "linux")]
    Portal(Portal),
}

impl Shortcut {
    pub(super) fn new(send: UnboundedSender<String>) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return Ok(Self::Portal(Portal { send, stop: None }));
        }
        Grab::new(send).map(Self::Grab)
    }

    pub(super) fn hold(&mut self, held: bool) -> Result<(), String> {
        match self {
            Self::Grab(grab) => grab.hold(held),
            #[cfg(target_os = "linux")]
            Self::Portal(portal) => portal.hold(held),
        }
    }
}

pub(super) struct Grab {
    manager: GlobalHotKeyManager,
    hotkey: HotKey,
    held: bool,
}

impl Grab {
    fn new(send: UnboundedSender<String>) -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|error| error.to_string())?;
        let hotkey = HotKey::new(Some(HELD), Code::Space);
        let id = hotkey.id();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            let pressed = event.id == id && event.state == HotKeyState::Pressed;
            if pressed {
                let _ = send.unbounded_send(Pick::Spotlight.id());
            }
        }));
        Ok(Self {
            manager,
            hotkey,
            held: false,
        })
    }

    fn hold(&mut self, held: bool) -> Result<(), String> {
        if held == self.held {
            return Ok(());
        }
        let done = match held {
            true => self.manager.register(self.hotkey),
            false => self.manager.unregister(self.hotkey),
        };
        done.map_err(|error| error.to_string())?;
        self.held = held;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Portal {
    send: UnboundedSender<String>,
    stop: Option<futures::channel::oneshot::Sender<()>>,
}

#[cfg(target_os = "linux")]
impl Portal {
    fn hold(&mut self, held: bool) -> Result<(), String> {
        if !held {
            if let Some(stop) = self.stop.take() {
                let _ = stop.send(());
            }
            return Ok(());
        }
        if self.stop.is_some() {
            return Ok(());
        }
        let (stop, stopped) = futures::channel::oneshot::channel();
        let send = self.send.clone();
        std::thread::Builder::new()
            .name("launcher-shortcut".into())
            .spawn(move || {
                if let Err(error) = futures::executor::block_on(bind(send, stopped)) {
                    tracing::warn!(target:"ducktape::app",reason="shortcut_portal_failed",%error,"the Spotlight shortcut was not bound");
                }
            })
            .map_err(|error| error.to_string())?;
        self.stop = Some(stop);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
async fn bind(
    send: UnboundedSender<String>,
    stopped: futures::channel::oneshot::Receiver<()>,
) -> Result<(), ashpd::Error> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures::StreamExt as _;
    let id = Pick::Spotlight.id();
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let shortcut =
        NewShortcut::new(id.clone(), "Open the Ducktape launcher").preferred_trigger("LOGO+space");
    portal
        .bind_shortcuts(&session, &[shortcut], None, Default::default())
        .await?
        .response()?;
    let pressed = portal.receive_activated().await?.for_each(move |event| {
        if event.shortcut_id() == id {
            let _ = send.unbounded_send(id.clone());
        }
        futures::future::ready(())
    });
    futures::future::select(std::pin::pin!(pressed), stopped).await;
    session.close().await
}
