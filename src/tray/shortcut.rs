//! The shortcut that calls up Spotlight from anywhere in the headless layout, the one the person
//! set (`Prefs::launcher_shortcut`): a key grab on macOS and X11, the GlobalShortcuts portal on
//! Wayland, held only while that layout is picked; a press goes out as the tray's own pick.

use super::Pick;
use futures::channel::mpsc::UnboundedSender;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

pub(super) fn parse(chord: &str) -> Result<HotKey, String> {
    chord.parse::<HotKey>().map_err(|error| error.to_string())
}

pub(super) enum Shortcut {
    Grab(Grab),
    #[cfg(target_os = "linux")]
    Portal(Portal),
}

impl Shortcut {
    pub(super) fn new(send: UnboundedSender<String>) -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            return Ok(Self::portal(send));
        }
        Grab::new(send).map(Self::Grab)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn portal(send: UnboundedSender<String>) -> Self {
        Self::Portal(Portal {
            send,
            chord: None,
            stop: None,
        })
    }

    pub(super) fn hold(&mut self, chord: Option<&str>) -> Result<(), String> {
        match self {
            Self::Grab(grab) => grab.hold(chord),
            #[cfg(target_os = "linux")]
            Self::Portal(portal) => portal.hold(chord),
        }
    }
}

pub(super) struct Grab {
    manager: GlobalHotKeyManager,
    chord: Option<String>,
    registered: Option<HotKey>,
}

impl Grab {
    fn new(send: UnboundedSender<String>) -> Result<Self, String> {
        let manager = GlobalHotKeyManager::new().map_err(|error| error.to_string())?;
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state == HotKeyState::Pressed {
                let _ = send.unbounded_send(Pick::Spotlight.id());
            }
        }));
        Ok(Self {
            manager,
            chord: None,
            registered: None,
        })
    }

    fn hold(&mut self, chord: Option<&str>) -> Result<(), String> {
        if self.chord.as_deref() == chord {
            return Ok(());
        }
        self.chord = chord.map(str::to_owned);
        if let Some(hotkey) = self.registered.take() {
            self.manager
                .unregister(hotkey)
                .map_err(|error| error.to_string())?;
        }
        let Some(chord) = chord else {
            return Ok(());
        };
        let hotkey = parse(chord)?;
        self.manager
            .register(hotkey)
            .map_err(|error| error.to_string())?;
        self.registered = Some(hotkey);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Portal {
    send: UnboundedSender<String>,
    chord: Option<String>,
    stop: Option<futures::channel::oneshot::Sender<()>>,
}

#[cfg(target_os = "linux")]
impl Portal {
    fn hold(&mut self, chord: Option<&str>) -> Result<(), String> {
        if self.chord.as_deref() == chord {
            return Ok(());
        }
        self.chord = chord.map(str::to_owned);
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let Some(chord) = chord else {
            return Ok(());
        };
        parse(chord)?;
        let trigger = trigger(chord);
        let (stop, stopped) = futures::channel::oneshot::channel();
        let send = self.send.clone();
        std::thread::Builder::new()
            .name("launcher-shortcut".into())
            .spawn(move || {
                if let Err(error) = futures::executor::block_on(bind(send, trigger, stopped)) {
                    tracing::warn!(target:"ducktape::app",reason="shortcut_portal_failed",%error,"the Spotlight shortcut was not bound");
                }
            })
            .map_err(|error| error.to_string())?;
        self.stop = Some(stop);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn trigger(chord: &str) -> String {
    let mut parts: Vec<&str> = chord.split('+').map(str::trim).collect();
    let key = parts.pop().unwrap_or_default();
    let key = key
        .strip_prefix("Key")
        .or_else(|| key.strip_prefix("Digit"))
        .unwrap_or(key);
    let lower = key.to_ascii_lowercase();
    let key = match lower.as_str() {
        "enter" => "Return",
        "backspace" => "BackSpace",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "arrowup" | "up" => "Up",
        "arrowdown" | "down" => "Down",
        "arrowleft" | "left" => "Left",
        "arrowright" | "right" => "Right",
        "backquote" => "grave",
        "quote" => "apostrophe",
        "space" | "comma" | "period" | "slash" | "semicolon" | "minus" | "equal" | "backslash"
        | "bracketleft" | "bracketright" => &lower,
        letter if letter.chars().count() == 1 => letter,
        _ => key,
    }
    .to_owned();
    let modifiers = parts
        .iter()
        .map(|part| match part.to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" => "CTRL".to_owned(),
            "ALT" | "OPTION" => "ALT".to_owned(),
            "SUPER" | "META" | "CMD" | "COMMAND" => "LOGO".to_owned(),
            other => other.to_owned(),
        });
    modifiers.chain([key]).collect::<Vec<_>>().join("+")
}

#[cfg(target_os = "linux")]
async fn bind(
    send: UnboundedSender<String>,
    trigger: String,
    stopped: futures::channel::oneshot::Receiver<()>,
) -> Result<(), ashpd::Error> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    use futures::StreamExt as _;
    let id = Pick::Spotlight.id();
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let shortcut = NewShortcut::new(
        id.clone(),
        crate::os::tongue().says("Open the Ducktape launcher", "Ducktape 런처 열기"),
    )
    .preferred_trigger(trigger.as_str());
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

#[cfg(test)]
mod tests {
    #[test]
    fn a_typed_key_parses_and_the_portal_is_asked_for_the_same_key() {
        for chord in ["Super+Space", "Ctrl+Alt+K", "Alt+Space", "ctrl+shift+KeyK"] {
            assert!(super::parse(chord).is_ok(), "{chord} was refused");
        }
        for chord in ["Ctrl+Alt", "Hyper+Q", ""] {
            assert!(super::parse(chord).is_err(), "{chord} was taken");
        }
        #[cfg(target_os = "linux")]
        {
            assert_eq!(super::trigger("Super+Space"), "LOGO+space");
            assert_eq!(super::trigger("ctrl+alt+K"), "CTRL+ALT+k");
            assert_eq!(super::trigger("Ctrl+Shift+KeyK"), "CTRL+SHIFT+k");
            assert_eq!(super::trigger("Alt+Comma"), "ALT+comma");
            assert_eq!(super::trigger("Ctrl+Alt+ArrowUp"), "CTRL+ALT+Up");
        }
    }
}
