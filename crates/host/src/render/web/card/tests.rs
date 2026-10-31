//! Card labels come from the artifact address, not an invented provider.

use super::label;

#[test]
fn files_have_a_decoded_filename_and_actual_source() {
    assert_eq!(
        label("duck://testnet-0a1b2c3d/files/shared/My%20plan.html?revision=2#part"),
        ("My plan.html".into(), "Artifact · files".into())
    );
    assert_eq!(
        label("duck://testnet-0a1b2c3d/documents/shared/report.htm"),
        ("report.htm".into(), "Artifact · documents".into())
    );
}

#[test]
fn a_zip_root_uses_the_archive_name() {
    assert_eq!(
        label("duck://testnet-0a1b2c3d/files/shared/site.zip/index.html"),
        ("site.zip".into(), "Artifact · files".into())
    );
    assert_eq!(
        label("duck://testnet-0a1b2c3d/files/shared/site.zip/pages/index.html"),
        ("index.html".into(), "Artifact · files".into())
    );
}

#[test]
fn unnamed_sources_do_not_turn_hashes_or_bad_links_into_titles() {
    assert_eq!(
        label("duck://testnet-0a1b2c3d/blobs/0123456789abcdef"),
        ("Artifact".into(), "Artifact · blobs".into())
    );
    assert_eq!(
        label("not an artifact"),
        ("Artifact".into(), "Artifact".into())
    );
}
