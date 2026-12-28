//! Card labels come from the artifact address, not an invented provider.

use super::{label, link_label};
use ducktape_locale::Tongue;

fn label_of(link: &str) -> (String, String) {
    let (name, source) = label(link, Tongue::ENGLISH);
    (name.into(), source.into())
}

#[test]
fn files_have_a_decoded_filename_and_actual_source() {
    assert_eq!(
        label_of("duck://testnet-0a1b2c3d/files/shared/My%20plan.html?revision=2#part"),
        ("My plan.html".into(), "Artifact · Files".into())
    );
    assert_eq!(
        label_of("duck://testnet-0a1b2c3d/documents/shared/report.htm"),
        ("report.htm".into(), "Artifact · Documents".into())
    );
}

#[test]
fn a_program_goes_by_its_own_name_without_its_owners() {
    let page = "duck://testnet-0a1b2c3d/@acme-tools/files/shared/plan.html";
    assert_eq!(
        label_of(page),
        ("plan.html".into(), "Artifact · Files".into())
    );
    let linked = |link: &str| {
        let (name, source) = link_label(link);
        (String::from(name), String::from(source))
    };
    assert_eq!(linked(page), ("plan.html".into(), "Files".into()));
    assert_eq!(
        linked("duck://testnet-0a1b2c3d/@acme-tools/pages"),
        ("Pages".into(), "Pages".into())
    );
}

#[test]
fn a_zip_root_uses_the_archive_name() {
    assert_eq!(
        label_of("duck://testnet-0a1b2c3d/files/shared/site.zip/index.html"),
        ("site.zip".into(), "Artifact · Files".into())
    );
    assert_eq!(
        label_of("duck://testnet-0a1b2c3d/files/shared/site.zip/pages/index.html"),
        ("index.html".into(), "Artifact · Files".into())
    );
}

#[test]
fn unnamed_sources_do_not_turn_hashes_or_bad_links_into_titles() {
    let blob = format!("duck://testnet-0a1b2c3d/blobs/{}", "0a".repeat(32));
    assert_eq!(
        label_of(&blob),
        ("Artifact".into(), "Artifact · Blobs".into())
    );
    assert_eq!(
        label_of("not an artifact"),
        ("Artifact".into(), "Artifact".into())
    );
}

#[test]
fn an_artifact_with_no_name_of_its_own_is_said_in_the_readers_language() {
    let (name, source) = label("not an artifact", Tongue::brought("ko"));
    assert_eq!((name.as_str(), source.as_str()), ("아티팩트", "아티팩트"));
}
