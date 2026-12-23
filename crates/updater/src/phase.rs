//! The update machine's vocabulary: `Phase` (persisted verbatim as `state.json`), `Event` (every input) and `Command`
//! (every effect; it names a release by its `Sha`, and where that lies on disk is the executor's to know).
//! Releases read each other's `state.json` ([`crate::state`]), so a field added here has a default and none is ever dropped.

use serde::{Deserialize, Serialize};

use crate::sha::Sha;
use crate::verify::{Refusal, VerifiedManifest};

/// Where the install is. Every transition is persisted tmp-write + rename by
/// the executor's `Persist`; the machine returns the phase it ends in.
///
/// Each variant wraps a named struct so a `step` handler receives the whole
/// variant by value; on the wire it is one flat object tagged `"phase"`.
/// `pinned_sequence` rides in every variant: it is the downgrade guard, it
/// advances only at the flip to a staged release, and a rollback never
/// lowers it — so an equal sequence is a release this install ran.
// `Downloading` carries the manifest's strings; a `Phase` is built once per
// transition and persisted, never held in bulk, so the size gap is nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    /// Running `current`; `previous` is the one release kept for rollback.
    Idle(Idle),
    /// A newer manifest was accepted; `target` is being downloaded (and then
    /// verified and tried out — the machine stays here until it answered its
    /// own self-check).
    Downloading(Downloading),
    /// `staged` is verified, extracted, answered its self-check and is ready
    /// to flip.
    /// The channel stays open: a newer release supersedes it.
    Staged(Staged),
    /// The crash-safe swap bit: persisted before `Flip`, replaced after.
    /// A boot that finds it asks the executor which side landed.
    Swapping(Swapping),
    /// Flipped to `current`; no start of it has come up yet.
    PendingHealthy(PendingHealthy),
    /// The boot step flipped back to `current` because `failed` never came
    /// up. Read once by the app, then `Idle`.
    RolledBack(RolledBack),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Idle {
    pub current: Sha,
    pub previous: Option<Sha>,
    pub pinned_sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<RefusedRelease>,
}

/// A release that did not answer its self-check, or that could not be put at
/// the install path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedRelease {
    pub release: Sha,
    pub display: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Downloading {
    pub current: Sha,
    pub previous: Option<Sha>,
    pub pinned_sequence: u64,
    pub target: Sha,
    pub size: u64,
    pub sequence: u64,
    pub display: String,
    /// The channel that offered it (its manifest's).
    pub channel: String,
    /// Taken because the person asked ("Update now"), not by the updater on
    /// its own: [`Staged::asked`] once it is verified.
    pub asked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Staged {
    pub current: Sha,
    pub previous: Option<Sha>,
    pub pinned_sequence: u64,
    pub staged: Sha,
    pub sequence: u64,
    pub display: String,
    /// The channel that offered it: a boot that finds the device on another
    /// one drops it, never flips to it.
    pub channel: String,
    /// Staged because the person asked ("Update now"): a start flips to it
    /// even with updating automatically off, which drops a release the
    /// updater staged on its own (`AutomaticOff`).
    pub asked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Swapping {
    pub from: Sha,
    pub to: Sha,
    pub pinned_sequence: u64,
    #[serde(default)]
    pub previous: Option<Sha>,
    #[serde(default)]
    pub sequence: Option<u64>,
    #[serde(default)]
    pub rolls_back: bool,
    pub display: String,
}

/// `boots` counts boot steps since the flip. The image the flip `exec`s
/// runs its own boot step first (`boots: 1`), so the next boot without
/// `CameUp` in between means the flipped release never came up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingHealthy {
    pub current: Sha,
    pub previous: Sha,
    pub boots: u8,
    pub pinned_sequence: u64,
    /// `current`'s version as the person saw it offered.
    pub display: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolledBack {
    pub current: Sha,
    pub failed: Sha,
    pub reason: RollbackReason,
    pub pinned_sequence: u64,
    /// `failed`'s version as the person saw it offered.
    pub display: String,
}

impl Phase {
    /// The release that should be running (or exec'd) in this phase. While
    /// `Swapping` it is `to`: the swap is being finished, never reverted
    /// blind.
    pub fn current(&self) -> Sha {
        match self {
            Phase::Idle(Idle { current, .. })
            | Phase::Downloading(Downloading { current, .. })
            | Phase::Staged(Staged { current, .. })
            | Phase::PendingHealthy(PendingHealthy { current, .. })
            | Phase::RolledBack(RolledBack { current, .. }) => *current,
            Phase::Swapping(Swapping { to, .. }) => *to,
        }
    }

    /// The phase's name without its body — what a log line says a machine
    /// settled on.
    pub fn name(&self) -> &'static str {
        match self {
            Phase::Idle(_) => "idle",
            Phase::Downloading(_) => "downloading",
            Phase::Staged(_) => "staged",
            Phase::Swapping(_) => "swapping",
            Phase::PendingHealthy(_) => "pending_healthy",
            Phase::RolledBack(_) => "rolled_back",
        }
    }

    pub fn pinned_sequence(&self) -> u64 {
        match self {
            Phase::Idle(Idle {
                pinned_sequence, ..
            })
            | Phase::Downloading(Downloading {
                pinned_sequence, ..
            })
            | Phase::Staged(Staged {
                pinned_sequence, ..
            })
            | Phase::Swapping(Swapping {
                pinned_sequence, ..
            })
            | Phase::PendingHealthy(PendingHealthy {
                pinned_sequence, ..
            })
            | Phase::RolledBack(RolledBack {
                pinned_sequence, ..
            }) => *pinned_sequence,
        }
    }
}

/// Why the boot step rolled back on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RollbackReason {
    /// The flipped release could not be started, or booted and never came up
    /// (crash, dyld failure, abort) by the next boot.
    NeverRendered,
    /// A reason a later release wrote.
    #[serde(other)]
    Unknown,
}

impl std::fmt::Display for RollbackReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RollbackReason::NeverRendered => f.write_str("never_rendered"),
            RollbackReason::Unknown => f.write_str("unknown"),
        }
    }
}

/// Every input, from either role.
// `ManifestFetched` carries a whole manifest; one event exists at a time.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Boot step: process start.
    Boot,
    /// Boot step, answering `ResolveSwap`: which side of the swap is live.
    SwapResolved(SwapState),
    /// Boot step: `Flip` could not be done, and the install path still names
    /// what it named; `reason` is a stable token.
    SwapRefused { reason: String },
    /// Boot step: the release `Exec` names could not be started.
    StartRefused,
    /// App: a `Persist` could not be written. The machine is still in the
    /// phase last saved, and the commands after that `Persist` were not run;
    /// `reason` is a stable token.
    NotSaved { reason: String },
    /// App: the channel manifest was fetched and its signature checked;
    /// `take` says what the check does with a newer release it offers.
    ManifestFetched {
        result: Result<VerifiedManifest, Refusal>,
        take: Take,
    },
    /// App: `releases/<sha>.partial` is complete.
    DownloadFinished { sha: Sha },
    /// App: the download could not complete; `reason` is a stable token.
    DownloadFailed { sha: Sha, reason: String },
    /// App: the archive's sha256 matched, it extracted into `releases/<sha>/`
    /// and (macOS) its bundle signature checked.
    Verified(Sha),
    /// App: any of those checks failed; `reason` is a stable token.
    VerifyRefused { sha: Sha, reason: String },
    /// App: the downloaded release answered its own self-check.
    QualifyPassed(Sha),
    /// It did not; `reason` is a stable token.
    QualifyFailed { sha: Sha, reason: String },
    /// App: the `RolledBack` notice was read.
    DismissRollbackNotice,
    /// This start is up, as the shell says once per start: what it was meant
    /// to show is there, a window or, at login, none. The healthy signal.
    CameUp,
    /// App: a check is due: the cadence, the only time-driven input, or the
    /// person asked. Only an app that came up checks.
    Tick,
    /// App: the person picked the other channel. A release the old channel
    /// offered is dropped; what runs, and its pin, stay.
    ChannelChanged,
    /// App: updating automatically is off (switched off, or found off by a
    /// start). A release the updater took on its own is dropped, as a
    /// channel switch drops one; one the person asked for stays.
    AutomaticOff,
}

/// What a check does with a newer release its channel offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    /// Updating automatically: download it and stage it for the next start.
    Automatic,
    /// "Update now": the same, as the person asked, so the next start flips
    /// to it with updating automatically off.
    Asked,
    /// Updating automatically is off: name it (`Banner(Available)`) and
    /// download nothing.
    Nothing,
}

/// What the executor found at the install path while `Swapping`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwapState {
    /// The install path already resolves to `to`: the flip landed before
    /// the crash.
    Landed,
    /// It still resolves to `from`: the flip never happened.
    Untouched,
}

/// Every effect, in the order the executor performs them: one that fails is
/// answered with its event, and what stood after it is not performed. `Persist` carries
/// the phase to write; the phase `step` returns equals the last `Persist` of
/// its command list, so an executor that writes every `Persist` and a test
/// that reads the return value agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Write `state.json` (tmp-write + rename); answer `NotSaved` on failure.
    Persist(Phase),
    /// Read the channel's file, manifest and signature ([`crate::layout`]),
    /// verify, answer with `ManifestFetched`.
    Fetch,
    /// Download the archive from `url`, the manifest's (else
    /// [`crate::layout::archive_url`] of `sha` for the host platform), into
    /// `releases/<sha>.partial`, resumable by size, sha256-checked as it
    /// lands; answer with `DownloadFinished`/`DownloadFailed`.
    Download {
        sha: Sha,
        size: u64,
        url: Option<String>,
    },
    /// sha256 the archive against `sha`, extract into `releases/<sha>/`,
    /// macOS `codesign --verify`; answer with `Verified`/`VerifyRefused`.
    Verify(Sha),
    /// Ask the release in `releases/<sha>/` whether it runs; answer with
    /// `QualifyPassed`/`QualifyFailed` when it exits.
    Qualify(Sha),
    /// Ask which side of a `Swapping` is live; answer with `SwapResolved`.
    /// Boot step only.
    ResolveSwap { from: Sha, to: Sha },
    /// Point the install path at `to` (symlink swap / `RENAME_SWAP`); answer
    /// `SwapRefused` on failure.
    Flip { from: Sha, to: Sha },
    /// Run `sha`: the install path now points at it (a `Flip` earlier in
    /// this list, or one that landed before a crash). A boot with no `Exec`
    /// in its command list runs [`Phase::current`].
    Exec(Sha),
    /// What the app reads out (log, Settings); app only.
    Banner(UpdateBanner),
    /// Remove every `releases/<sha>` not in `keep`, and stale `.partial`s.
    Gc { keep: Vec<Sha> },
}

/// The channel's last word: what the app logs and Settings reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateBanner {
    /// "Ducktape <display> is ready": it takes over at the next start.
    Ready {
        staged: Sha,
        display: String,
    },
    /// The channel offers `display`, newer than what runs, and updating
    /// automatically is off: nothing was downloaded.
    Available {
        offered: Sha,
        display: String,
        size: u64,
    },
    /// The manifest named nothing newer than what runs.
    UpToDate,
    /// The manifest was refused; `reason` is the Settings "last refusal".
    Refused(Refusal),
    DownloadFailed {
        target: Sha,
        reason: String,
    },
    VerifyRefused {
        target: Sha,
        reason: String,
    },
    /// The channel offers a release this install could not take before.
    ReleaseRefused(RefusedRelease),
    /// `state.json` could not be written: what was to be done was not.
    NotSaved {
        reason: String,
    },
}
