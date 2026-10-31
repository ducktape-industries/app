//! Web Push (RFC 8030) to a browser's subscription on a browser's push service: each message sealed to
//! the subscription's keys (`ducktape-web-push`, RFC 8291), each request signed with the server's VAPID
//! key (RFC 8292), whose public half the page subscribes with.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use ring::signature::{self, EcdsaKeyPair, KeyPair as _};

use crate::push::Request;

pub use ducktape_web_push::OVERHEAD;

/// `[web_push]` in pushd.toml: the server's VAPID key, kept out of any repo, and who runs it.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct WebPushConfig {
    /// The VAPID private key (PKCS#8 PEM, P-256).
    pub key_file: PathBuf,
    /// Who a push service reaches about this server's pushes: a `mailto:` or `https:` URL.
    pub subject: String,
}

/// A browser's push subscription as its page registered it (`PushSubscription.toJSON()`),
/// checked: an `https` endpoint on a named host, and its P-256 key and auth secret.
#[derive(Debug)]
pub struct Subscription {
    pub endpoint: String,
    public: Vec<u8>,
    auth: Vec<u8>,
}

impl Subscription {
    pub fn parse(token: &str) -> Result<Self, String> {
        #[derive(serde::Deserialize)]
        struct Said {
            endpoint: String,
            keys: Keys,
        }
        #[derive(serde::Deserialize)]
        struct Keys {
            p256dh: String,
            auth: String,
        }
        let said: Said = serde_json::from_str(token)
            .map_err(|error| format!("not a push subscription: {error}"))?;
        let https = said.endpoint.starts_with("https://");
        if !(https & a_push_service(host(&said.endpoint))) {
            return Err("a push subscription's endpoint is a browser push service's".into());
        }
        let url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let public = url
            .decode(said.keys.p256dh.trim_end_matches('='))
            .map_err(|_| "a subscription's p256dh is base64url")?;
        let auth = url
            .decode(said.keys.auth.trim_end_matches('='))
            .map_err(|_| "a subscription's auth is base64url")?;
        if public.first() != Some(&4) {
            return Err("a subscription's p256dh is an uncompressed P-256 point".into());
        }
        if public.len() != 65 {
            return Err("a subscription's p256dh is an uncompressed P-256 point".into());
        }
        if auth.len() != 16 {
            return Err("a subscription's auth secret is 16 bytes".into());
        }
        Ok(Self {
            endpoint: said.endpoint,
            public,
            auth,
        })
    }

    fn audience(&self) -> String {
        format!("https://{}", host(&self.endpoint))
    }
}

const PUSH_SERVICES: [&str; 4] = [
    "fcm.googleapis.com",
    "updates.push.services.mozilla.com",
    "web.push.apple.com",
    ".notify.windows.com",
];

fn a_push_service(host: &str) -> bool {
    let plain = host
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() | byte.is_ascii_digit() | b".-".contains(&byte));
    let known = PUSH_SERVICES
        .iter()
        .any(|service| match service.starts_with('.') {
            true => host.ends_with(service),
            false => host == *service,
        });
    plain & known
}

fn host(endpoint: &str) -> &str {
    let rest = endpoint.strip_prefix("https://").unwrap_or_default();
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    &rest[..end]
}

const SIGNED_FOR: Duration = Duration::from_secs(12 * 60 * 60);
const REUSED_UNTIL_LEFT: Duration = Duration::from_secs(60 * 60);

/// The VAPID key, and the token signed with it for each push service.
pub struct WebPush {
    key: EcdsaKeyPair,
    subject: String,
    signed: Mutex<HashMap<String, (String, Instant)>>,
}

impl WebPush {
    pub fn load(config: &WebPushConfig) -> Result<Self, String> {
        let file = &config.key_file;
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        let key = EcdsaKeyPair::from_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &crate::push::der(&text)?,
            &ring::rand::SystemRandom::new(),
        )
        .map_err(|error| format!("{}: not a P-256 key: {error}", file.display()))?;
        Ok(Self {
            key,
            subject: config.subject.clone(),
            signed: Mutex::default(),
        })
    }

    /// `payload` sealed to the subscription `token` names, as the push service takes it: kept
    /// `ttl` seconds while the browser is away, sent as `urgency` says.
    pub fn request(
        &self,
        token: &str,
        payload: &serde_json::Value,
        (ttl, urgency): (u64, &str),
        now: u64,
    ) -> Result<Request, String> {
        let subscription = Subscription::parse(token)?;
        let plaintext = payload.to_string();
        let body = ducktape_web_push::seal(
            plaintext.as_bytes(),
            &subscription.public,
            &subscription.auth,
        )?;
        let vapid = self.vapid(&subscription.audience(), now)?;
        let public = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.key.public_key());
        Ok(Request {
            url: subscription.endpoint,
            headers: vec![
                ("authorization", format!("vapid t={vapid}, k={public}")),
                ("content-encoding", "aes128gcm".into()),
                ("content-type", "application/octet-stream".into()),
                ("ttl", ttl.to_string()),
                ("urgency", urgency.into()),
            ],
            body,
            device: Some(("web", token.to_owned())),
        })
    }

    fn vapid(&self, audience: &str, now: u64) -> Result<String, String> {
        let mut signed = self
            .signed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((token, until)) = signed.get(audience)
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let header = serde_json::json!({ "typ": "JWT", "alg": "ES256" });
        let claims = serde_json::json!({
            "aud": audience,
            "exp": now + SIGNED_FOR.as_secs(),
            "sub": self.subject,
        });
        let token = crate::push::jwt(&header, &claims, |signing| {
            self.key
                .sign(&ring::rand::SystemRandom::new(), signing)
                .map(|signed| signed.as_ref().to_vec())
                .map_err(|_| "the VAPID key did not sign".to_string())
        })?;
        let until = Instant::now() + (SIGNED_FOR - REUSED_UNTIL_LEFT);
        signed.insert(audience.to_owned(), (token.clone(), until));
        Ok(token)
    }
}

#[cfg(test)]
pub(crate) fn made() -> WebPush {
    let dir = tempfile::tempdir().unwrap();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(
        &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
        &ring::rand::SystemRandom::new(),
    )
    .unwrap();
    let pem = base64::engine::general_purpose::STANDARD.encode(pkcs8.as_ref());
    let file = dir.path().join("vapid.pem");
    let text = format!("-----BEGIN PRIVATE KEY-----\n{pem}\n-----END PRIVATE KEY-----\n");
    std::fs::write(&file, text).unwrap();
    WebPush::load(&WebPushConfig {
        key_file: file,
        subject: "mailto:ops@ducktape.industries".into(),
    })
    .unwrap()
}

#[cfg(test)]
pub(crate) fn subscription(endpoint: &str) -> String {
    serde_json::json!({
        "endpoint": endpoint,
        "keys": { "p256dh": tests::UA_PUBLIC, "auth": tests::AUTH },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;

    pub(super) const UA_PUBLIC: &str =
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    pub(super) const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

    #[test]
    fn rfc_8291s_example_seals_to_its_message() {
        let message = URL
            .decode(concat!(
                "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27ml",
                "mlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPT",
                "pK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
            ))
            .unwrap();
        let secret = URL
            .decode("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs")
            .unwrap();
        let salt: [u8; 16] = message[..16].try_into().unwrap();
        let sealed = ducktape_web_push::sealed(
            b"When I grow up, I want to be a watermelon",
            (&URL.decode(UA_PUBLIC).unwrap(), &URL.decode(AUTH).unwrap()),
            (&message[21..86], &secret),
            salt,
        )
        .unwrap();
        assert_eq!(sealed, message);
        assert_eq!(sealed.len(), 41 + OVERHEAD);
    }

    #[test]
    fn a_subscription_is_an_https_endpoint_on_a_named_host_and_its_keys() {
        let taken = Subscription::parse(&subscription("https://fcm.googleapis.com/fcm/send/abc"));
        assert_eq!(taken.unwrap().audience(), "https://fcm.googleapis.com");
        for endpoint in [
            "http://fcm.googleapis.com/fcm/send/abc",
            "https://127.0.0.1/x",
            "https://[::1]:8443/x",
            "https://localhost:9/x",
            "https://x@127.0.0.1/",
            "https://2130706433/",
            "https://127.1/",
            "https://push.example/x",
            "https://fcm.googleapis.com:8443/x",
            "https://127.0.0.1\\.notify.windows.com/x",
            "https://fcm.googleapis.com.evil.example/x",
        ] {
            assert!(
                Subscription::parse(&subscription(endpoint)).is_err(),
                "{endpoint}"
            );
        }
        let short = serde_json::json!({ "endpoint": "https://push.example/x", "keys": { "p256dh": UA_PUBLIC, "auth": "AAAA" } });
        assert!(Subscription::parse(&short.to_string()).is_err());
    }

    #[test]
    fn a_push_carries_a_vapid_token_its_key_verifies_for_the_push_service() {
        let web = made();
        let token = subscription("https://web.push.apple.com/QGuQyavXutnMH");
        let payload = serde_json::json!({ "kind": "notice", "title": "hi" });
        let request = web
            .request(&token, &payload, (60, "high"), 1_700_000_000)
            .unwrap();
        assert_eq!(request.url, "https://web.push.apple.com/QGuQyavXutnMH");
        assert_eq!(request.device, Some(("web", token.clone())));
        assert_eq!(request.body.len(), payload.to_string().len() + OVERHEAD);
        let header = |name: &str| {
            let found = request.headers.iter().find(|(at, _)| *at == name);
            found.map(|(_, value)| value.clone()).unwrap()
        };
        assert_eq!(header("content-encoding"), "aes128gcm");
        assert_eq!(header("ttl"), "60");
        let authorization = header("authorization");
        let (jwt, public) = authorization
            .strip_prefix("vapid t=")
            .and_then(|rest| rest.split_once(", k="))
            .unwrap();
        let (signing, signed) = jwt.rsplit_once('.').unwrap();
        signature::UnparsedPublicKey::new(
            &signature::ECDSA_P256_SHA256_FIXED,
            URL.decode(public).unwrap(),
        )
        .verify(signing.as_bytes(), &URL.decode(signed).unwrap())
        .expect("the VAPID token verifies with the key it names");
        let claims = signing.split('.').nth(1).unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&URL.decode(claims).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://web.push.apple.com");
        assert_eq!(claims["sub"], "mailto:ops@ducktape.industries");
        assert_eq!(claims["exp"], 1_700_000_000 + 12 * 60 * 60);
    }
}
