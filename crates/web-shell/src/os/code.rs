//! The code this browser keeps, so a page opened again fetches none of what it has: a row a file, in IndexedDB's database
//! for it alone (`ducktape_web_store::idb`). A program's code and sections of it are kept and nothing else a node gave,
//! since nothing lets go of the rest and the room is the person's keys' too. What is read is handed on at once and kept
//! behind the reader's back: a page a full browser keeps no code for fetches it again and runs as well.

use bytes::Bytes;
use ducktape_host::contract::{Blob, CodeStore, Incoming};
use ducktape_web_store::idb;
use js_sys::Uint8Array;
use std::collections::BTreeSet;
use std::future::ready;
use std::io::Result;
use std::path::{Path, PathBuf};
use wasm_bindgen::{JsCast as _, JsValue};
use wasm_bindgen_futures::spawn_local;

/// What the frame of a program's code begins with.
const PROGRAM_FRAME: &[u8] = b"program ";

pub struct WebCode;

#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    Blob,
    Section,
}

struct Coming {
    name: String,
    what: What,
    bytes: Vec<u8>,
}

impl CodeStore for WebCode {
    fn read(&self, path: &Path) -> rt::Fut<'static, Option<Blob>> {
        let name = name_of(path);
        Box::pin(async move {
            let found = said("read", idb::get(idb::CODE, &name).await)??;
            let bytes: Uint8Array = found.dyn_into().ok()?;
            Some(bytes.to_vec().into())
        })
    }

    fn begin(&self, path: &Path) -> rt::Fut<'static, Box<dyn Incoming>> {
        Box::pin(ready(coming(path, What::Blob, Vec::new())))
    }

    fn resume(&self, path: &Path, len: u64) -> rt::Fut<'static, (u64, Box<dyn Incoming>)> {
        let bytes = Vec::with_capacity(len as usize);
        Box::pin(ready((0, coming(path, What::Section, bytes))))
    }

    fn programs(&self, folder: &Path) -> rt::Fut<'static, Vec<PathBuf>> {
        let folder = name_of(folder);
        Box::pin(async move {
            let names = names_within(&folder).await.into_iter();
            names.map(PathBuf::from).collect()
        })
    }

    fn folders(&self, folder: &Path) -> rt::Fut<'static, Vec<PathBuf>> {
        let folder = name_of(folder);
        Box::pin(async move {
            let names = names_within(&folder).await;
            let within = names.iter().filter_map(|name| {
                let (first, _) = name[folder.len() + 1..].split_once('/')?;
                Some(&name[..folder.len() + 1 + first.len()])
            });
            let folders: BTreeSet<&str> = within.collect();
            folders.into_iter().map(PathBuf::from).collect()
        })
    }

    fn remove(&self, path: &Path) -> bool {
        let name = name_of(path);
        spawn_local(async move {
            said("let go of", idb::remove_whole(idb::CODE, &name).await);
        });
        true
    }
}

impl Incoming for Coming {
    fn write(mut self: Box<Self>, piece: Bytes) -> rt::Fut<'static, Result<Box<dyn Incoming>>> {
        self.bytes.extend_from_slice(&piece);
        Box::pin(ready(Ok(self as Box<dyn Incoming>)))
    }

    fn is_kept(&self) -> bool {
        match self.what {
            What::Section => true,
            What::Blob => self.bytes.starts_with(PROGRAM_FRAME),
        }
    }

    fn land(self: Box<Self>) -> rt::Fut<'static, Result<Blob>> {
        let is_kept = self.is_kept();
        let Coming { name, bytes, .. } = *self;
        let blob = Blob::from(bytes);
        if is_kept {
            let row = Uint8Array::from(&*blob);
            spawn_local(async move {
                said("kept", idb::put_once(idb::CODE, &name, Some(&row)).await);
            });
        }
        Box::pin(ready(Ok(blob)))
    }
}

fn coming(path: &Path, what: What, bytes: Vec<u8>) -> Box<dyn Incoming> {
    Box::new(Coming {
        name: name_of(path),
        what,
        bytes,
    })
}

fn name_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

async fn names_within(folder: &str) -> Vec<String> {
    said("listed", idb::names_within(idb::CODE, folder).await).unwrap_or_default()
}

fn said<T>(done: &str, answer: std::result::Result<T, JsValue>) -> Option<T> {
    match answer {
        Ok(answer) => Some(answer),
        Err(error) => {
            let not = format!("the browser's kept code was not {done}");
            web_sys::console::warn_2(&not.into(), &error);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasm_bindgen_test::wasm_bindgen_test;

    async fn landed(incoming: Box<dyn Incoming>, bytes: &'static [u8]) -> Blob {
        let incoming = incoming.write(Bytes::from_static(bytes)).await;
        incoming.expect("taken").land().await.expect("handed on")
    }

    /// The row that was written before this one landed too, for the browser makes writes in the order they were asked.
    async fn after_what_was_written() {
        let mark = JsValue::from_str("mark");
        idb::put_once(idb::CODE, "/mark", Some(&mark))
            .await
            .unwrap();
    }

    #[wasm_bindgen_test]
    async fn a_program_and_its_sections_are_read_again_and_a_picture_is_not_kept() {
        let at = |name: &str| Path::new("/kept-code-test").join(name);
        let (program, picture) = (at("blobs/program"), at("blobs/picture"));
        let section = at("sections/network/code/ducktape.view-10-4");
        let given = landed(WebCode.begin(&program).await, b"program 4\0code").await;
        assert_eq!(&*given, b"program 4\0code");
        landed(WebCode.begin(&picture).await, b"picture 4\0face").await;
        let (so_far, incoming) = WebCode.resume(&section, 4).await;
        assert_eq!(so_far, 0);
        landed(incoming, b"VIEW").await;
        after_what_was_written().await;

        let read = async |path: &Path| WebCode.read(path).await.map(|blob| blob.to_vec());
        assert_eq!(
            read(&program).await.as_deref(),
            Some(&b"program 4\0code"[..])
        );
        assert_eq!(read(&section).await.as_deref(), Some(&b"VIEW"[..]));
        assert_eq!(read(&picture).await, None);
        assert_eq!(WebCode.programs(&at("blobs")).await, [program]);
        assert_eq!(
            WebCode.folders(&at("sections")).await,
            [at("sections/network")]
        );
        let code = at("sections/network/code");
        let folders = WebCode.folders(&at("sections/network")).await;
        assert_eq!(folders, std::slice::from_ref(&code));

        WebCode.remove(&code);
        after_what_was_written().await;
        assert_eq!(read(&section).await, None);
        assert!(WebCode.folders(&at("sections")).await.is_empty());
    }
}
