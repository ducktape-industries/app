use super::*;
use ducktape_updater::{Downloading, Idle};

fn reading() -> Reading {
    Reading {
        phase: Phase::Idle(Idle {
            current: Sha::ZERO,
            previous: None,
            pinned_sequence: 1,
        }),
        channel: Channel::Stable,
        banner: None,
        rolled_back: None,
        checked: None,
    }
}

#[test]
fn offered_size_is_visible_only_for_the_accepted_channel() {
    let mut reading = reading();
    assert_eq!(
        Shown::of(
            Channel::Stable,
            false,
            &reading,
            ducktape_host::locale::Tongue::English
        )
        .download_size,
        None
    );
    reading.banner = Some(UpdateBanner::Available {
        offered: Sha::digest(b"archive"),
        display: "next".into(),
        size: 123_400_000,
    });
    let shown = Shown::of(
        Channel::Stable,
        false,
        &reading,
        ducktape_host::locale::Tongue::English,
    );
    assert_eq!(shown.download_size.as_deref(), Some("123.4 MB"));
    assert!(shown.update_now);
    assert_eq!(
        Shown::of(
            Channel::Development,
            false,
            &reading,
            ducktape_host::locale::Tongue::English
        )
        .download_size,
        None
    );
    reading.banner = Some(UpdateBanner::Refused(ManifestRefusal::SequenceNotNewer));
    assert_eq!(
        Shown::of(
            Channel::Stable,
            false,
            &reading,
            ducktape_host::locale::Tongue::English
        )
        .download_size,
        None
    );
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
        successor_key: None,
        asked: false,
    });
    for automatic in [false, true] {
        let shown = Shown::of(
            Channel::Stable,
            automatic,
            &reading,
            ducktape_host::locale::Tongue::English,
        );
        assert_eq!(shown.download_size.as_deref(), Some("1.2 GB"));
        assert_eq!(shown.status, "Downloading next");
        assert!(!shown.update_now);
        assert_eq!(
            shown.progress.map(|progress| progress.size),
            Some(1_250_000_000)
        );
    }
}

#[test]
fn a_download_reads_as_the_bytes_received_of_its_own_archive() {
    let mut reading = reading();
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
        successor_key: None,
        asked: true,
    });
    let read = |received| {
        progress(&reading, received, ducktape_host::locale::Tongue::English)
            .map(|progress| (progress.have, progress.said))
    };
    assert_eq!(read(None), Some((0, "0 bytes of 175.6 MB".into())));
    assert_eq!(
        read(Some((target, 45_000_000))),
        Some((45_000_000, "45.0 MB of 175.6 MB".into()))
    );
    assert_eq!(
        read(Some((Sha::digest(b"other"), 45_000_000))),
        Some((0, "0 bytes of 175.6 MB".into()))
    );
    assert_eq!(
        progress(
            &self::reading(),
            Some((target, 45_000_000)),
            ducktape_host::locale::Tongue::English
        ),
        None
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
        assert_eq!(
            download_size(Channel::Stable, &reading).as_deref(),
            Some(expected)
        );
    }
}
