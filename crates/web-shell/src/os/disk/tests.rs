//! Two tabs of the page are two `WebDisk`s over the one IndexedDB: neither's change puts back what the other's replaced,
//! each reads what the other kept, and a change that did not land is answered so and read by no one.

use super::{Passing, WebDisk};
use ducktape_web_store::idb;
use noded_client::fs::{Bytes, Change, Disk as _};
use std::path::Path;
use std::sync::Arc;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::wasm_bindgen_test;
use web_sys::{BroadcastChannel, IdbTransactionMode};

async fn a_tab() -> WebDisk {
    WebDisk::load().await.expect("the tab loads its files")
}

fn whole(bytes: &'static [u8]) -> Change {
    Arc::new(move |_| Ok(Some(bytes.to_vec())))
}

fn line(more: &'static str) -> Change {
    Arc::new(move |kept| Ok(Some([kept.unwrap_or_default(), more.as_bytes()].concat())))
}

fn read(disk: &WebDisk, path: &Path) -> Bytes {
    disk.read(path).expect("read")
}

#[wasm_bindgen_test]
async fn changes_land_in_order_and_a_fresh_load_reads_them_back() {
    let disk = a_tab().await;
    let (first, removed) = (
        Path::new("/web/config/first"),
        Path::new("/web/config/removed"),
    );
    let one = disk.change(first, false, whole(b"one"));
    let there = disk.change(removed, true, whole(b"there"));
    let two = disk.change(first, false, whole(b"two"));
    let gone = disk.change(removed, false, Arc::new(|_| Ok(None)));
    assert_eq!(read(&disk, first), Some(b"two".to_vec()), "read at once");
    assert_eq!(read(&disk, removed), None);
    for landed in [one, there, two, gone] {
        assert!(landed.await.expect("landed"));
    }
    let again = disk.change(first, false, whole(b"two")).await;
    assert!(!again.expect("landed"), "the same bytes moved something");
    let reloaded = a_tab().await;
    assert_eq!(read(&reloaded, first), Some(b"two".to_vec()));
    assert_eq!(read(&reloaded, removed), None);
}

#[wasm_bindgen_test]
async fn what_two_tabs_append_to_one_file_is_all_kept() {
    let (first, second) = (a_tab().await, a_tab().await);
    let path = Path::new("/web/config/two-tabs");
    let ours = first.append(path, b"first\n".to_vec());
    let theirs = second.append(path, b"second\n".to_vec());
    ours.await.expect("landed");
    theirs.await.expect("landed");
    let kept = read(&a_tab().await, path);
    assert_eq!(kept.as_deref(), Some(&b"first\nsecond\n"[..]));
}

#[wasm_bindgen_test]
async fn a_tab_that_read_before_the_other_wrote_changes_what_the_other_kept() {
    let path = Path::new("/web/config/prefs-of-two-tabs");
    let earlier = a_tab().await;
    earlier
        .change(path, false, line("looked;"))
        .await
        .expect("landed");
    let (first, second) = (a_tab().await, a_tab().await);
    let mut going = Vec::new();
    for _ in 0..8 {
        going.push(first.change(path, false, line("a")));
        going.push(second.change(path, false, line("b")));
    }
    for landed in going {
        landed.await.expect("landed");
    }
    let kept = second.latest(path).await.expect("read").expect("there");
    assert!(kept.starts_with(b"looked;"));
    let of = |tab: u8| kept[7..].iter().filter(|byte| **byte == tab).count();
    assert_eq!((of(b'a'), of(b'b')), (8, 8), "a tab's change was put back");
}

#[wasm_bindgen_test]
async fn what_another_tab_keeps_or_removes_is_read_by_this_one() {
    let path = Path::new("/web/config/told");
    let (first, second) = (a_tab().await, a_tab().await);
    for bytes in [Some(&b"theirs"[..]), None] {
        let told = told();
        let next: Change = Arc::new(move |_| Ok(bytes.map(<[u8]>::to_vec)));
        first.change(path, false, next).await.expect("landed");
        told.await.expect("told");
        second.latest(path).await.expect("reread before this one");
        assert_eq!(read(&second, path).as_deref(), bytes);
    }
}

fn told() -> JsFuture {
    let heard_after_the_tabs = BroadcastChannel::new(super::CHANNEL).expect("a channel");
    JsFuture::from(js_sys::Promise::new(&mut |resolve, _| {
        heard_after_the_tabs.set_onmessage(Some(&resolve));
    }))
}

#[wasm_bindgen_test]
async fn a_change_that_refuses_what_is_kept_is_answered_so_and_leaves_it() {
    let disk = a_tab().await;
    let path = Path::new("/web/config/refused");
    disk.change(path, false, whole(b"kept"))
        .await
        .expect("landed");
    let refuses: Change = Arc::new(|_| Err(std::io::ErrorKind::Other.into()));
    let refused = disk.change(path, false, refuses).await;
    assert_eq!(
        refused.map_err(|error| error.kind()),
        Err(std::io::ErrorKind::Other)
    );
    assert_eq!(read(&disk, path), Some(b"kept".to_vec()));
    assert_eq!(disk.latest(path).await.unwrap(), Some(b"kept".to_vec()));
}

#[wasm_bindgen_test]
async fn bytes_a_change_cannot_read_are_set_aside_as_they_stand_when_it_lands() {
    let (path, bad) = (
        Path::new("/web/config/records"),
        Path::new("/web/config/records.bad"),
    );
    let (first, second) = (a_tab().await, a_tab().await);
    let torn = first.change(path, false, whole(b"torn"));
    torn.await.expect("landed");
    let reads: Change = Arc::new(|kept| match kept {
        Some(kept) if !kept.starts_with(b"line") => Err(std::io::ErrorKind::InvalidData.into()),
        kept => Ok(Some([kept.unwrap_or_default(), b"line;"].concat())),
    });
    let ours = first.change(path, false, reads.clone());
    let theirs = second.change(path, false, reads);
    assert_eq!(read(&first, path), Some(b"line;".to_vec()), "read at once");
    assert_eq!(read(&first, bad), Some(b"torn".to_vec()));
    ours.await.expect("landed");
    theirs.await.expect("landed");
    let kept = a_tab().await;
    assert_eq!(read(&kept, path), Some(b"line;line;".to_vec()));
    assert_eq!(read(&kept, bad), Some(b"torn".to_vec()), "set aside twice");
}

#[wasm_bindgen_test]
async fn a_write_whose_transaction_aborts_after_its_request_succeeded_has_not_landed() {
    let store = idb::store(idb::DISK, IdbTransactionMode::Readwrite).await;
    let store = store.expect("a store");
    let landed = idb::landed(&store);
    let name = JsValue::from_str("/web/config/aborted");
    let put = store
        .put_with_key(&js_sys::Uint8Array::from(&b"lost"[..]), &name)
        .expect("asked");
    idb::answered(put).await.expect("the request succeeded");
    store.transaction().abort().expect("aborted");
    assert!(landed.await.is_err(), "an aborted write was said to land");
    let path = Path::new("/web/config/aborted");
    assert_eq!(read(&a_tab().await, path), None);
}

#[wasm_bindgen_test]
async fn a_row_that_is_no_file_is_refused_and_every_other_file_loads() {
    let (whole_file, broken) = (Path::new("/web/config/whole"), "/web/config/broken");
    let disk = a_tab().await;
    disk.change(whole_file, false, whole(b"whole"))
        .await
        .expect("landed");
    let row = JsValue::from_str("not bytes");
    idb::put(idb::DISK, broken, Some(&row)).await.expect("put");
    let reloaded = a_tab().await;
    assert_eq!(read(&reloaded, whole_file), Some(b"whole".to_vec()));
    let broken = Path::new(broken);
    assert!(reloaded.read(broken).is_err(), "read as no file");
    let over = reloaded.change(broken, false, line("over")).await;
    assert!(over.is_err(), "a change was made over what does not read");
}

#[wasm_bindgen_test]
async fn a_path_one_tab_holds_waits_in_the_other_until_it_is_let_go() {
    let path = Path::new("/web/config/turn");
    let (first, second) = (a_tab().await, a_tab().await);
    let held = first.hold(path).await.expect("held");
    let mut waiting = second.hold(path);
    assert!(futures::poll!(&mut waiting).is_pending());
    first.latest(path).await.expect("some of the page's turns");
    assert!(futures::poll!(&mut waiting).is_pending(), "held twice");
    drop(held);
    waiting.await.expect("held once the first let go");
}

#[wasm_bindgen_test]
async fn a_path_one_tab_holds_is_free_to_no_other_until_it_is_let_go() {
    let path = Path::new("/web/config/writes.turn");
    let (first, second) = (a_tab().await, a_tab().await);
    let held = first.hold_if_free(path).await.expect("asked");
    assert!(held.is_some());
    let taken = second.hold_if_free(path).await.expect("asked");
    assert!(taken.is_none());
    drop(held);
    second.hold(path).await.expect("held once the first let go");
}

#[wasm_bindgen_test]
async fn the_files_of_a_page_that_only_reads_are_its_own_and_go_with_it() {
    let (page, path) = (Passing::default(), Path::new("/web/config/known.json"));
    for more in [b"one".to_vec(), b" two".to_vec()] {
        assert!(page.append(path, more).await.expect("kept"));
    }
    let kept = page.read(path).expect("read");
    assert_eq!(kept.as_deref(), Some(b"one two".as_slice()));
    assert_eq!(page.latest(path).await.expect("read"), kept);
    assert_eq!(super::kept_now(path).await.expect("read"), None);
    assert_eq!(Passing::default().read(path).expect("read"), None);
}

#[wasm_bindgen_test]
async fn a_file_held_by_one_reader_of_a_page_waits_for_it() {
    let (page, path) = (Passing::default(), Path::new("/web/config/turn"));
    let held = page.hold(path).await.expect("held");
    let mut other = page.hold(path);
    assert!(futures::poll!(&mut other).is_pending());
    drop(held);
    assert!(futures::poll!(&mut other).is_ready());
}
