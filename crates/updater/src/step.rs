//! `step`: the one visible dispatch. A single `match` routes every `(Phase, Event)` pair to a handler named for it, the
//! pairs that mean nothing in a phase too, with no `_` arm (a test here holds that shape).
//! Handlers decide and return the next phase and the commands; the executor performs those in order.

use std::cmp::Ordering;

use crate::manifest::Platform;
use crate::phase::{
    Command, Downloading, Event, Idle, PendingHealthy, Phase, RefusedRelease, RollbackReason,
    RolledBack, Staged, SwapState, Swapping, Take, UpdateBanner,
};
use crate::sha::Sha;
use crate::verify::{Refusal, VerifiedManifest};

/// Advance the machine by one event.
pub fn step(phase: Phase, event: Event) -> (Phase, Vec<Command>) {
    match (phase, event) {
        (phase, Event::NotSaved { reason }) => {
            banner_only(phase, UpdateBanner::NotSaved { reason })
        }

        (Phase::Idle(idle), Event::Tick) => idle_tick(idle),
        (Phase::Idle(idle), Event::ManifestFetched { result, take }) => {
            idle_manifest_fetched(idle, result, take)
        }
        (
            phase @ Phase::Idle(_),
            Event::Boot
            | Event::SwapResolved(_)
            | Event::SwapRefused { .. }
            | Event::StartRefused
            | Event::DownloadFinished { .. }
            | Event::DownloadFailed { .. }
            | Event::Verified(_)
            | Event::VerifyRefused { .. }
            | Event::QualifyPassed(_)
            | Event::QualifyFailed { .. }
            | Event::DismissRollbackNotice
            | Event::CameUp
            | Event::ChannelChanged
            | Event::AutomaticOff,
        ) => unchanged(phase),

        (Phase::Downloading(downloading), Event::Boot) => downloading_boot(downloading),
        (Phase::Downloading(downloading), Event::Tick) => downloading_tick(downloading),
        (Phase::Downloading(downloading), Event::DownloadFinished { sha }) => {
            downloading_download_finished(downloading, sha)
        }
        (Phase::Downloading(downloading), Event::DownloadFailed { sha, reason }) => {
            downloading_download_failed(downloading, sha, reason)
        }
        (Phase::Downloading(downloading), Event::Verified(sha)) => {
            downloading_verified(downloading, sha)
        }
        (Phase::Downloading(downloading), Event::VerifyRefused { sha, reason }) => {
            downloading_verify_refused(downloading, sha, reason)
        }
        (Phase::Downloading(downloading), Event::QualifyPassed(sha)) => {
            downloading_qualify_passed(downloading, sha)
        }
        (Phase::Downloading(downloading), Event::QualifyFailed { sha, reason }) => {
            downloading_qualify_failed(downloading, sha, reason)
        }
        (Phase::Downloading(downloading), Event::ChannelChanged) => {
            downloading_channel_changed(downloading)
        }
        (Phase::Downloading(downloading), Event::AutomaticOff) => {
            downloading_automatic_off(downloading)
        }
        (
            phase @ Phase::Downloading(_),
            Event::SwapResolved(_)
            | Event::SwapRefused { .. }
            | Event::StartRefused
            | Event::ManifestFetched { .. }
            | Event::DismissRollbackNotice
            | Event::CameUp,
        ) => unchanged(phase),

        (Phase::Staged(staged), Event::Boot) => staged_boot(staged),
        (Phase::Staged(staged), Event::Tick) => staged_tick(staged),
        (Phase::Staged(staged), Event::ManifestFetched { result, take }) => {
            staged_manifest_fetched(staged, result, take)
        }
        (Phase::Staged(staged), Event::ChannelChanged) => staged_channel_changed(staged),
        (Phase::Staged(staged), Event::AutomaticOff) => staged_automatic_off(staged),
        (
            phase @ Phase::Staged(_),
            Event::SwapResolved(_)
            | Event::SwapRefused { .. }
            | Event::StartRefused
            | Event::DownloadFinished { .. }
            | Event::DownloadFailed { .. }
            | Event::Verified(_)
            | Event::VerifyRefused { .. }
            | Event::QualifyPassed(_)
            | Event::QualifyFailed { .. }
            | Event::DismissRollbackNotice
            | Event::CameUp,
        ) => unchanged(phase),

        (Phase::Swapping(swapping), Event::Boot) => swapping_boot(swapping),
        (Phase::Swapping(swapping), Event::SwapResolved(state)) => {
            swapping_resolved(swapping, state)
        }
        (Phase::Swapping(swapping), Event::SwapRefused { reason }) => {
            swapping_refused(swapping, reason)
        }
        (
            phase @ Phase::Swapping(_),
            Event::StartRefused
            | Event::ManifestFetched { .. }
            | Event::DownloadFinished { .. }
            | Event::DownloadFailed { .. }
            | Event::Verified(_)
            | Event::VerifyRefused { .. }
            | Event::QualifyPassed(_)
            | Event::QualifyFailed { .. }
            | Event::DismissRollbackNotice
            | Event::CameUp
            | Event::Tick
            | Event::ChannelChanged
            | Event::AutomaticOff,
        ) => unchanged(phase),

        (Phase::PendingHealthy(pending), Event::Boot) => pending_healthy_boot(pending),
        (Phase::PendingHealthy(pending), Event::StartRefused) => pending_healthy_go_back(pending),
        (Phase::PendingHealthy(pending), Event::CameUp) => pending_healthy_came_up(pending),
        (Phase::PendingHealthy(pending), Event::Tick) => pending_healthy_tick(pending),
        (
            phase @ Phase::PendingHealthy(_),
            Event::SwapResolved(_)
            | Event::SwapRefused { .. }
            | Event::ManifestFetched { .. }
            | Event::DownloadFinished { .. }
            | Event::DownloadFailed { .. }
            | Event::Verified(_)
            | Event::VerifyRefused { .. }
            | Event::QualifyPassed(_)
            | Event::QualifyFailed { .. }
            | Event::DismissRollbackNotice
            | Event::ChannelChanged
            | Event::AutomaticOff,
        ) => unchanged(phase),

        (Phase::RolledBack(rolled_back), Event::DismissRollbackNotice) => {
            rolled_back_dismiss(rolled_back)
        }
        (Phase::RolledBack(rolled_back), Event::Tick) => rolled_back_tick(rolled_back),
        (
            phase @ Phase::RolledBack(_),
            Event::Boot
            | Event::SwapResolved(_)
            | Event::SwapRefused { .. }
            | Event::StartRefused
            | Event::ManifestFetched { .. }
            | Event::DownloadFinished { .. }
            | Event::DownloadFailed { .. }
            | Event::Verified(_)
            | Event::VerifyRefused { .. }
            | Event::QualifyPassed(_)
            | Event::QualifyFailed { .. }
            | Event::CameUp
            | Event::ChannelChanged
            | Event::AutomaticOff,
        ) => unchanged(phase),
    }
}

fn unchanged(phase: Phase) -> (Phase, Vec<Command>) {
    (phase, Vec::new())
}

fn banner_only(phase: Phase, banner: UpdateBanner) -> (Phase, Vec<Command>) {
    (phase, vec![Command::Banner(banner)])
}

fn idle_tick(idle: Idle) -> (Phase, Vec<Command>) {
    (Phase::Idle(idle), vec![Command::Fetch])
}

fn idle_manifest_fetched(
    idle: Idle,
    result: Result<VerifiedManifest, Refusal>,
    take: Take,
) -> (Phase, Vec<Command>) {
    match result {
        Ok(verified) => idle_offer(idle, verified, take),
        Err(refusal) => banner_only(Phase::Idle(idle), UpdateBanner::Refused(refusal)),
    }
}

fn idle_offer(idle: Idle, verified: VerifiedManifest, take: Take) -> (Phase, Vec<Command>) {
    match verified.manifest.sequence.cmp(&idle.pinned_sequence) {
        Ordering::Less => banner_only(
            Phase::Idle(idle),
            UpdateBanner::Refused(Refusal::SequenceNotNewer),
        ),
        Ordering::Equal => banner_only(Phase::Idle(idle), UpdateBanner::UpToDate),
        Ordering::Greater => offer_newer(idle, verified, take),
    }
}

fn offer_newer(idle: Idle, verified: VerifiedManifest, take: Take) -> (Phase, Vec<Command>) {
    let manifest = verified.manifest;
    let Some(artifact) = manifest.artifact_for(Platform::HOST) else {
        return banner_only(
            Phase::Idle(idle),
            UpdateBanner::Refused(Refusal::NoArtifactForPlatform),
        );
    };
    let already_running = artifact.sha256 == idle.current;
    if already_running {
        return banner_only(Phase::Idle(idle), UpdateBanner::UpToDate);
    }
    let refused_before = idle
        .refused
        .clone()
        .filter(|refused| refused.release == artifact.sha256);
    if let (Some(refused), Take::Automatic) = (refused_before, take) {
        return banner_only(Phase::Idle(idle), UpdateBanner::ReleaseRefused(refused));
    }
    if take == Take::Nothing {
        let available = UpdateBanner::Available {
            offered: artifact.sha256,
            display: manifest.release.display.clone(),
            size: artifact.size,
        };
        return banner_only(Phase::Idle(idle), available);
    }
    let downloading = Downloading {
        current: idle.current,
        previous: idle.previous,
        pinned_sequence: idle.pinned_sequence,
        target: artifact.sha256,
        size: artifact.size,
        sequence: manifest.sequence,
        display: manifest.release.display.clone(),
        channel: manifest.channel.clone(),
        asked: take == Take::Asked,
    };
    let download = Command::Download {
        sha: downloading.target,
        size: downloading.size,
        url: artifact.url.clone(),
    };
    let phase = Phase::Downloading(downloading);
    (phase.clone(), vec![Command::Persist(phase), download])
}

fn persist_then_flip_and_exec(swapping: Swapping) -> (Phase, Vec<Command>) {
    let mut commands = vec![Command::Persist(Phase::Swapping(swapping.clone()))];
    commands.push(Command::Flip {
        from: swapping.from,
        to: swapping.to,
    });
    let (flipped, finish) = persist_flipped_and_exec(swapping);
    commands.extend(finish);
    (flipped, commands)
}

fn persist_flipped_and_exec(swapping: Swapping) -> (Phase, Vec<Command>) {
    let flipped = if swapping.rolls_back {
        Phase::RolledBack(RolledBack {
            current: swapping.to,
            failed: swapping.from,
            reason: RollbackReason::NeverRendered,
            pinned_sequence: swapping.pinned_sequence,
            display: swapping.display,
        })
    } else {
        Phase::PendingHealthy(PendingHealthy {
            current: swapping.to,
            previous: swapping.from,
            boots: 0,
            pinned_sequence: swapping
                .pinned_sequence
                .max(swapping.sequence.unwrap_or_default()),
            display: swapping.display,
        })
    };
    let commands = vec![
        Command::Persist(flipped.clone()),
        Command::Exec(swapping.to),
    ];
    (flipped, commands)
}

fn downloading_boot(downloading: Downloading) -> (Phase, Vec<Command>) {
    let idle = Phase::Idle(before_the_offer(&downloading));
    (idle.clone(), vec![Command::Persist(idle)])
}

fn downloading_tick(downloading: Downloading) -> (Phase, Vec<Command>) {
    let idle = Phase::Idle(before_the_offer(&downloading));
    (idle.clone(), vec![Command::Persist(idle), Command::Fetch])
}

fn before_the_offer(downloading: &Downloading) -> Idle {
    Idle {
        current: downloading.current,
        previous: downloading.previous,
        pinned_sequence: downloading.pinned_sequence,
        refused: None,
    }
}

fn downloading_download_finished(downloading: Downloading, sha: Sha) -> (Phase, Vec<Command>) {
    let is_stale = sha != downloading.target;
    if is_stale {
        return unchanged(Phase::Downloading(downloading));
    }
    (Phase::Downloading(downloading), vec![Command::Verify(sha)])
}

fn downloading_download_failed(
    downloading: Downloading,
    sha: Sha,
    reason: String,
) -> (Phase, Vec<Command>) {
    let is_stale = sha != downloading.target;
    if is_stale {
        return unchanged(Phase::Downloading(downloading));
    }
    let banner = UpdateBanner::DownloadFailed {
        target: sha,
        reason,
    };
    abandon_download(downloading, banner)
}

fn downloading_verified(downloading: Downloading, sha: Sha) -> (Phase, Vec<Command>) {
    let is_stale = sha != downloading.target;
    if is_stale {
        return unchanged(Phase::Downloading(downloading));
    }
    (Phase::Downloading(downloading), vec![Command::Qualify(sha)])
}

fn downloading_qualify_passed(downloading: Downloading, sha: Sha) -> (Phase, Vec<Command>) {
    let is_stale = sha != downloading.target;
    if is_stale {
        return unchanged(Phase::Downloading(downloading));
    }
    let staged = Phase::Staged(Staged {
        current: downloading.current,
        previous: downloading.previous,
        pinned_sequence: downloading.pinned_sequence,
        staged: downloading.target,
        sequence: downloading.sequence,
        display: downloading.display.clone(),
        channel: downloading.channel.clone(),
        asked: downloading.asked,
    });
    let keep = [downloading.current, downloading.target]
        .into_iter()
        .chain(downloading.previous)
        .collect();
    let banner = UpdateBanner::Ready {
        staged: downloading.target,
        display: downloading.display,
    };
    let commands = vec![
        Command::Persist(staged.clone()),
        Command::Gc { keep },
        Command::Banner(banner),
    ];
    (staged, commands)
}

fn downloading_qualify_failed(
    downloading: Downloading,
    sha: Sha,
    reason: String,
) -> (Phase, Vec<Command>) {
    let is_stale = sha != downloading.target;
    if is_stale {
        return unchanged(Phase::Downloading(downloading));
    }
    let refused = RefusedRelease {
        release: sha,
        display: downloading.display.clone(),
        reason,
    };
    stay_without(before_the_offer(&downloading), refused)
}

fn stay_without(idle: Idle, refused: RefusedRelease) -> (Phase, Vec<Command>) {
    let keep = std::iter::once(idle.current).chain(idle.previous).collect();
    let idle = Phase::Idle(Idle {
        refused: Some(refused.clone()),
        ..idle
    });
    let commands = vec![
        Command::Persist(idle.clone()),
        Command::Gc { keep },
        Command::Banner(UpdateBanner::ReleaseRefused(refused)),
    ];
    (idle, commands)
}

fn downloading_verify_refused(
    downloading: Downloading,
    sha: Sha,
    reason: String,
) -> (Phase, Vec<Command>) {
    let is_stale = sha != downloading.target;
    if is_stale {
        return unchanged(Phase::Downloading(downloading));
    }
    let banner = UpdateBanner::VerifyRefused {
        target: sha,
        reason,
    };
    abandon_download(downloading, banner)
}

fn downloading_channel_changed(downloading: Downloading) -> (Phase, Vec<Command>) {
    let idle = before_the_offer(&downloading);
    let keep = std::iter::once(idle.current).chain(idle.previous).collect();
    let commands = vec![
        Command::Persist(Phase::Idle(idle.clone())),
        Command::Gc { keep },
    ];
    (Phase::Idle(idle), commands)
}

fn downloading_automatic_off(downloading: Downloading) -> (Phase, Vec<Command>) {
    match downloading.asked {
        true => unchanged(Phase::Downloading(downloading)),
        false => downloading_channel_changed(downloading),
    }
}

fn abandon_download(downloading: Downloading, banner: UpdateBanner) -> (Phase, Vec<Command>) {
    let idle = Phase::Idle(before_the_offer(&downloading));
    (
        idle.clone(),
        vec![Command::Persist(idle), Command::Banner(banner)],
    )
}

fn staged_boot(staged: Staged) -> (Phase, Vec<Command>) {
    persist_then_flip_and_exec(Swapping {
        from: staged.current,
        to: staged.staged,
        pinned_sequence: staged.pinned_sequence,
        previous: staged.previous,
        sequence: Some(staged.sequence),
        rolls_back: false,
        display: staged.display,
    })
}

fn staged_tick(staged: Staged) -> (Phase, Vec<Command>) {
    (Phase::Staged(staged), vec![Command::Fetch])
}

fn staged_manifest_fetched(
    staged: Staged,
    result: Result<VerifiedManifest, Refusal>,
    take: Take,
) -> (Phase, Vec<Command>) {
    match result {
        Ok(verified) => staged_offer(staged, verified, take),
        Err(refusal) => banner_only(Phase::Staged(staged), UpdateBanner::Refused(refusal)),
    }
}

fn staged_offer(staged: Staged, verified: VerifiedManifest, take: Take) -> (Phase, Vec<Command>) {
    let supersedes = verified.manifest.sequence > staged.sequence && take != Take::Nothing;
    if !supersedes {
        return unchanged(Phase::Staged(staged));
    }
    let (idle, mut commands) = persist_idle_before_collecting_staged_release(staged);
    let (phase, offer) = idle_offer(idle, verified, take);
    commands.extend(offer);
    (phase, commands)
}

fn staged_channel_changed(staged: Staged) -> (Phase, Vec<Command>) {
    let (idle, commands) = persist_idle_before_collecting_staged_release(staged);
    (Phase::Idle(idle), commands)
}

fn staged_automatic_off(staged: Staged) -> (Phase, Vec<Command>) {
    match staged.asked {
        true => unchanged(Phase::Staged(staged)),
        false => staged_channel_changed(staged),
    }
}

fn persist_idle_before_collecting_staged_release(staged: Staged) -> (Idle, Vec<Command>) {
    let idle = Idle {
        current: staged.current,
        previous: staged.previous,
        pinned_sequence: staged.pinned_sequence,
        refused: None,
    };
    let keep = std::iter::once(idle.current).chain(idle.previous).collect();
    let commands = vec![
        Command::Persist(Phase::Idle(idle.clone())),
        Command::Gc { keep },
    ];
    (idle, commands)
}

fn swapping_boot(swapping: Swapping) -> (Phase, Vec<Command>) {
    let resolve = Command::ResolveSwap {
        from: swapping.from,
        to: swapping.to,
    };
    (Phase::Swapping(swapping), vec![resolve])
}

fn swapping_resolved(swapping: Swapping, state: SwapState) -> (Phase, Vec<Command>) {
    let flip = Command::Flip {
        from: swapping.from,
        to: swapping.to,
    };
    let (flipped, finish) = persist_flipped_and_exec(swapping);
    match state {
        SwapState::Landed => (flipped, finish),
        SwapState::Untouched => {
            let commands = std::iter::once(flip).chain(finish).collect();
            (flipped, commands)
        }
    }
}

fn swapping_refused(swapping: Swapping, reason: String) -> (Phase, Vec<Command>) {
    if swapping.rolls_back {
        let pending = Phase::PendingHealthy(PendingHealthy {
            current: swapping.from,
            previous: swapping.to,
            boots: 1,
            pinned_sequence: swapping.pinned_sequence,
            display: swapping.display,
        });
        return (pending.clone(), vec![Command::Persist(pending)]);
    }
    let runs_on = Idle {
        current: swapping.from,
        previous: swapping.previous,
        pinned_sequence: swapping.pinned_sequence,
        refused: None,
    };
    let refused = RefusedRelease {
        release: swapping.to,
        display: swapping.display,
        reason,
    };
    stay_without(runs_on, refused)
}

fn pending_healthy_boot(pending: PendingHealthy) -> (Phase, Vec<Command>) {
    let first_boot_since_flip = pending.boots == 0;
    if first_boot_since_flip {
        let counted = Phase::PendingHealthy(PendingHealthy {
            boots: 1,
            ..pending
        });
        return (counted.clone(), vec![Command::Persist(counted)]);
    }
    pending_healthy_go_back(pending)
}

fn pending_healthy_go_back(pending: PendingHealthy) -> (Phase, Vec<Command>) {
    persist_then_flip_and_exec(Swapping {
        from: pending.current,
        to: pending.previous,
        pinned_sequence: pending.pinned_sequence,
        previous: None,
        sequence: None,
        rolls_back: true,
        display: pending.display,
    })
}

fn pending_healthy_tick(pending: PendingHealthy) -> (Phase, Vec<Command>) {
    let (idle, mut commands) = pending_healthy_came_up(pending);
    commands.push(Command::Fetch);
    (idle, commands)
}

fn pending_healthy_came_up(pending: PendingHealthy) -> (Phase, Vec<Command>) {
    let idle = Phase::Idle(Idle {
        current: pending.current,
        previous: Some(pending.previous),
        pinned_sequence: pending.pinned_sequence,
        refused: None,
    });
    let gc = Command::Gc {
        keep: vec![pending.current, pending.previous],
    };
    (idle.clone(), vec![Command::Persist(idle), gc])
}

fn rolled_back_tick(rolled_back: RolledBack) -> (Phase, Vec<Command>) {
    let (idle, mut commands) = rolled_back_dismiss(rolled_back);
    commands.push(Command::Fetch);
    (idle, commands)
}

fn rolled_back_dismiss(rolled_back: RolledBack) -> (Phase, Vec<Command>) {
    let idle = Phase::Idle(Idle {
        current: rolled_back.current,
        previous: None,
        pinned_sequence: rolled_back.pinned_sequence,
        refused: None,
    });
    let gc = Command::Gc {
        keep: vec![rolled_back.current],
    };
    (idle.clone(), vec![Command::Persist(idle), gc])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::testkit::sample;

    fn sha(name: &str) -> Sha {
        Sha::digest(name.as_bytes())
    }

    fn idle(current: &str, previous: Option<&str>, pinned_sequence: u64) -> Phase {
        Phase::Idle(Idle {
            current: sha(current),
            previous: previous.map(sha),
            pinned_sequence,
            refused: None,
        })
    }

    fn refusing(current: &str, previous: Option<&str>, release: &str, reason: &str) -> Phase {
        Phase::Idle(Idle {
            current: sha(current),
            previous: previous.map(sha),
            pinned_sequence: 17,
            refused: Some(refused_release(release, reason)),
        })
    }

    fn refused_release(release: &str, reason: &str) -> RefusedRelease {
        RefusedRelease {
            release: sha(release),
            display: "0.1.0+b".into(),
            reason: reason.into(),
        }
    }

    fn downloading(target: &str, sequence: u64) -> Downloading {
        Downloading {
            current: sha("a"),
            previous: Some(sha("z")),
            pinned_sequence: 17,
            target: sha(target),
            size: 42,
            sequence,
            display: "0.1.0+b".into(),
            channel: "stable".into(),
            asked: false,
        }
    }

    fn staged(current: &str, staged: &str) -> Staged {
        Staged {
            current: sha(current),
            previous: Some(sha("z")),
            pinned_sequence: 17,
            staged: sha(staged),
            sequence: 18,
            display: "0.1.0+b".into(),
            channel: "stable".into(),
            asked: false,
        }
    }

    fn asked(current: &str, staged_sha: &str) -> Phase {
        Phase::Staged(Staged {
            asked: true,
            ..staged(current, staged_sha)
        })
    }

    fn swapping(from: &str, to: &str) -> Swapping {
        Swapping {
            from: sha(from),
            to: sha(to),
            pinned_sequence: 17,
            previous: Some(sha("z")),
            sequence: Some(18),
            rolls_back: false,
            display: format!("0.1.0+{to}"),
        }
    }

    fn swapping_back(from: &str, to: &str) -> Swapping {
        Swapping {
            from: sha(from),
            to: sha(to),
            pinned_sequence: 18,
            previous: None,
            sequence: None,
            rolls_back: true,
            display: format!("0.1.0+{from}"),
        }
    }

    fn pending(current: &str, previous: &str, boots: u8) -> Phase {
        Phase::PendingHealthy(PendingHealthy {
            current: sha(current),
            previous: sha(previous),
            boots,
            pinned_sequence: 18,
            display: format!("0.1.0+{current}"),
        })
    }

    fn rolled_back(current: &str, failed: &str) -> Phase {
        Phase::RolledBack(RolledBack {
            current: sha(current),
            failed: sha(failed),
            reason: RollbackReason::NeverRendered,
            pinned_sequence: 18,
            display: format!("0.1.0+{failed}"),
        })
    }

    fn automatically_fetched_manifest(sequence: u64, platform_key: &str, artifact: &str) -> Event {
        fetched_taking(Take::Automatic, sequence, platform_key, artifact)
    }

    fn fetched_taking(take: Take, sequence: u64, platform_key: &str, artifact: &str) -> Event {
        let manifest = sample(sequence, platform_key, sha(artifact));
        Event::ManifestFetched {
            result: Ok(VerifiedManifest { manifest }),
            take,
        }
    }

    #[test]
    fn a_download_asks_for_the_url_its_manifest_signs() {
        let mut manifest = sample(18, &Platform::HOST.key(), sha("b"));
        let url = "https://mirror.invalid/b.tar.gz".to_string();
        manifest
            .artifacts
            .get_mut(&Platform::HOST.key())
            .unwrap()
            .url = Some(url.clone());
        let fetched = Event::ManifestFetched {
            result: Ok(VerifiedManifest {
                manifest: manifest.sealed(),
            }),
            take: Take::Automatic,
        };
        let (_, commands) = step(idle("a", Some("z"), 17), fetched);
        assert_eq!(
            commands.last(),
            Some(&Command::Download {
                sha: sha("b"),
                size: 42,
                url: Some(url)
            })
        );
    }

    fn refused_manifest() -> Event {
        Event::ManifestFetched {
            result: Err(Refusal::BadSignature),
            take: Take::Automatic,
        }
    }

    fn flip_commands(swapping: Swapping, flipped: Phase) -> (Phase, Vec<Command>) {
        let (from, to) = (swapping.from, swapping.to);
        let commands = vec![
            Command::Persist(Phase::Swapping(swapping)),
            Command::Flip { from, to },
            Command::Persist(flipped.clone()),
            Command::Exec(to),
        ];
        (flipped, commands)
    }

    fn stays_without(reason: &str) -> (Phase, Vec<Command>) {
        let idle = refusing("a", Some("z"), "b", reason);
        let commands = vec![
            Command::Persist(idle.clone()),
            Command::Gc {
                keep: vec![sha("a"), sha("z")],
            },
            Command::Banner(UpdateBanner::ReleaseRefused(refused_release("b", reason))),
        ];
        (idle, commands)
    }

    struct Case {
        name: &'static str,
        phase: Phase,
        event: Event,
        expect: (Phase, Vec<Command>),
    }

    fn host() -> String {
        Platform::HOST.key()
    }

    fn table() -> Vec<Case> {
        let staged_ready = Phase::Staged(Staged {
            current: sha("a"),
            previous: Some(sha("z")),
            pinned_sequence: 17,
            staged: sha("b"),
            sequence: 18,
            display: "0.1.0+b".into(),
            channel: "stable".into(),
            asked: false,
        });
        let accepted = Downloading {
            current: sha("a"),
            previous: Some(sha("z")),
            pinned_sequence: 17,
            target: sha("b"),
            size: 42,
            sequence: 18,
            display: "0.1.0+9d71b254".into(),
            channel: "stable".into(),
            asked: false,
        };
        let asked_for = Downloading {
            asked: true,
            ..accepted.clone()
        };
        vec![
            Case {
                name: "idle tick fetches",
                phase: idle("a", None, 17),
                event: Event::Tick,
                expect: (idle("a", None, 17), vec![Command::Fetch]),
            },
            Case {
                name: "idle newer manifest downloads",
                phase: idle("a", Some("z"), 17),
                event: automatically_fetched_manifest(18, &host(), "b"),
                expect: (
                    Phase::Downloading(accepted.clone()),
                    vec![
                        Command::Persist(Phase::Downloading(accepted.clone())),
                        Command::Download {
                            sha: sha("b"),
                            size: 42,
                            url: None,
                        },
                    ],
                ),
            },
            Case {
                name: "idle equal sequence is the release installed from its archive's directory",
                phase: idle("binary", None, 18),
                event: automatically_fetched_manifest(18, &host(), "b"),
                expect: (
                    idle("binary", None, 18),
                    vec![Command::Banner(UpdateBanner::UpToDate)],
                ),
            },
            Case {
                name: "idle equal sequence after a rollback is not downloaded again",
                phase: idle("a", Some("b"), 18),
                event: automatically_fetched_manifest(18, &host(), "b"),
                expect: (
                    idle("a", Some("b"), 18),
                    vec![Command::Banner(UpdateBanner::UpToDate)],
                ),
            },
            Case {
                name: "idle lower sequence is a downgrade",
                phase: idle("a", None, 17),
                event: automatically_fetched_manifest(16, &host(), "b"),
                expect: (
                    idle("a", None, 17),
                    vec![Command::Banner(UpdateBanner::Refused(
                        Refusal::SequenceNotNewer,
                    ))],
                ),
            },
            Case {
                name: "idle manifest without this platform",
                phase: idle("a", None, 17),
                event: automatically_fetched_manifest(18, "plan9-mips", "b"),
                expect: (
                    idle("a", None, 17),
                    vec![Command::Banner(UpdateBanner::Refused(
                        Refusal::NoArtifactForPlatform,
                    ))],
                ),
            },
            Case {
                name: "idle manifest naming what runs is up to date",
                phase: idle("a", None, 17),
                event: automatically_fetched_manifest(18, &host(), "a"),
                expect: (
                    idle("a", None, 17),
                    vec![Command::Banner(UpdateBanner::UpToDate)],
                ),
            },
            Case {
                name: "idle refused manifest is a banner",
                phase: idle("a", None, 17),
                event: refused_manifest(),
                expect: (
                    idle("a", None, 17),
                    vec![Command::Banner(UpdateBanner::Refused(
                        Refusal::BadSignature,
                    ))],
                ),
            },
            Case {
                name: "idle boot runs current by the executor rule",
                phase: idle("a", None, 17),
                event: Event::Boot,
                expect: (idle("a", None, 17), vec![]),
            },
            Case {
                name: "idle came up is nothing",
                phase: idle("a", None, 17),
                event: Event::CameUp,
                expect: (idle("a", None, 17), vec![]),
            },
            Case {
                name: "a release refused before is not taken by a check",
                phase: refusing("a", Some("z"), "b", "qualify_exit_3"),
                event: automatically_fetched_manifest(18, &host(), "b"),
                expect: (
                    refusing("a", Some("z"), "b", "qualify_exit_3"),
                    vec![Command::Banner(UpdateBanner::ReleaseRefused(
                        refused_release("b", "qualify_exit_3"),
                    ))],
                ),
            },
            Case {
                name: "a release refused before is taken when the person asks",
                phase: refusing("a", Some("z"), "b", "qualify_exit_3"),
                event: fetched_taking(Take::Asked, 18, &host(), "b"),
                expect: (
                    Phase::Downloading(asked_for.clone()),
                    vec![
                        Command::Persist(Phase::Downloading(asked_for.clone())),
                        Command::Download {
                            sha: sha("b"),
                            size: 42,
                            url: None,
                        },
                    ],
                ),
            },
            Case {
                name: "the release after a refused one is taken",
                phase: refusing("a", Some("z"), "q", "qualify_exit_3"),
                event: automatically_fetched_manifest(18, &host(), "b"),
                expect: (
                    Phase::Downloading(accepted.clone()),
                    vec![
                        Command::Persist(Phase::Downloading(accepted.clone())),
                        Command::Download {
                            sha: sha("b"),
                            size: 42,
                            url: None,
                        },
                    ],
                ),
            },
            Case {
                name: "downloading finished verifies",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::DownloadFinished { sha: sha("b") },
                expect: (
                    Phase::Downloading(downloading("b", 18)),
                    vec![Command::Verify(sha("b"))],
                ),
            },
            Case {
                name: "downloading finished for another sha is stale",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::DownloadFinished { sha: sha("q") },
                expect: (Phase::Downloading(downloading("b", 18)), vec![]),
            },
            Case {
                name: "downloading failed returns to idle without advancing the pin",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::DownloadFailed {
                    sha: sha("b"),
                    reason: "http_503".into(),
                },
                expect: (
                    idle("a", Some("z"), 17),
                    vec![
                        Command::Persist(idle("a", Some("z"), 17)),
                        Command::Banner(UpdateBanner::DownloadFailed {
                            target: sha("b"),
                            reason: "http_503".into(),
                        }),
                    ],
                ),
            },
            Case {
                name: "downloading verified tries the release out",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::Verified(sha("b")),
                expect: (
                    Phase::Downloading(downloading("b", 18)),
                    vec![Command::Qualify(sha("b"))],
                ),
            },
            Case {
                name: "a downloaded release that fails its self-check is refused, the pin kept",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::QualifyFailed {
                    sha: sha("b"),
                    reason: "qualify_exit_3".into(),
                },
                expect: stays_without("qualify_exit_3"),
            },
            Case {
                name: "a self-check of another release is stale",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::QualifyPassed(sha("q")),
                expect: (Phase::Downloading(downloading("b", 18)), vec![]),
            },
            Case {
                name: "a failed self-check of another release is stale",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::QualifyFailed {
                    sha: sha("q"),
                    reason: "qualify_exit_3".into(),
                },
                expect: (Phase::Downloading(downloading("b", 18)), vec![]),
            },
            Case {
                name: "a downloaded release that answers its self-check is staged, its partial collected, the pin kept for the flip",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::QualifyPassed(sha("b")),
                expect: (
                    staged_ready.clone(),
                    vec![
                        Command::Persist(staged_ready.clone()),
                        Command::Gc {
                            keep: vec![sha("a"), sha("b"), sha("z")],
                        },
                        Command::Banner(UpdateBanner::Ready {
                            staged: sha("b"),
                            display: "0.1.0+b".into(),
                        }),
                    ],
                ),
            },
            Case {
                name: "downloading verify refused returns to idle",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::VerifyRefused {
                    sha: sha("b"),
                    reason: "sha256_mismatch".into(),
                },
                expect: (
                    idle("a", Some("z"), 17),
                    vec![
                        Command::Persist(idle("a", Some("z"), 17)),
                        Command::Banner(UpdateBanner::VerifyRefused {
                            target: sha("b"),
                            reason: "sha256_mismatch".into(),
                        }),
                    ],
                ),
            },
            Case {
                name: "downloading boot abandons the download",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::Boot,
                expect: (
                    idle("a", Some("z"), 17),
                    vec![Command::Persist(idle("a", Some("z"), 17))],
                ),
            },
            Case {
                name: "a check due while downloading starts over",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::Tick,
                expect: (
                    idle("a", Some("z"), 17),
                    vec![Command::Persist(idle("a", Some("z"), 17)), Command::Fetch],
                ),
            },
            Case {
                name: "staged boot flips crash-safely, the pin adopted as it lands",
                phase: Phase::Staged(staged("a", "b")),
                event: Event::Boot,
                expect: flip_commands(swapping("a", "b"), pending("b", "a", 0)),
            },
            Case {
                name: "staged tick fetches",
                phase: Phase::Staged(staged("a", "b")),
                event: Event::Tick,
                expect: (Phase::Staged(staged("a", "b")), vec![Command::Fetch]),
            },
            Case {
                name: "staged newer manifest discards the staged release and downloads",
                phase: Phase::Staged(staged("a", "b")),
                event: automatically_fetched_manifest(19, &host(), "c"),
                expect: (
                    Phase::Downloading(Downloading {
                        target: sha("c"),
                        sequence: 19,
                        ..accepted.clone()
                    }),
                    vec![
                        Command::Persist(idle("a", Some("z"), 17)),
                        Command::Gc {
                            keep: vec![sha("a"), sha("z")],
                        },
                        Command::Persist(Phase::Downloading(Downloading {
                            target: sha("c"),
                            sequence: 19,
                            ..accepted.clone()
                        })),
                        Command::Download {
                            sha: sha("c"),
                            size: 42,
                            url: None,
                        },
                    ],
                ),
            },
            Case {
                name: "staged newer manifest naming what runs discards the staged release",
                phase: Phase::Staged(staged("a", "b")),
                event: automatically_fetched_manifest(19, &host(), "a"),
                expect: (
                    idle("a", Some("z"), 17),
                    vec![
                        Command::Persist(idle("a", Some("z"), 17)),
                        Command::Gc {
                            keep: vec![sha("a"), sha("z")],
                        },
                        Command::Banner(UpdateBanner::UpToDate),
                    ],
                ),
            },
            Case {
                name: "staged same sequence downloads nothing and repeats no banner",
                phase: Phase::Staged(staged("a", "b")),
                event: automatically_fetched_manifest(18, &host(), "b"),
                expect: (Phase::Staged(staged("a", "b")), vec![]),
            },
            Case {
                name: "staged lower sequence changes nothing and repeats no banner",
                phase: Phase::Staged(staged("a", "b")),
                event: automatically_fetched_manifest(17, &host(), "c"),
                expect: (Phase::Staged(staged("a", "b")), vec![]),
            },
            Case {
                name: "staged refused manifest is a banner",
                phase: Phase::Staged(staged("a", "b")),
                event: refused_manifest(),
                expect: (
                    Phase::Staged(staged("a", "b")),
                    vec![Command::Banner(UpdateBanner::Refused(
                        Refusal::BadSignature,
                    ))],
                ),
            },
            Case {
                name: "swapping boot asks which side landed",
                phase: Phase::Swapping(swapping("a", "b")),
                event: Event::Boot,
                expect: (
                    Phase::Swapping(swapping("a", "b")),
                    vec![Command::ResolveSwap {
                        from: sha("a"),
                        to: sha("b"),
                    }],
                ),
            },
            Case {
                name: "swapping landed finishes without flipping again",
                phase: Phase::Swapping(swapping("a", "b")),
                event: Event::SwapResolved(SwapState::Landed),
                expect: (
                    pending("b", "a", 0),
                    vec![
                        Command::Persist(pending("b", "a", 0)),
                        Command::Exec(sha("b")),
                    ],
                ),
            },
            Case {
                name: "swapping untouched flips then finishes",
                phase: Phase::Swapping(swapping("a", "b")),
                event: Event::SwapResolved(SwapState::Untouched),
                expect: (
                    pending("b", "a", 0),
                    vec![
                        Command::Flip {
                            from: sha("a"),
                            to: sha("b"),
                        },
                        Command::Persist(pending("b", "a", 0)),
                        Command::Exec(sha("b")),
                    ],
                ),
            },
            Case {
                name: "a refused flip stays on what runs, the pin not adopted",
                phase: Phase::Swapping(swapping("a", "b")),
                event: Event::SwapRefused {
                    reason: "flip_failed".into(),
                },
                expect: stays_without("flip_failed"),
            },
            Case {
                name: "a swap back that landed is the rollback it was",
                phase: Phase::Swapping(swapping_back("b", "a")),
                event: Event::SwapResolved(SwapState::Landed),
                expect: (
                    rolled_back("a", "b"),
                    vec![
                        Command::Persist(rolled_back("a", "b")),
                        Command::Exec(sha("a")),
                    ],
                ),
            },
            Case {
                name: "a refused swap back is tried again at the next start",
                phase: Phase::Swapping(swapping_back("b", "a")),
                event: Event::SwapRefused {
                    reason: "flip_failed".into(),
                },
                expect: (
                    pending("b", "a", 1),
                    vec![Command::Persist(pending("b", "a", 1))],
                ),
            },
            Case {
                name: "pending first boot, the exec'd image's own, counts",
                phase: pending("b", "a", 0),
                event: Event::Boot,
                expect: (
                    pending("b", "a", 1),
                    vec![Command::Persist(pending("b", "a", 1))],
                ),
            },
            Case {
                name: "pending boot after that rolls back crash-safely",
                phase: pending("b", "a", 1),
                event: Event::Boot,
                expect: flip_commands(swapping_back("b", "a"), rolled_back("a", "b")),
            },
            Case {
                name: "a flipped release that cannot be started is rolled back at once",
                phase: pending("b", "a", 0),
                event: Event::StartRefused,
                expect: flip_commands(swapping_back("b", "a"), rolled_back("a", "b")),
            },
            Case {
                name: "pending came up is healthy and collects garbage",
                phase: pending("b", "a", 1),
                event: Event::CameUp,
                expect: (
                    idle("b", Some("a"), 18),
                    vec![
                        Command::Persist(idle("b", Some("a"), 18)),
                        Command::Gc {
                            keep: vec![sha("b"), sha("a")],
                        },
                    ],
                ),
            },
            Case {
                name: "a check of a release that came up settles it, then fetches",
                phase: pending("b", "a", 1),
                event: Event::Tick,
                expect: (
                    idle("b", Some("a"), 18),
                    vec![
                        Command::Persist(idle("b", Some("a"), 18)),
                        Command::Gc {
                            keep: vec![sha("b"), sha("a")],
                        },
                        Command::Fetch,
                    ],
                ),
            },
            Case {
                name: "a check settles a rollback nobody dismissed, then fetches",
                phase: rolled_back("a", "b"),
                event: Event::Tick,
                expect: (
                    idle("a", None, 18),
                    vec![
                        Command::Persist(idle("a", None, 18)),
                        Command::Gc {
                            keep: vec![sha("a")],
                        },
                        Command::Fetch,
                    ],
                ),
            },
            Case {
                name: "a phase that was not saved is said and changes nothing",
                phase: pending("b", "a", 1),
                event: Event::NotSaved {
                    reason: "state_write_failed".into(),
                },
                expect: (
                    pending("b", "a", 1),
                    vec![Command::Banner(UpdateBanner::NotSaved {
                        reason: "state_write_failed".into(),
                    })],
                ),
            },
            Case {
                name: "rolled back dismiss keeps only what runs and collects the rest",
                phase: rolled_back("a", "b"),
                event: Event::DismissRollbackNotice,
                expect: (
                    idle("a", None, 18),
                    vec![
                        Command::Persist(idle("a", None, 18)),
                        Command::Gc {
                            keep: vec![sha("a")],
                        },
                    ],
                ),
            },
            Case {
                name: "rolled back boot runs current by the executor rule",
                phase: rolled_back("a", "b"),
                event: Event::Boot,
                expect: (rolled_back("a", "b"), vec![]),
            },
            Case {
                name: "rolled back came up keeps the notice",
                phase: rolled_back("a", "b"),
                event: Event::CameUp,
                expect: (rolled_back("a", "b"), vec![]),
            },
            Case {
                name: "a switch while idle changes nothing: the next check asks the new channel",
                phase: idle("a", Some("z"), 17),
                event: Event::ChannelChanged,
                expect: (idle("a", Some("z"), 17), vec![]),
            },
            Case {
                name: "a switch mid-download drops the old channel's offer",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::ChannelChanged,
                expect: (
                    idle("a", Some("z"), 17),
                    vec![
                        Command::Persist(idle("a", Some("z"), 17)),
                        Command::Gc {
                            keep: vec![sha("a"), sha("z")],
                        },
                    ],
                ),
            },
            Case {
                name: "a switch drops the old channel's staged release, the pin kept",
                phase: Phase::Staged(staged("a", "b")),
                event: Event::ChannelChanged,
                expect: (
                    idle("a", Some("z"), 17),
                    vec![
                        Command::Persist(idle("a", Some("z"), 17)),
                        Command::Gc {
                            keep: vec![sha("a"), sha("z")],
                        },
                    ],
                ),
            },
            Case {
                name: "a switch leaves a flip that has not come up alone",
                phase: pending("b", "a", 1),
                event: Event::ChannelChanged,
                expect: (pending("b", "a", 1), vec![]),
            },
            Case {
                name: "off, a newer release is named and nothing is downloaded",
                phase: idle("a", Some("z"), 17),
                event: fetched_taking(Take::Nothing, 18, &host(), "b"),
                expect: (
                    idle("a", Some("z"), 17),
                    vec![Command::Banner(UpdateBanner::Available {
                        offered: sha("b"),
                        display: accepted.display.clone(),
                        size: accepted.size,
                    })],
                ),
            },
            Case {
                name: "off, the release that runs is up to date",
                phase: idle("a", None, 17),
                event: fetched_taking(Take::Nothing, 18, &host(), "a"),
                expect: (
                    idle("a", None, 17),
                    vec![Command::Banner(UpdateBanner::UpToDate)],
                ),
            },
            Case {
                name: "update now downloads the newer release, asked for",
                phase: idle("a", Some("z"), 17),
                event: fetched_taking(Take::Asked, 18, &host(), "b"),
                expect: (
                    Phase::Downloading(asked_for.clone()),
                    vec![
                        Command::Persist(Phase::Downloading(asked_for.clone())),
                        Command::Download {
                            sha: sha("b"),
                            size: 42,
                            url: None,
                        },
                    ],
                ),
            },
            Case {
                name: "an asked download is staged asked for",
                phase: Phase::Downloading(Downloading {
                    asked: true,
                    ..downloading("b", 18)
                }),
                event: Event::QualifyPassed(sha("b")),
                expect: (
                    asked("a", "b"),
                    vec![
                        Command::Persist(asked("a", "b")),
                        Command::Gc {
                            keep: vec![sha("a"), sha("b"), sha("z")],
                        },
                        Command::Banner(UpdateBanner::Ready {
                            staged: sha("b"),
                            display: "0.1.0+b".into(),
                        }),
                    ],
                ),
            },
            Case {
                name: "off, a newer release does not supersede the one the person asked for",
                phase: asked("a", "b"),
                event: fetched_taking(Take::Nothing, 19, &host(), "c"),
                expect: (asked("a", "b"), vec![]),
            },
            Case {
                name: "off drops a release the updater staged on its own",
                phase: Phase::Staged(staged("a", "b")),
                event: Event::AutomaticOff,
                expect: (
                    idle("a", Some("z"), 17),
                    vec![
                        Command::Persist(idle("a", Some("z"), 17)),
                        Command::Gc {
                            keep: vec![sha("a"), sha("z")],
                        },
                    ],
                ),
            },
            Case {
                name: "off keeps a release the person asked for",
                phase: asked("a", "b"),
                event: Event::AutomaticOff,
                expect: (asked("a", "b"), vec![]),
            },
            Case {
                name: "off drops a download the updater started on its own",
                phase: Phase::Downloading(downloading("b", 18)),
                event: Event::AutomaticOff,
                expect: (
                    idle("a", Some("z"), 17),
                    vec![
                        Command::Persist(idle("a", Some("z"), 17)),
                        Command::Gc {
                            keep: vec![sha("a"), sha("z")],
                        },
                    ],
                ),
            },
            Case {
                name: "off keeps a download the person asked for",
                phase: Phase::Downloading(asked_for.clone()),
                event: Event::AutomaticOff,
                expect: (Phase::Downloading(asked_for.clone()), vec![]),
            },
            Case {
                name: "off while idle changes nothing",
                phase: idle("a", Some("z"), 17),
                event: Event::AutomaticOff,
                expect: (idle("a", Some("z"), 17), vec![]),
            },
        ]
    }

    #[test]
    fn transitions() {
        for case in table() {
            let got = step(case.phase, case.event);
            assert_eq!(got, case.expect, "{}", case.name);
        }
    }

    #[test]
    fn the_phase_is_the_last_one_persisted_or_the_one_before() {
        for case in table() {
            let before = case.phase.clone();
            let (phase, commands) = step(case.phase, case.event);
            let last_persisted = commands.iter().rev().find_map(|command| match command {
                Command::Persist(persisted) => Some(persisted),
                _ => None,
            });
            assert_eq!(&phase, last_persisted.unwrap_or(&before), "{}", case.name);
        }
    }

    #[test]
    fn flip_is_followed_by_exec() {
        for case in table() {
            let (_, commands) = step(case.phase, case.event);
            let flip_at = commands
                .iter()
                .position(|c| matches!(c, Command::Flip { .. }));
            let exec_at = commands.iter().position(|c| matches!(c, Command::Exec(_)));
            match (flip_at, exec_at) {
                (Some(flip), Some(exec)) => assert!(flip < exec, "{}", case.name),
                (Some(flip), None) => panic!("{}: flip at {flip} without exec", case.name),
                (None, Some(_)) | (None, None) => {}
            }
        }
    }

    #[test]
    fn a_flipped_release_that_never_comes_up_is_rolled_back_at_the_next_start() {
        let (flipped, commands) = step(Phase::Staged(staged("a", "b")), Event::Boot);
        assert_eq!(commands.last(), Some(&Command::Exec(sha("b"))));
        let (counted, commands) = step(flipped, Event::Boot);
        assert_eq!(counted, pending("b", "a", 1));
        assert!(
            !commands.iter().any(|c| matches!(c, Command::Exec(_))),
            "{commands:?}"
        );

        let (rolled, commands) = step(counted, Event::Boot);
        assert_eq!(rolled, rolled_back("a", "b"));
        assert_eq!(commands.last(), Some(&Command::Exec(sha("a"))));
        let (stays, commands) = step(rolled, Event::Boot);
        assert_eq!((stays, commands), (rolled_back("a", "b"), vec![]));

        let (healthy, commands) = step(pending("b", "a", 1), Event::CameUp);
        assert_eq!(healthy, idle("b", Some("a"), 18));
        assert_eq!(
            commands.last(),
            Some(&Command::Gc {
                keep: vec![sha("b"), sha("a")]
            })
        );
    }

    #[test]
    fn every_phase_event_pair_is_total_and_never_lowers_the_pin() {
        let phases = vec![
            idle("a", Some("z"), 17),
            Phase::Downloading(downloading("b", 18)),
            Phase::Staged(staged("a", "b")),
            asked("a", "b"),
            refusing("a", Some("z"), "b", "x"),
            Phase::Swapping(swapping("a", "b")),
            Phase::Swapping(swapping_back("b", "a")),
            pending("b", "a", 0),
            rolled_back("a", "b"),
        ];
        let events = vec![
            Event::Boot,
            Event::SwapResolved(SwapState::Landed),
            Event::SwapResolved(SwapState::Untouched),
            Event::SwapRefused { reason: "x".into() },
            Event::StartRefused,
            Event::NotSaved { reason: "x".into() },
            refused_manifest(),
            automatically_fetched_manifest(19, &host(), "c"),
            fetched_taking(Take::Nothing, 19, &host(), "c"),
            fetched_taking(Take::Asked, 19, &host(), "c"),
            Event::DownloadFinished { sha: sha("b") },
            Event::DownloadFailed {
                sha: sha("b"),
                reason: "x".into(),
            },
            Event::Verified(sha("b")),
            Event::VerifyRefused {
                sha: sha("b"),
                reason: "x".into(),
            },
            Event::QualifyPassed(sha("b")),
            Event::QualifyFailed {
                sha: sha("b"),
                reason: "x".into(),
            },
            Event::DismissRollbackNotice,
            Event::CameUp,
            Event::Tick,
            Event::ChannelChanged,
            Event::AutomaticOff,
        ];
        for phase in &phases {
            for event in &events {
                let (next, commands) = step(phase.clone(), event.clone());
                assert!(next.pinned_sequence() >= phase.pinned_sequence());
                assert!(commands.iter().all(|command| match command {
                    Command::Persist(saved) => saved.pinned_sequence() >= phase.pinned_sequence(),
                    _ => true,
                }));
            }
        }
    }

    #[test]
    fn step_is_one_match_with_no_wildcard_and_only_delegating_arms() {
        let source = include_str!("step.rs");
        let start = source.find("pub fn step(").expect("step is defined here");
        let body_start = start + source[start..].find('{').expect("a body");
        let body = &source[body_start..body_start + brace_span(&source[body_start..])];
        let code: String = body
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");

        assert_eq!(code.matches("match ").count(), 1, "one match in step");
        assert!(!code.contains("_ =>"), "no wildcard arm in step");
        assert!(!code.contains("if "), "no match guard or branch in step");
        for arm in code.split("=>").skip(1) {
            let target = arm.trim_start();
            let delegates =
                target.starts_with(|c: char| c.is_ascii_lowercase()) || target.starts_with("{\n");
            assert!(delegates, "arm body must be a single call: {target:.40}");
        }
    }

    fn brace_span(text: &str) -> usize {
        let mut depth = 0usize;
        for (index, character) in text.char_indices() {
            match character {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return index + 1;
                    }
                }
                _ => {}
            }
        }
        panic!("unbalanced braces");
    }
}
