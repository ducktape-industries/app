//! Device sync's host half: which prefs follow the person to their paired devices, this device's
//! sync keys in the OS store, its kept sync state in prefs.json, and the relay reached over HTTPS.

use std::sync::OnceLock;

use device_sync::{Asking, Card, DeviceKeys, State, relay};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::prefs::{edit_prefs, read_prefs};
use crate::contract::KeyRefusal;

pub const FOLLOWING: &[&str] = &[
    "appearance",
    "look",
    "text_size",
    "motion",
    "desktop_notifications",
    "notify_in_front",
    "notify_views",
    "notify_paused_until",
    "quickchat_agent",
];

pub const DEFAULT_RELAY: &str = "https://sync.ducktape.industries";

const KEYS_SECRET: &str = "ducktape.device-sync";
const KEPT_PREF: &str = "device_sync";

/// What this device keeps of its sync between runs: the relay its inbox is on, the name its
/// card shows, its state, and the code it shows while it asks to join.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub relay: String,
    pub name: String,
    pub state: State,
    #[serde(default)]
    pub asking: Option<Asking>,
}

/// A message taken from this device's inbox, by the id that acknowledges it.
#[derive(Clone, Debug, PartialEq)]
pub struct Taken {
    pub id: String,
    pub sealed: Vec<u8>,
}

/// Why a call to a relay did not land.
#[derive(Clone, Debug, PartialEq)]
pub enum Unreached {
    /// No connection: the network or the relay is not there.
    Network(String),
    /// The connection was made, then cut before the answer came whole.
    Cut(String),
    /// The relay answered with this status.
    Refused(u16),
    /// The relay answered a take without the id that acknowledges it.
    NoMessageId,
}

/// The relay as the device sync calls it: over HTTPS on a device, scripted in a test.
pub trait Relay {
    fn put(&self, to: Card, sealed: Vec<u8>) -> BoxFuture<'static, Result<(), Unreached>>;
    fn take(
        &self,
        relay: String,
        authorization: String,
        acknowledged: Option<String>,
    ) -> BoxFuture<'static, Result<Taken, Unreached>>;
}

/// The relay over HTTPS.
pub struct Https;

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

fn unreached(error: reqwest::Error) -> Unreached {
    match error.is_connect() || error.is_builder() {
        true => Unreached::Network(error.to_string()),
        false => Unreached::Cut(error.to_string()),
    }
}

impl Relay for Https {
    fn put(&self, to: Card, sealed: Vec<u8>) -> BoxFuture<'static, Result<(), Unreached>> {
        async move {
            let answer = client()
                .post(relay::put_url(&to))
                .body(sealed)
                .send()
                .await
                .map_err(unreached)?;
            let status = answer.status();
            if !status.is_success() {
                return Err(Unreached::Refused(status.as_u16()));
            }
            Ok(())
        }
        .boxed()
    }

    fn take(
        &self,
        relay_root: String,
        authorization: String,
        acknowledged: Option<String>,
    ) -> BoxFuture<'static, Result<Taken, Unreached>> {
        async move {
            let answer = client()
                .get(relay::take_url(&relay_root, acknowledged.as_deref()))
                .header(reqwest::header::AUTHORIZATION, authorization)
                .send()
                .await
                .map_err(unreached)?;
            let status = answer.status();
            if !status.is_success() {
                return Err(Unreached::Refused(status.as_u16()));
            }
            let id = answer
                .headers()
                .get(relay::MESSAGE_HEADER)
                .and_then(|id| id.to_str().ok());
            let id = id.map(str::to_string).ok_or(Unreached::NoMessageId)?;
            let sealed = answer.bytes().await.map_err(unreached)?.to_vec();
            Ok(Taken { id, sealed })
        }
        .boxed()
    }
}

type Moved = (
    async_channel::Sender<(String, Value)>,
    async_channel::Receiver<(String, Value)>,
);

#[cfg(not(any(test, feature = "test-support")))]
fn moved_channel() -> Moved {
    static MOVED: OnceLock<Moved> = OnceLock::new();
    MOVED.get_or_init(async_channel::unbounded).clone()
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static MOVED: Moved = async_channel::unbounded();
}

#[cfg(any(test, feature = "test-support"))]
fn moved_channel() -> Moved {
    MOVED.with(Clone::clone)
}

pub fn moved_settings() -> async_channel::Receiver<(String, Value)> {
    moved_channel().1
}

pub(super) fn note_moved(before: &Value, after: &Value) {
    for key in FOLLOWING {
        let moved = before[*key] != after[*key];
        if moved {
            let _ = moved_channel()
                .0
                .try_send((key.to_string(), after[*key].clone()));
        }
    }
}

pub fn following_values() -> Vec<(String, Value)> {
    let prefs = read_prefs().unwrap_or_default();
    FOLLOWING
        .iter()
        .map(|key| (key.to_string(), prefs[*key].clone()))
        .collect()
}

pub fn write_following(settings: &[(String, Value)]) -> bool {
    edit_prefs(|prefs| {
        for (key, value) in settings {
            let is_following = FOLLOWING.contains(&key.as_str());
            if is_following {
                prefs[key.as_str()] = value.clone();
            }
        }
    })
}

pub fn load_kept() -> Option<Kept> {
    let prefs = read_prefs().ok()?;
    serde_json::from_value(prefs[KEPT_PREF].clone()).ok()
}

pub fn save_kept(kept: &Kept) -> bool {
    let Ok(kept) = serde_json::to_value(kept) else {
        return false;
    };
    edit_prefs(|prefs| prefs[KEPT_PREF] = kept)
}

fn keys_in_store() -> Result<DeviceKeys, KeyRefusal> {
    let Some(secrets) = crate::contract::os().secrets() else {
        return Err(KeyRefusal::NoStore(
            "This device has no store for its sync keys.".to_string(),
        ));
    };
    if let Some(bytes) = secrets.get(KEYS_SECRET)? {
        return DeviceKeys::from_kept_bytes(&bytes)
            .ok_or_else(|| KeyRefusal::Broken("This device's sync keys do not read.".to_string()));
    }
    let keys = DeviceKeys::generate();
    secrets.set(KEYS_SECRET, Some(&keys.to_kept_bytes()))?;
    Ok(keys)
}

pub async fn device_keys() -> Result<DeviceKeys, KeyRefusal> {
    let kept = rt::task::blocking(keys_in_store).await;
    kept.unwrap_or_else(|_| {
        Err(KeyRefusal::Broken(
            "The sync keys' read was lost.".to_string(),
        ))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_following_setting_that_moved_is_noted() {
        let receiver = moved_settings();
        while receiver.try_recv().is_ok() {}
        let before = json!({"appearance": "dark", "layout": "rail", "motion": true});
        let after = json!({"appearance": "light", "layout": "tabs", "motion": true});
        note_moved(&before, &after);
        assert_eq!(
            receiver.try_recv(),
            Ok(("appearance".to_string(), json!("light")))
        );
        assert!(receiver.try_recv().is_err());
    }
}
