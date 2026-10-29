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

#[cfg(feature = "web")]
#[test]
fn an_open_card_survives_its_frame_but_not_replacement_or_removal() {
    use super::super::{Pages, commands, key};
    use crate::render::plain_style;
    use view_wire as wire;

    let artifact = |link: &str| wire::Node::Artifact {
        id: wire::ElementIdWire::Name("card".into()),
        link: link.into(),
        style: plain_style(),
        open: false,
    };
    let first = artifact("duck://testnet-0a1b2c3d/files/one.html");
    let mut pages = Pages::default();
    commands::walk_authored_paths(&first, None, &mut Vec::new(), &mut |node, path| {
        pages.opened.extend(key(path, node));
    });
    assert_eq!(pages.opened.len(), 1);
    pages.retain(&first);
    assert_eq!(pages.opened.len(), 1);
    pages.retain(&artifact("duck://testnet-0a1b2c3d/files/two.html"));
    assert!(pages.opened.is_empty());
    commands::walk_authored_paths(&first, None, &mut Vec::new(), &mut |node, path| {
        pages.opened.extend(key(path, node));
    });
    pages.retain(&wire::Node::Space);
    assert!(pages.opened.is_empty());
}
