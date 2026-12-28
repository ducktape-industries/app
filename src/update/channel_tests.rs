use super::*;
use ducktape_updater::{Downloading, Idle};

fn reading() -> Reading {
    Reading {
        phase: Phase::Idle(Idle {
            current: Sha::ZERO,
            previous: None,
            pinned_sequence: 1,
            refused: None,
        }),
        channel: Channel::Stable,
        automatic: true,
        banner: None,
        rolled_back: None,
        checked: None,
        received: None,
        checking: false,
        switching: false,
    }
}

fn shown_in(reading: &Reading, automatic: bool) -> Shown {
    let reading = Reading {
        automatic,
        ..reading.clone()
    };
    Shown::of(&reading, ducktape_host::locale::Tongue::ENGLISH)
}

#[test]
fn the_size_of_an_offered_release_is_shown_while_it_is_offered() {
    let mut reading = reading();
    assert_eq!(shown_in(&reading, false).download_size, None);
    reading.banner = Some(UpdateBanner::Available {
        offered: Sha::digest(b"archive"),
        display: "next".into(),
        size: 123_400_000,
    });
    let shown = shown_in(&reading, false);
    assert_eq!(shown.download_size.as_deref(), Some("123.4 MB"));
    assert!(shown.update_now);
    reading.banner = Some(UpdateBanner::Refused(ManifestRefusal::SequenceNotNewer));
    assert_eq!(shown_in(&reading, false).download_size, None);
}

#[test]
fn downloading_shows_the_archive_total_for_manual_and_automatic_updates() {
    let mut reading = reading();
    reading.phase = Phase::Downloading(Downloading {
        current: Sha::ZERO,
        previous: None,
        pinned_sequence: 1,
        target: Sha::digest(b"archive"),
        size: 1_250_000_000,
        sequence: 2,
        display: "next".into(),
        channel: "stable".into(),
        asked: false,
    });
    reading.checking = true;
    for automatic in [false, true] {
        let shown = shown_in(&reading, automatic);
        assert_eq!(shown.download_size.as_deref(), Some("1.2 GB"));
        assert_eq!(shown.status, "Downloading next");
        assert!(!shown.update_now);
        assert_eq!(
            shown.progress.map(|progress| progress.size),
            Some(1_250_000_000)
        );
    }
    reading.checking = false;
    let cut_off = shown_in(&reading, true);
    assert_eq!(
        cut_off.status,
        "next came down in part: the next check goes on with it"
    );
    assert_eq!(cut_off.progress, None, "nobody downloads it");
}

#[test]
fn a_download_reads_as_the_bytes_received_of_its_own_archive() {
    let mut reading = reading();
    reading.checking = true;
    let target = Sha::digest(b"archive");
    reading.phase = Phase::Downloading(Downloading {
        current: Sha::ZERO,
        previous: None,
        pinned_sequence: 1,
        target,
        size: 175_600_000,
        sequence: 2,
        display: "next".into(),
        channel: "development".into(),
        asked: true,
    });
    let read = |received| {
        let reading = Reading {
            received,
            ..reading.clone()
        };
        progress(&reading, ducktape_host::locale::Tongue::ENGLISH)
            .map(|progress| (progress.have, progress.said))
    };
    assert_eq!(
        read(None),
        Some((
            0,
            ducktape_host::locale::Words::as_is("0 bytes of 175.6 MB")
        ))
    );
    assert_eq!(
        read(Some((target, 45_000_000))),
        Some((
            45_000_000,
            ducktape_host::locale::Words::as_is("45.0 MB of 175.6 MB")
        ))
    );
    assert_eq!(
        read(Some((Sha::digest(b"other"), 45_000_000))),
        Some((
            0,
            ducktape_host::locale::Words::as_is("0 bytes of 175.6 MB")
        ))
    );
}

#[test]
fn download_sizes_use_decimal_units_and_preserve_known_zero() {
    let mut reading = reading();
    for (size, expected) in [
        (0, "0 bytes"),
        (999, "999 bytes"),
        (1_000, "1.0 kB"),
        (1_000_000, "1.0 MB"),
        (1_000_000_000, "1.0 GB"),
    ] {
        reading.banner = Some(UpdateBanner::Available {
            offered: Sha::digest(b"archive"),
            display: "next".into(),
            size,
        });
        assert_eq!(download_size(&reading).as_deref(), Some(expected));
    }
}

#[test]
fn a_release_that_was_not_installed_says_why_and_can_be_asked_for_again() {
    let refused = RefusedRelease {
        release: Sha::digest(b"archive"),
        display: "next".into(),
        reason: "qualify_exit_3".into(),
    };
    let mut kept = reading();
    kept.phase = Phase::Idle(Idle {
        current: Sha::ZERO,
        previous: None,
        pinned_sequence: 1,
        refused: Some(refused.clone()),
    });
    let mut said = reading();
    said.banner = Some(UpdateBanner::ReleaseRefused(refused));
    for reading in [kept, said] {
        let shown = shown_in(&reading, true);
        assert_eq!(
            shown.status,
            "next was not installed (qualify_exit_3): this one keeps running"
        );
        assert!(shown.update_now);
    }
}

#[test]
fn a_stopped_updater_says_why_in_both_tongues() {
    for reason in [
        "install_root_not_writable",
        "another_release_installed",
        "persist_failed",
    ] {
        let english = stopped_words(reason, ducktape_host::locale::Tongue::ENGLISH);
        let korean = stopped_words(reason, ducktape_host::locale::Tongue::brought("ko"));
        assert!(!english.is_empty());
        assert_ne!(english, korean);
    }
    let said = stopped_words("persist_failed", ducktape_host::locale::Tongue::ENGLISH);
    assert!(said.contains("persist_failed"), "{said}");
}
