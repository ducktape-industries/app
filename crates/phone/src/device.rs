//! This phone as its registrar's device (`push::Device`): the tokens its OS gave the app, kept so a launch
//! before the OS hands them over stays enrolled, whether the person lets its notices show, and the store
//! the OS's push handlers read too.
use std::collections::BTreeMap;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
use std::sync::Arc;

#[cfg(any(target_os = "ios", target_os = "android"))]
use ducktape_host::locale::Phrase;
use push::{Address, Allowed, Device, Kept, Kind, RelayAt, Woken};

const PREF: &str = "push_tokens";

type Tokens = BTreeMap<String, String>;

pub(crate) struct Handset;

impl Device for Handset {
    fn kind(&self) -> Kind {
        Kind::Phone
    }

    fn address(&self, _: RelayAt) -> rt::Fut<'static, Option<Address>> {
        let address = address_of(&held(), crate::os::push_environment());
        Box::pin(std::future::ready(address))
    }

    fn allowed(&self) -> Allowed {
        crate::os::alerts()
    }

    fn moved(&self) -> async_channel::Receiver<()> {
        crate::os::push_tokens_moved()
    }

    fn items(&self) -> Kept {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return items();
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        return Arc::new(push::Secrets);
    }

    fn reads_unwoken(&self) -> bool {
        cfg!(target_os = "ios")
    }

    #[cfg(target_os = "ios")]
    fn cards(&self) -> Option<&dyn push::Cards> {
        Some(crate::os::ios::cards::kept()?)
    }

    fn show(&self, woken: Woken) {
        crate::os::show(&woken);
    }

    fn allow(&self) -> Option<Box<dyn Fn()>> {
        Some(Box::new(crate::os::allow_notices))
    }
}

/// What a push is opened with, where the OS's own handler reads it.
#[cfg(any(target_os = "ios", target_os = "android"))]
pub(crate) fn items() -> Kept {
    static ITEMS: std::sync::LazyLock<Kept> =
        std::sync::LazyLock::new(|| std::sync::Arc::new(wake::OneByOne::new(KeyStore)));
    ITEMS.clone()
}

#[cfg(any(target_os = "ios", target_os = "android"))]
struct KeyStore;

#[cfg(any(target_os = "ios", target_os = "android"))]
impl wake::Store for KeyStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
        crate::key::wake_item(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
        crate::key::keep_wake_item(name, value)
    }
}

/// The tokens this run was handed over those kept from the last one, and kept in their place.
fn held() -> Tokens {
    let prefs = ducktape_host::backend::read_prefs().unwrap_or_default();
    let kept: Tokens = serde_json::from_value(prefs[PREF].clone()).unwrap_or_default();
    let handed = crate::os::push_tokens();
    let mut held = kept.clone();
    held.extend(handed.clone());
    if held != kept {
        ducktape_host::backend::edit_prefs(move |prefs| {
            let mut tokens: Tokens =
                serde_json::from_value(prefs[PREF].clone()).unwrap_or_default();
            tokens.extend(handed.clone());
            prefs[PREF] = serde_json::json!(tokens);
        });
    }
    held
}

fn address_of(tokens: &Tokens, environment: &str) -> Option<Address> {
    let token = |kind: &str| tokens.get(kind).filter(|token| !token.is_empty()).cloned();
    if let Some(alerts) = token("apns") {
        return Some(Address::Apple {
            token: alerts,
            sandbox: environment == "sandbox",
            voip: token("voip"),
        });
    }
    token("fcm").map(|token| Address::Android { token })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(pairs: &[(&str, &str)]) -> Tokens {
        pairs
            .iter()
            .map(|(kind, token)| ((*kind).to_owned(), (*token).to_owned()))
            .collect()
    }

    fn apple(token: &str, sandbox: bool, voip: Option<&str>) -> Option<Address> {
        Some(Address::Apple {
            token: token.into(),
            sandbox,
            voip: voip.map(str::to_owned),
        })
    }

    #[test]
    fn the_alert_token_is_the_address_and_carries_its_call_token() {
        let have = tokens(&[("voip", "v1"), ("apns", "a1"), ("fcm", "f1")]);
        assert_eq!(
            address_of(&have, "production"),
            apple("a1", false, Some("v1"))
        );
        assert_eq!(address_of(&have, "sandbox"), apple("a1", true, Some("v1")));
        let alone = tokens(&[("apns", "a1"), ("voip", "")]);
        assert_eq!(address_of(&alone, "production"), apple("a1", false, None));
        let android = tokens(&[("apns", ""), ("voip", "v1"), ("fcm", "f1")]);
        let address = Address::Android { token: "f1".into() };
        assert_eq!(address_of(&android, "production"), Some(address));
        assert_eq!(address_of(&tokens(&[("voip", "v1")]), "production"), None);
    }

    #[test]
    fn a_launch_before_the_os_hands_its_tokens_over_has_the_last_ones() {
        ducktape_host::backend::edit_prefs(|prefs| {
            prefs[PREF] = serde_json::json!({ "apns": "a1", "voip": "v1" })
        });
        assert_eq!(held(), tokens(&[("apns", "a1"), ("voip", "v1")]));
        crate::os::push_token("apns", "a2".into());
        crate::os::push_token("voip", String::new());
        let moved = tokens(&[("apns", "a2"), ("voip", "")]);
        assert_eq!(held(), moved);
        let kept = ducktape_host::backend::read_prefs().unwrap_or_default();
        assert_eq!(kept[PREF], serde_json::json!(moved));
        assert_eq!(address_of(&moved, "production"), apple("a2", false, None));
    }
}
