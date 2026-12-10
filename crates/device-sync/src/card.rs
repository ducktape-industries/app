//! A device's own keys, kept in the OS's secret store, and its card: the public half the devices it
//! syncs with encrypt to, verify and reach it by.

use age::secrecy::ExposeSecret;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A device, by its ed25519 verifying key as 64 lowercase hex digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub String);

/// What the devices a device syncs with know of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub device: DeviceId,
    pub name: String,
    pub recipient: String,
    pub relay: String,
    pub inbox: String,
}

/// A device's secrets: the age identity its messages are encrypted to, the key it signs with, and
/// the secret that opens its inbox on its relay.
pub struct DeviceKeys {
    identity: age::x25519::Identity,
    signing: SigningKey,
    inbox_secret: [u8; 32],
}

#[derive(Serialize, Deserialize)]
struct KeptKeys {
    identity: String,
    signing: String,
    inbox_secret: String,
}

impl DeviceId {
    fn verifying_key(&self) -> Option<VerifyingKey> {
        let mut bytes = [0u8; 32];
        hex::decode_to_slice(&self.0, &mut bytes).ok()?;
        VerifyingKey::from_bytes(&bytes).ok()
    }

    pub fn verifies(&self, message: &[u8], signature: &[u8]) -> bool {
        let Some(key) = self.verifying_key() else {
            return false;
        };
        let Ok(signature) = Signature::from_slice(signature) else {
            return false;
        };
        key.verify(message, &signature).is_ok()
    }
}

pub fn inbox_of(secret: &[u8; 32]) -> String {
    hex::encode(Sha256::digest(secret))
}

impl DeviceKeys {
    pub fn generate() -> DeviceKeys {
        let mut inbox_secret = [0u8; 32];
        OsRng.fill_bytes(&mut inbox_secret);
        DeviceKeys {
            identity: age::x25519::Identity::generate(),
            signing: SigningKey::generate(&mut OsRng),
            inbox_secret,
        }
    }

    pub fn to_kept_bytes(&self) -> Vec<u8> {
        let kept = KeptKeys {
            identity: self.identity.to_string().expose_secret().to_string(),
            signing: hex::encode(self.signing.to_bytes()),
            inbox_secret: hex::encode(self.inbox_secret),
        };
        serde_json::to_vec(&kept).expect("three strings serialize")
    }

    pub fn from_kept_bytes(bytes: &[u8]) -> Option<DeviceKeys> {
        let kept: KeptKeys = serde_json::from_slice(bytes).ok()?;
        let identity = kept.identity.parse::<age::x25519::Identity>().ok()?;
        let mut signing = [0u8; 32];
        hex::decode_to_slice(&kept.signing, &mut signing).ok()?;
        let mut inbox_secret = [0u8; 32];
        hex::decode_to_slice(&kept.inbox_secret, &mut inbox_secret).ok()?;
        Some(DeviceKeys {
            identity,
            signing: SigningKey::from_bytes(&signing),
            inbox_secret,
        })
    }

    pub fn device(&self) -> DeviceId {
        DeviceId(hex::encode(self.signing.verifying_key().to_bytes()))
    }

    pub fn card(&self, name: &str, relay: &str) -> Card {
        Card {
            device: self.device(),
            name: name.to_string(),
            recipient: self.identity.to_public().to_string(),
            relay: relay.to_string(),
            inbox: inbox_of(&self.inbox_secret),
        }
    }

    pub fn inbox_secret_hex(&self) -> String {
        hex::encode(self.inbox_secret)
    }

    pub(crate) fn identity(&self) -> &age::x25519::Identity {
        &self.identity
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.signing.sign(message).to_bytes().to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_keys_come_back_as_the_same_device_with_the_same_card() {
        let keys = DeviceKeys::generate();
        let kept = DeviceKeys::from_kept_bytes(&keys.to_kept_bytes()).unwrap();
        assert_eq!(
            kept.card("Mac", "https://relay"),
            keys.card("Mac", "https://relay")
        );
        assert_eq!(kept.inbox_secret_hex(), keys.inbox_secret_hex());
        assert!(DeviceKeys::from_kept_bytes(b"{}").is_none());
    }

    #[test]
    fn a_card_names_the_inbox_its_secret_opens_and_the_key_its_device_signs_with() {
        let keys = DeviceKeys::generate();
        let card = keys.card("Phone", "https://relay");
        let mut secret = [0u8; 32];
        hex::decode_to_slice(keys.inbox_secret_hex(), &mut secret).unwrap();
        assert_eq!(card.inbox, inbox_of(&secret));
        assert!(card.recipient.starts_with("age1"));
        let signature = keys.sign(b"theme");
        assert!(card.device.verifies(b"theme", &signature));
        assert!(!card.device.verifies(b"other", &signature));
        assert!(
            !DeviceKeys::generate()
                .device()
                .verifies(b"theme", &signature)
        );
    }

    #[test]
    fn the_inbox_of_a_secret_is_its_sha256() {
        assert_eq!(
            inbox_of(&[0u8; 32]),
            "66687aadf862bd776c8fc18b8e9f8e20089714856ee233b3902a591d0d5f2925"
        );
    }
}
