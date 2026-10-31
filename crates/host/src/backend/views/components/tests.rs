use super::super::tests::{Served, framed};
use super::*;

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
        .one(code, false, Component::View)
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
            .one(code, true, Component::Notifier)
            .await
            .unwrap()
            .is_none()
    );
    reader.one(code, false, Component::View).await.unwrap();
    assert_eq!(node.ranges.lock().unwrap().len(), 1);
    let path = reader
        .root
        .join(abi::hex(code.digest()))
        .join(format!("{}-{offset}-4", VIEW_SECTION));
    std::fs::write(path, b"EVIL").unwrap();
    let checked = Components::new(client.clone(), "trusted-cache-test", true);
    let bytes = checked
        .one(code, false, Component::View)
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
    assert!(reader.one(code, false, Component::View).await.is_err());
    let bytes = reader
        .one(code, false, Component::View)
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
            .one(code, false, Component::View)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        reader
            .one(code, true, Component::Notifier)
            .await
            .unwrap()
            .is_none()
    );
    index(&reader, code, u64::MAX, 4);
    assert!(reader.one(code, false, Component::View).await.is_err());
    assert!(node.ranges.lock().unwrap().is_empty());
    assert!(node.asked.lock().unwrap().is_empty());
    index(&reader, code, offset, 0);
    assert!(
        reader
            .one(code, false, Component::View)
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
async fn a_failed_bulk_notifier_read_is_shared_by_every_consumer_until_the_next_bulk_attempt() {
    let (code, _, offset) = program();
    let (node, client) = Served::serving(&[], ("unused", code), false).await;
    let reader = Components::new(client, "failed-notifier-batch", false);
    reader.layouts.lock().unwrap().insert(
        code,
        SectionLayout::Module(vec![programs::CodeSection {
            name: NOTIFY_SECTION.into(),
            offset,
            len: 4,
        }]),
    );
    reader
        .prefetch(&[(code, false), (code, false)], Component::Notifier)
        .await;
    assert_eq!(
        reader.one(code, false, Component::Notifier).await.err(),
        Some(Fetch::NotHeld)
    );
    assert_eq!(
        reader.one(code, false, Component::Notifier).await.err(),
        Some(Fetch::NotHeld)
    );
    assert_eq!(
        node.ranges.lock().unwrap().as_slice(),
        &[vec![(code, offset, 4)]]
    );
    reader.prefetch(&[(code, false)], Component::Notifier).await;
    assert_eq!(node.ranges.lock().unwrap().len(), 2);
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
        reader.one(code, false, Component::View),
        reader.one(code, false, Component::View)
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
        other.one(code, false, Component::View),
        another.one(code, false, Component::View)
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
        .one(code, false, Component::View)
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
