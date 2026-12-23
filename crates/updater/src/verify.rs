//! Manifest verification: trust is the release-key signature under the
//! pinned key, never the transport. Whoever serves the bucket can withhold,
//! replace or replay a manifest; nobody can mint one, move one to another
//! channel or sequence (both are inside the signed body), or keep an old key
//! alive past the handover that ended it ([`crate::keys`]). A replay below the highest sequence
//! its channel has shown an install is refused by the app, which keeps that
//! mark ([`Refusal::SequenceReplayed`]).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::keys::{Handover, TrustedKeys};
use crate::manifest::{Manifest, SCHEMA};
use crate::release::{PublicKey, Signature};

/// Why a manifest, a download or an install was refused. A stable snake_case
/// token on `Display`: it is logged as `reason`, shown in Settings, and
/// counted, never parsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The channel file's `signature` is not 128 hex characters.
    MalformedSignature,
    /// The channel file, or the manifest it carries, did not parse.
    MalformedManifest,
    /// `schema` is not [`SCHEMA`].
    SchemaUnsupported,
    /// `channel` is not the channel this install follows.
    ChannelMismatch,
    /// The signature is not the expected key's over these bytes.
    BadSignature,
    /// Signed by a key of the chain at or past the sequence the next one
    /// takes over from.
    KeySuperseded,
    /// A handover in the channel file is not signed by the key before it.
    HandoverInvalid,
    /// The channel file's handovers part from the ones this install walked.
    HandoverForked,
    /// `release.sha256_id` is not the sha256 of the canonical bytes.
    Sha256IdMismatch,
    /// `sequence` is below the pinned sequence: a downgrade.
    SequenceNotNewer,
    /// `sequence` is below the highest this install has seen its channel
    /// publish: an older signed manifest served again. The executor keeps
    /// that mark; the machine never raises this.
    SequenceReplayed,
    /// The manifest ships no artifact for this (os, arch).
    NoArtifactForPlatform,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            Refusal::MalformedSignature => "malformed_signature",
            Refusal::MalformedManifest => "malformed_manifest",
            Refusal::SchemaUnsupported => "schema_unsupported",
            Refusal::ChannelMismatch => "channel_mismatch",
            Refusal::BadSignature => "bad_signature",
            Refusal::KeySuperseded => "key_superseded",
            Refusal::HandoverInvalid => "handover_invalid",
            Refusal::HandoverForked => "handover_forked",
            Refusal::Sha256IdMismatch => "sha256_id_mismatch",
            Refusal::SequenceNotNewer => "sequence_not_newer",
            Refusal::SequenceReplayed => "sequence_replayed",
            Refusal::NoArtifactForPlatform => "no_artifact_for_platform",
        };
        f.write_str(reason)
    }
}

impl std::error::Error for Refusal {}

/// A channel's manifest, the release key's signature over its bytes, and the
/// handovers that lead an install to that key.
/// The bytes are verified as-is, never re-serialized.
///
/// All travel in ONE file, the channel's (`stable.json`), so a reader
/// never holds one without the other: an upload replaces the object whole,
/// where two files had a window with a new manifest beside an old
/// signature. The manifest rides as a JSON string, its bytes exactly the
/// signed ones:
///
/// ```json
/// { "manifest": "{\n  \"schema\": 1, …", "signature": "<128 hex>",
///   "handovers": [{ "from": "<64 hex>", "to": "<64 hex>", "from_sequence": 0, "signature": "<128 hex>" }] }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedManifest {
    pub manifest_bytes: Vec<u8>,
    pub signature: Signature,
    pub handovers: Vec<Handover>,
}

#[derive(Serialize, Deserialize)]
struct ChannelFile {
    manifest: String,
    signature: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    handovers: Vec<Handover>,
}

impl SignedManifest {
    /// The channel file as read: its two fields must be there, and the
    /// signature must parse, before anything else is looked at.
    pub fn from_file(bytes: &[u8]) -> Result<Self, Refusal> {
        let file: ChannelFile =
            serde_json::from_slice(bytes).map_err(|_| Refusal::MalformedManifest)?;
        let signature = file
            .signature
            .parse()
            .map_err(|_| Refusal::MalformedSignature)?;
        Ok(SignedManifest {
            manifest_bytes: file.manifest.into_bytes(),
            signature,
            handovers: file.handovers,
        })
    }

    /// The channel file's text, as published.
    ///
    /// # Panics
    /// When the manifest bytes are not UTF-8; a manifest is JSON text.
    pub fn file(&self) -> String {
        let file = ChannelFile {
            manifest: String::from_utf8(self.manifest_bytes.clone())
                .expect("a manifest is JSON text"),
            signature: self.signature.to_string(),
            handovers: self.handovers.clone(),
        };
        let mut text = serde_json::to_string_pretty(&file).expect("a channel file serializes");
        text.push('\n');
        text
    }
}

/// A manifest whose signature verified under a trusted key. Only
/// [`verify_manifest`] constructs one, so holding it proves the check
/// happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedManifest {
    pub manifest: Manifest,
}

pub fn verify_manifest(
    signed: &SignedManifest,
    channel: &str,
    keys: &TrustedKeys,
) -> Result<VerifiedManifest, Refusal> {
    let manifest: Manifest =
        serde_json::from_slice(&signed.manifest_bytes).map_err(|_| Refusal::MalformedManifest)?;
    let schema_is_current = manifest.schema == SCHEMA;
    if !schema_is_current {
        return Err(Refusal::SchemaUnsupported);
    }
    let names_this_channel = manifest.channel == channel;
    if !names_this_channel {
        return Err(Refusal::ChannelMismatch);
    }
    let keys = keys.walked(&signed.handovers)?;
    check_signer(signed, manifest.sequence, &keys)?;
    if !manifest.sha256_id_is_consistent() {
        return Err(Refusal::Sha256IdMismatch);
    }
    Ok(VerifiedManifest { manifest })
}

fn check_signer(signed: &SignedManifest, sequence: u64, keys: &TrustedKeys) -> Result<(), Refusal> {
    let verifies = |pubkey: &PublicKey| signed.signature.verifies(pubkey, &signed.manifest_bytes);
    let (superseded, signer) = keys.keys_until(sequence);
    if verifies(&signer) {
        return Ok(());
    }
    match superseded.iter().any(verifies) {
        true => Err(Refusal::KeySuperseded),
        false => Err(Refusal::BadSignature),
    }
}

#[cfg(test)]
pub(crate) mod testkit {

    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::release::testkit::key_pair;

    pub(crate) struct Fixture {
        pub keys: TrustedKeys,
        pub signer: SigningKey,
        pub manifest: Manifest,
        pub signed: SignedManifest,
    }

    pub(crate) const CHANNEL: &str = "stable";

    pub(crate) fn sign_with(signer: &SigningKey, json: &[u8]) -> SignedManifest {
        SignedManifest {
            manifest_bytes: json.to_vec(),
            signature: Signature::sign(signer, json),
            handovers: Vec::new(),
        }
    }

    pub(crate) fn fixture(manifest: Manifest) -> Fixture {
        let signer = key_pair(7);
        let json = serde_json::to_vec_pretty(&manifest).unwrap();
        let signed = sign_with(&signer, &json);
        Fixture {
            keys: TrustedKeys::pinned(PublicKey::of(&signer)),
            signer,
            manifest,
            signed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::{CHANNEL, fixture, sign_with};
    use super::*;
    use crate::manifest::testkit::sample;
    use crate::release::testkit::key_pair;
    use crate::sha::Sha;

    fn manifest(sequence: u64) -> Manifest {
        sample(sequence, "linux-x86_64", Sha::digest(b"artifact"))
    }

    #[test]
    fn accepts_a_manifest_signed_by_the_pinned_key() {
        let f = fixture(manifest(17));
        let verified = verify_manifest(&f.signed, CHANNEL, &f.keys).unwrap();
        assert_eq!(verified.manifest, f.manifest);
    }

    #[test]
    fn the_channel_file_carries_the_exact_signed_bytes() {
        let f = fixture(manifest(17));
        let file = f.signed.file();
        let signed = SignedManifest::from_file(file.as_bytes()).unwrap();
        assert_eq!(signed, f.signed);
        assert!(verify_manifest(&signed, CHANNEL, &f.keys).is_ok());
        let without_signature = serde_json::json!({ "manifest": "{}" }).to_string();
        assert_eq!(
            SignedManifest::from_file(without_signature.as_bytes()).unwrap_err(),
            Refusal::MalformedManifest
        );
        let bad_signature = serde_json::json!({ "manifest": "{}", "signature": "nope" });
        assert_eq!(
            SignedManifest::from_file(bad_signature.to_string().as_bytes()).unwrap_err(),
            Refusal::MalformedSignature
        );
    }

    #[test]
    fn refuses_bad_signature_on_edited_bytes() {
        let f = fixture(manifest(17));
        let mut signed = f.signed.clone();
        let position = signed
            .manifest_bytes
            .iter()
            .position(|b| *b == b'3')
            .unwrap();
        signed.manifest_bytes[position] = b'4';
        let error = verify_manifest(&signed, CHANNEL, &f.keys).unwrap_err();
        assert_eq!(error, Refusal::BadSignature);
    }

    #[test]
    fn refuses_a_stranger_key() {
        let f = fixture(manifest(17));
        let stranger = key_pair(9);
        let signed = sign_with(&stranger, &f.signed.manifest_bytes);
        let error = verify_manifest(&signed, CHANNEL, &f.keys).unwrap_err();
        assert_eq!(error, Refusal::BadSignature);
    }

    #[test]
    fn refuses_malformed_manifest() {
        let f = fixture(manifest(17));
        let signed = sign_with(&f.signer, b"not json");
        let error = verify_manifest(&signed, CHANNEL, &f.keys).unwrap_err();
        assert_eq!(error, Refusal::MalformedManifest);
    }

    #[test]
    fn refuses_schema_unsupported() {
        let mut m = manifest(17);
        m.schema = 2;
        let f = fixture(m.sealed());
        let error = verify_manifest(&f.signed, CHANNEL, &f.keys).unwrap_err();
        assert_eq!(error, Refusal::SchemaUnsupported);
    }

    #[test]
    fn refuses_channel_mismatch_from_the_signed_body() {
        let mut m = manifest(17);
        m.channel = "development".into();
        let f = fixture(m.sealed());
        let error = verify_manifest(&f.signed, CHANNEL, &f.keys).unwrap_err();
        assert_eq!(error, Refusal::ChannelMismatch);
        assert!(verify_manifest(&f.signed, "development", &f.keys).is_ok());
    }

    #[test]
    fn refuses_sha256_id_mismatch() {
        let mut m = manifest(17);
        m.release.sha256_id = Sha::digest(b"wrong");
        let f = fixture(m);
        let error = verify_manifest(&f.signed, CHANNEL, &f.keys).unwrap_err();
        assert_eq!(error, Refusal::Sha256IdMismatch);
    }

    fn published(sequence: u64, seed: u8, handovers: &[Handover]) -> SignedManifest {
        let json = serde_json::to_vec_pretty(&manifest(sequence)).unwrap();
        SignedManifest {
            handovers: handovers.to_vec(),
            ..sign_with(&key_pair(seed), &json)
        }
    }

    #[test]
    fn an_install_that_skipped_every_announcing_release_trusts_the_next_key() {
        let keys = TrustedKeys::pinned(PublicKey::of(&key_pair(7)));
        let to = |seed| PublicKey::of(&key_pair(seed));
        let chain = [
            Handover::signed(&key_pair(7), to(8), 110),
            Handover::signed(&key_pair(8), to(9), 200),
        ];
        let read = |sequence, seed, handovers: &[Handover]| {
            let file = published(sequence, seed, handovers).file();
            let signed = SignedManifest::from_file(file.as_bytes()).unwrap();
            verify_manifest(&signed, CHANNEL, &keys).map(|verified| verified.manifest.sequence)
        };
        assert_eq!(read(111, 8, &chain[..1]), Ok(111));
        assert_eq!(read(111, 8, &[]), Err(Refusal::BadSignature));
        assert_eq!(read(201, 9, &chain), Ok(201), "two rotations missed");
        assert_eq!(read(109, 7, &chain), Ok(109), "from before the handover");
        assert_eq!(read(109, 8, &chain), Err(Refusal::BadSignature));
        assert_eq!(read(110, 7, &chain), Err(Refusal::KeySuperseded));
        assert_eq!(read(200, 7, &chain), Err(Refusal::KeySuperseded));
        assert_eq!(read(200, 11, &chain), Err(Refusal::BadSignature));
        assert_eq!(read(200, 9, &chain[1..]), Err(Refusal::BadSignature));
    }

    #[derive(Deserialize)]
    struct ShippedChannelFile {
        manifest: String,
        signature: String,
    }

    #[test]
    fn an_app_that_reads_no_handovers_reads_the_file_that_carries_them() {
        let to = PublicKey::of(&key_pair(8));
        let signed = published(17, 7, &[Handover::signed(&key_pair(7), to, 110)]);
        let shipped: ShippedChannelFile = serde_json::from_str(&signed.file()).unwrap();
        assert_eq!(shipped.manifest.as_bytes(), signed.manifest_bytes);
        assert_eq!(shipped.signature, signed.signature.to_string());
        assert!(!published(17, 7, &[]).file().contains("handovers"));
    }

    #[test]
    fn refusal_displays_snake_case() {
        let all = [
            (Refusal::MalformedSignature, "malformed_signature"),
            (Refusal::MalformedManifest, "malformed_manifest"),
            (Refusal::SchemaUnsupported, "schema_unsupported"),
            (Refusal::ChannelMismatch, "channel_mismatch"),
            (Refusal::BadSignature, "bad_signature"),
            (Refusal::KeySuperseded, "key_superseded"),
            (Refusal::HandoverInvalid, "handover_invalid"),
            (Refusal::HandoverForked, "handover_forked"),
            (Refusal::Sha256IdMismatch, "sha256_id_mismatch"),
            (Refusal::SequenceNotNewer, "sequence_not_newer"),
            (Refusal::SequenceReplayed, "sequence_replayed"),
            (Refusal::NoArtifactForPlatform, "no_artifact_for_platform"),
        ];
        for (refusal, text) in all {
            assert_eq!(refusal.to_string(), text);
            assert_eq!(
                serde_json::to_string(&refusal).unwrap(),
                format!("\"{text}\"")
            );
        }
    }
}
