//! The desktop app's self-update as a pure library: the vocabulary ([`Phase`], [`Event`], [`Command`]), the decision
//! ([`step`]), the signed release manifest, the keys trusted for it and the `state.json` codec.
//! It performs no I/O, reads no clock and opens no socket: every effect is a [`Command`] `ducktape-app` performs.

pub mod keys;
pub mod layout;
pub mod manifest;
pub mod node;
pub mod phase;
pub mod record;
pub mod release;
pub mod sha;
pub mod state;
pub mod step;
pub mod verify;

pub use keys::{Handover, RESERVE, TrustedKeys};
pub use manifest::{Artifact, Manifest, Platform, Release, SCHEMA, SuccessorKey};
pub use phase::{
    Command, Downloading, Event, Idle, PendingHealthy, Phase, RefusedRelease, RollbackReason,
    RolledBack, Staged, SwapState, Swapping, Take, UpdateBanner,
};
pub use record::{
    Input, RECORD, RecordRefusal, RecordedArtifact, ReleaseRecord, Source, verify_record,
};
pub use release::{PublicKey, RELEASE_KEY, RELEASE_NS, Signature};
pub use sha::Sha;
pub use step::step;
pub use verify::{Refusal, SignedManifest, VerifiedManifest, verify_manifest};
