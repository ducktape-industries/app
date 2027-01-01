use super::*;
use crate::backend::blobs::tests::{Served, framed};

fn program() -> (BlobId, Vec<u8>, u64) {
    let name = VIEW_SECTION.as_bytes();
    let mut body = b"\0asm\x01\0\0\0".to_vec();
    body.extend_from_slice(&[0, (1 + name.len() + 4) as u8, name.len() as u8]);
    body.extend_from_slice(name);
    let offset = body.len() as u64;
    body.extend_from_slice(b"VIEW");
    let (code, framed) = framed(std::str::from_utf8(&body).unwrap());
    (code, framed, offset)
}

fn index(reader: &Components, code: BlobId, offset: u64, len: u64) {
    reader.layouts.lock().unwrap().insert(
        code,
        SectionLayout::Module(vec![programs::CodeSection {
            name: VIEW_SECTION.into(),
            offset,
            len,
        }]),
    );
}

#[tokio::test]
async fn trusted_sections_never_satisfy_verified_reads_and_are_authority_scoped() {
    let (code, bytes, offset) = program();
    let (node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let reader = Components::new(client.clone(), "trusted-cache-test", false);
    index(&reader, code, offset, 4);
    let bytes = reader
        .one(code, false, Component::View, |_, _| {})
        .await
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(&*bytes, b"VIEW");
    assert_eq!(
        node.ranges.lock().unwrap().as_slice(),
        &[vec![(code, offset, 4)]]
    );
    assert!(node.asked.lock().unwrap().is_empty());
    assert!(
        reader
            .one(code, true, Component::Face, |_, _| {})
            .await
            .unwrap()
            .is_none()
    );
    reader
        .one(code, false, Component::View, |_, _| {})
        .await
        .unwrap();
    assert_eq!(node.ranges.lock().unwrap().len(), 1);
    let path = reader
        .root
        .join(abi::hex(code.digest()))
        .join(format!("{}-{offset}-4", VIEW_SECTION));
    std::fs::write(path, b"EVIL").unwrap();
    let checked = Components::new(client.clone(), "trusted-cache-test", true);
    let bytes = checked
        .one(code, false, Component::View, |_, _| {})
        .await
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(&*bytes, b"VIEW");
    assert_eq!(node.asked.lock().unwrap().len(), 1);
    assert_ne!(
        reader.root,
        Components::new(client, "other-chain", false).root
    );
    assert_ne!(
        reader.root,
        Components::new(
            RpcClient::new("http://other-node"),
            "trusted-cache-test",
            false
        )
        .root
    );
}

#[tokio::test]
async fn a_cut_keeps_received_bytes_and_retries_only_the_missing_suffix() {
    let (code, bytes, offset) = program();
    let (node, client) = Served::serving(&[(code, bytes)], ("unused", code), true).await;
    let reader = Components::new(client, "resuming-sections-test", false);
    index(&reader, code, offset, 4);
    assert!(
        reader
            .one(code, false, Component::View, |_, _| {})
            .await
            .is_err()
    );
    let bytes = reader
        .one(code, false, Component::View, |_, _| {})
        .await
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(&*bytes, b"VIEW");
    assert_eq!(
        node.ranges.lock().unwrap().as_slice(),
        &[vec![(code, offset, 4)], vec![(code, offset + 2, 2)]]
    );
}

#[tokio::test]
async fn a_section_is_asked_for_once_the_read_that_was_to_bring_it_is_let_go() {
    let (code, bytes, offset) = program();
    let (node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let reader = Components::new(client, "let-go-sections-test", false);
    index(&reader, code, offset, 4);
    let section = programs::CodeSection {
        name: VIEW_SECTION.into(),
        offset,
        len: 4,
    };
    let path = reader.range(code, &section).path;
    let (brings, _fetch) = blobs::brought_or_joined(&path);
    let waits = std::sync::Arc::new(tokio::sync::Notify::new());
    let told = waits.clone();
    let hears = move |_, _| told.notify_one();
    let mut read = Box::pin(reader.one(code, false, Component::View, hears));
    tokio::select! {
        _ = &mut read => panic!("another read brings it"),
        () = waits.notified() => {}
    }
    assert!(node.ranges.lock().unwrap().is_empty());
    drop(brings);
    assert_eq!(&*read.await.unwrap().unwrap().0, b"VIEW");
    assert_eq!(node.ranges.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn absent_sections_and_invalid_ranges_do_not_download_programs() {
    let (code, bytes, offset) = program();
    let (node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let reader = Components::new(client, "section-metadata-test", false);
    reader
        .layouts
        .lock()
        .unwrap()
        .insert(code, SectionLayout::NoModule);
    assert!(
        reader
            .one(code, false, Component::View, |_, _| {})
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        reader
            .one(code, true, Component::Face, |_, _| {})
            .await
            .unwrap()
            .is_none()
    );
    index(&reader, code, u64::MAX, 4);
    assert!(
        reader
            .one(code, false, Component::View, |_, _| {})
            .await
            .is_err()
    );
    assert!(node.ranges.lock().unwrap().is_empty());
    assert!(node.asked.lock().unwrap().is_empty());
    index(&reader, code, offset, 0);
    assert!(
        reader
            .one(code, false, Component::View, |_, _| {})
            .await
            .unwrap()
            .unwrap()
            .0
            .is_empty()
    );
    assert_eq!(
        node.ranges.lock().unwrap().as_slice(),
        &[vec![(code, offset, 0)]]
    );
}

#[tokio::test]
async fn a_code_is_outlined_whole_where_the_index_or_the_node_does_not_say_enough() {
    let (code, bytes, offset) = program();
    let (node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let reader = Components::new(client, "outlined-whole-test", false);
    assert_eq!(reader.outline(&code).await, Ok(None), "not in the index");
    let section = reader.section(&code, VIEW_SECTION).await;
    assert!(matches!(section, Ok(None)), "not in the index");
    index(&reader, code, offset, 4);
    assert_eq!(reader.outline(&code).await, Ok(None), "no lifted manifest");
    let lifted = |name: &str| CodeSection {
        name: name.into(),
        offset,
        len: 4,
    };
    let both = [VIEW_SECTION, MANIFEST_SECTION].map(lifted);
    let layout = SectionLayout::Module(both.to_vec());
    reader.take_layouts([(code, layout)]);
    assert_eq!(reader.outline(&code).await, Ok(None), "no sizes said");
    assert!(node.asked.lock().unwrap().is_empty());
    assert!(node.ranges.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_codes_layout_outlives_an_index_without_it_and_goes_with_a_list_without_it() {
    let (code, bytes, offset) = program();
    let (_node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let reader = Components::new(client, "layouts-outlive-an-index", false);
    index(&reader, code, offset, 4);
    let newer = BlobId::Sha256([9; 32]);
    reader.take_layouts([(newer, SectionLayout::NoModule)]);
    let read = reader.one(code, false, Component::View, |_, _| {}).await;
    assert_eq!(&*read.unwrap().unwrap().0, b"VIEW");
    let listed = crate::backend::views::Kept {
        programs: vec![crate::backend::views::Program {
            name: "layouts-outlive-an-index".into(),
            code: newer,
            bare: false,
        }],
        roles: None,
        renames: Vec::new(),
    };
    reader.keep(listed, Default::default()).await;
    assert_eq!(
        reader
            .one(code, false, Component::Schema, |_, _| {})
            .await
            .err(),
        Some(Fetch::NotHeld),
        "code no list and no index names is what the node does not have"
    );
    let known = reader.layouts.lock().unwrap().clone();
    assert_eq!(known.into_keys().collect::<Vec<_>>(), [newer]);
}

#[tokio::test]
async fn what_a_read_ahead_did_not_bring_is_asked_of_the_node_by_the_next_read() {
    let (code, bytes, offset) = program();
    let (lacks_it, client) = Served::serving(&[], ("unused", code), false).await;
    let mut reader = Components::new(client, "failed-read-ahead", false);
    index(&reader, code, offset, 4);
    let twice = [(code, false), (code, false)];
    let ahead = reader.prefetch(&twice, Component::View).await;
    let failed = ahead[&(code, false)].as_ref().err();
    assert_eq!(failed, Some(&Fetch::NotHeld), "its caller is told");
    let asked = [vec![(code, offset, 4)]];
    assert_eq!(lacks_it.ranges.lock().unwrap().as_slice(), &asked);

    let (holds_it, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    reader.client = client;
    let read = reader.one(code, false, Component::View, |_, _| {}).await;
    assert_eq!(&*read.unwrap().unwrap().0, b"VIEW");
    let ahead = reader.prefetch(&twice, Component::View).await;
    assert!(ahead[&(code, false)].is_ok());
    assert_eq!(
        holds_it.ranges.lock().unwrap().as_slice(),
        &asked,
        "what came is kept"
    );
}

#[tokio::test]
async fn a_part_tells_how_much_of_it_is_here_and_waits_for_no_whole_blob_beside_it() {
    use noded_client::wire::route;
    use std::sync::Arc;
    let (code, bytes, offset) = program();
    let (alone, whole) = framed("a view whose blob holds nothing else");
    let _ = std::fs::remove_file(blobs::kept_path(&alone));
    let served = [(code, bytes), (alone, whole)];
    let (node, client) = Served::serving(&served, (route::BLOBS, alone), false).await;
    let reader = Components::new(client, "side-by-side", false);
    index(&reader, code, offset, 4);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = heard.clone();
    let mut came = Vec::new();
    let codes = [(alone, true), (code, false)];
    let read = reader.read(
        &codes,
        Component::View,
        move |of, now| hears.lock().unwrap().push((of, now)),
        |(read, _), _| {
            came.push(read);
            node.release.add_permits(1);
        },
    );
    read.await;
    assert_eq!(came, [code, alone]);
    let whole = Arrived {
        received: 4,
        total: Some(4),
    };
    let mut heard = heard.lock().unwrap().clone();
    heard.retain(|(of, _)| *of == code);
    assert_eq!(heard, [Arrived::default(), whole].map(|now| (code, now)));
}

struct LostHere;

impl Incoming for LostHere {
    fn write(
        self: Box<Self>,
        _: bytes::Bytes,
    ) -> rt::Fut<'static, std::io::Result<Box<dyn Incoming>>> {
        Box::pin(async { Err(std::io::Error::other("this device lost it")) })
    }

    fn is_kept(&self) -> bool {
        true
    }

    fn land(self: Box<Self>) -> rt::Fut<'static, std::io::Result<Blob>> {
        unreachable!("it took nothing")
    }
}

#[tokio::test]
async fn a_section_this_device_lost_takes_none_that_comes_after_it_along() {
    let (code, bytes, offset) = program();
    let (_node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let reader = Components::new(client, "one-of-two-lost", false);
    let section = CodeSection {
        name: VIEW_SECTION.into(),
        offset,
        len: 4,
    };
    let range = reader.range(code, &section);
    let both = [(code, offset, 4); 2];
    let mut stream = reader.client.blob_ranges_stream(&both).await.unwrap();
    let lost = arrived(
        &mut stream,
        &range,
        0,
        Box::new(LostHere),
        &Default::default(),
    )
    .await;
    assert!(matches!(lost, Ok(Err(Fetch::Unreadable(_)))));
    let (so_far, landing) = blobs::store().resume(&range.path, range.len).await;
    let next = arrived(&mut stream, &range, so_far, landing, &Default::default()).await;
    assert_eq!(&*next.unwrap().unwrap(), b"VIEW");
}

#[tokio::test]
async fn sections_survive_an_unavailable_cache_and_share_the_received_bytes() {
    let (code, bytes, offset) = program();
    let (node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let home = tempfile::tempdir().unwrap();
    let cache = home.path().join("cache");
    std::fs::write(&cache, b"not a directory").unwrap();
    let mut reader = Components::new(client.clone(), "unkept-sections", false);
    reader.root = cache.clone();
    index(&reader, code, offset, 4);
    reader.prefetch(&[(code, false)], Component::View).await;
    let (left, right) = futures::join!(
        reader.one(code, false, Component::View, |_, _| {}),
        reader.one(code, false, Component::View, |_, _| {})
    );
    for read in [left, right] {
        assert_eq!(&*read.unwrap().unwrap().0, b"VIEW");
    }
    assert_eq!(node.ranges.lock().unwrap().len(), 1);
    let mut other = Components::new(client.clone(), "unkept-sections", false);
    let mut another = Components::new(client, "unkept-sections", false);
    other.root = cache.clone();
    another.root = cache;
    for source in [&other, &another] {
        index(source, code, offset, 4);
    }
    let (left, right) = futures::join!(
        other.one(code, false, Component::View, |_, _| {}),
        another.one(code, false, Component::View, |_, _| {})
    );
    for read in [left, right] {
        assert_eq!(&*read.unwrap().unwrap().0, b"VIEW");
    }
    assert_eq!(node.ranges.lock().unwrap().len(), 2);
    assert!(node.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_section_survives_failure_to_publish_its_cache_file() {
    let (code, bytes, offset) = program();
    let (node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let reader = Components::new(client, "unpublished-section", false);
    index(&reader, code, offset, 4);
    let path = reader
        .root
        .join(abi::hex(code.digest()))
        .join(format!("{}-{offset}-4", VIEW_SECTION));
    std::fs::create_dir_all(&path).unwrap();
    let read = reader
        .one(code, false, Component::View, |_, _| {})
        .await
        .unwrap()
        .unwrap()
        .0;
    assert_eq!(&*read, b"VIEW");
    assert!(path.is_dir());
    assert_eq!(
        node.ranges.lock().unwrap().as_slice(),
        &[vec![(code, offset, 4)]]
    );
    assert!(node.asked.lock().unwrap().is_empty());
}

async fn told(reader: &Components, code: BlobId) -> (Vec<BlobId>, Vec<&'static str>) {
    let asked = std::sync::Arc::new(Mutex::new(Vec::new()));
    let asks = asked.clone();
    let mut from = Vec::new();
    reader
        .read(
            &[(code, false)],
            Component::View,
            move |code, now| {
                if now == Arrived::default() {
                    asks.lock().unwrap().push(code);
                }
            },
            |_, read| from.push(read.unwrap().unwrap().1),
        )
        .await;
    let asked = std::mem::take(&mut *asked.lock().unwrap());
    (asked, from)
}

#[tokio::test]
async fn only_a_section_the_disk_lacks_is_told_as_asked_of_the_node() {
    let (code, bytes, offset) = program();
    let (_node, client) = Served::serving(&[(code, bytes)], ("unused", code), false).await;
    let first = Components::new(client.clone(), "told-sections-test", false);
    let _ = std::fs::remove_dir_all(&first.root);
    index(&first, code, offset, 4);
    assert_eq!(told(&first, code).await, (vec![code], vec!["node"]));
    let view = Component::View;
    let read = first.one(code, false, view, |_, _| {}).await;
    assert!(read.unwrap().is_some());
    let told_as_a_fetch = "a read kept in memory was told as a fetch";
    let kept = first.one(code, false, view, move |_, _| panic!("{told_as_a_fetch}"));
    assert!(kept.await.unwrap().is_some());
    let again = Components::new(client, "told-sections-test", false);
    index(&again, code, offset, 4);
    let read = told(&again, code).await;
    let _ = std::fs::remove_dir_all(&again.root);
    assert_eq!(
        read,
        (Vec::new(), vec!["disk"]),
        "a disk read was told as a fetch"
    );
}

#[tokio::test]
async fn a_list_kept_with_no_faces_this_app_reads_is_still_taken_up() {
    let client = RpcClient::new("http://kept-with-no-faces");
    let reader = Components::new(client, "kept-with-no-faces", false);
    let listed = crate::backend::views::Kept {
        programs: Vec::new(),
        roles: None,
        renames: Vec::new(),
    };
    reader.keep(listed, Default::default()).await;
    assert!(reader.recall().await.is_some());
    assert!(reader.recall_faces().await.is_empty());
    std::fs::write(reader.root.join("faces"), b"another app's record").unwrap();
    assert!(reader.recall().await.is_some());
    assert!(reader.recall_faces().await.is_empty());
}

/// An app from before offices were told from the other roles kept one list, and found programs by their role there.
#[tokio::test]
async fn roles_kept_before_offices_were_told_apart_are_all_offices() {
    let client = RpcClient::new("http://kept-roles");
    let reader = Components::new(client, "kept-roles", false);
    let identity = (abi::role::IDENTITY, "identity");
    let offices = abi::Roles::from_iter([identity]);
    let every = abi::Roles::from_iter([identity, ("messaging", "conversations")]);
    let mut listed = crate::backend::views::Kept {
        programs: Vec::new(),
        roles: Some(crate::backend::views::Roles {
            every,
            offices: offices.clone(),
        }),
        renames: Vec::new(),
    };
    reader.keep(listed.clone(), Default::default()).await;
    assert_eq!(
        reader.recall().await,
        Some((listed.clone(), Default::default()))
    );

    let layouts: Vec<(BlobId, SectionLayout)> = Vec::new();
    let retired: Vec<(BlobId, bool)> = Vec::new();
    let before = (
        &listed.programs,
        Some(&offices),
        &listed.renames,
        retired,
        layouts,
    );
    std::fs::write(reader.root.join("listed"), abi::encode(&before)).unwrap();
    listed.roles = Some(crate::backend::views::Roles::all_offices(offices));
    assert_eq!(reader.recall().await, Some((listed, Default::default())));
}

/// An app from before a code's own id was read kept none, and what it kept is still taken up: it is what an app
/// lists with no node to ask.
#[tokio::test]
async fn a_list_kept_before_ids_were_read_is_still_taken_up() {
    let client = RpcClient::new("http://kept-before-ids");
    let reader = Components::new(client, "kept-before-ids", false);
    let code = BlobId::Sha256([7; 32]);
    let listed = crate::backend::views::Kept {
        programs: vec![crate::backend::views::Program {
            name: "notes".into(),
            code,
            bare: false,
        }],
        roles: None,
        renames: Vec::new(),
    };
    let written_as = vec![(code, Some("acme/notes".to_owned()))];
    let of_codes = crate::backend::views::OfCodes {
        written_as: written_as.clone(),
        gives_contents: vec![(code, true)],
    };
    reader.keep(listed.clone(), of_codes.clone()).await;
    assert_eq!(reader.recall().await, Some((listed.clone(), of_codes)));

    let layouts: Vec<(BlobId, SectionLayout)> = Vec::new();
    let files_or_not = vec![(code, false)];
    let kept = (&listed.programs, None::<abi::Roles>, &listed.renames);
    let before = (kept, files_or_not, layouts);
    let before_contents = abi::encode(&(&before, written_as.clone()));
    std::fs::write(reader.root.join("listed"), before_contents).unwrap();
    let of_codes = crate::backend::views::OfCodes {
        written_as,
        gives_contents: Vec::new(),
    };
    assert_eq!(reader.recall().await, Some((listed.clone(), of_codes)));

    let before = abi::encode(&before);
    std::fs::write(reader.root.join("listed"), before).unwrap();
    assert_eq!(reader.recall().await, Some((listed, Default::default())));
}
