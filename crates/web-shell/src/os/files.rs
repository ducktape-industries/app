//! The browser's file dialogs: a pick through a hidden file input answering handles over each `File`, read a slice
//! at a time from its stream, and a keep folding its parts into one `Blob` that a download link hands the person.
use ducktape_host::contract::{Files, KeepDone, Parts, PickDone, Picked, Unkeep};
use ducktape_host::locale::{Phrase, phrase};
use futures::channel::oneshot;
use futures::future::Either;
use futures::{FutureExt as _, StreamExt as _};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

thread_local! {
    static PICKED: RefCell<HashMap<u64, web_sys::File>> = RefCell::new(HashMap::new());
    static PICKING: RefCell<HashMap<u64, Picking>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

fn next_id() -> u64 {
    NEXT.with(|next| {
        next.set(next.get() + 1);
        next.get()
    })
}

/// The browser's own pick and keep.
pub struct WebFiles;

/// A file the person picked, held by the page until the host lets go of it.
pub struct WebPicked {
    id: u64,
    name: String,
    len: u64,
}

impl WebPicked {
    pub fn held(file: web_sys::File) -> Self {
        let id = next_id();
        let picked = Self {
            id,
            name: file.name(),
            len: file.size() as u64,
        };
        PICKED.with(|held| held.borrow_mut().insert(id, file));
        picked
    }
}

impl Drop for WebPicked {
    fn drop(&mut self) {
        PICKED.with(|held| held.borrow_mut().remove(&self.id));
    }
}

impl Picked for WebPicked {
    fn name(&self) -> &str {
        &self.name
    }

    fn len(&self) -> u64 {
        self.len
    }

    fn read(&self, offset: u64, len: u64) -> Parts {
        let file = PICKED.with(|held| held.borrow().get(&self.id).cloned());
        let name = self.name.clone();
        let reader = file
            .ok_or_else(|| format!("{name} is no longer held"))
            .and_then(|file| {
                slice_reader(&file, offset, len)
                    .map_err(|error| format!("{name}: {}", super::logged(&error)))
            });
        match reader {
            Ok(reader) => Box::pin(futures::stream::unfold(Some(reader), move |reader| {
                let name = name.clone();
                async move {
                    let reader = reader?;
                    match next_part(&reader).await {
                        Ok(Some(part)) => Some((Ok(part), Some(reader))),
                        Ok(None) => None,
                        Err(error) => {
                            Some((Err(format!("{name}: {}", super::logged(&error))), None))
                        }
                    }
                }
            })),
            Err(error) => Box::pin(futures::stream::once(std::future::ready(Err(error)))),
        }
    }
}

fn slice_reader(
    file: &web_sys::File,
    offset: u64,
    len: u64,
) -> Result<web_sys::ReadableStreamDefaultReader, JsValue> {
    let slice = file.slice_with_f64_and_f64(offset as f64, (offset + len) as f64)?;
    let reader = slice.stream().get_reader();
    Ok(JsValue::from(reader).unchecked_into())
}

async fn next_part(
    reader: &web_sys::ReadableStreamDefaultReader,
) -> Result<Option<Vec<u8>>, JsValue> {
    let read = JsFuture::from(reader.read()).await?;
    let done = js_sys::Reflect::get(&read, &JsValue::from_str("done"))?.is_truthy();
    if done {
        return Ok(None);
    }
    let value = js_sys::Reflect::get(&read, &JsValue::from_str("value"))?;
    Ok(Some(js_sys::Uint8Array::new(&value).to_vec()))
}

fn picked_from(input: &web_sys::HtmlInputElement) -> Vec<Box<dyn Picked>> {
    let Some(list) = input.files() else {
        return Vec::new();
    };
    (0..list.length())
        .filter_map(|index| list.get(index))
        .map(|file| Box::new(WebPicked::held(file)) as Box<dyn Picked>)
        .collect()
}

/// A pick waiting on its input: the answer and both handlers, owned until either event ends it.
struct Picking {
    input: web_sys::HtmlInputElement,
    done: PickDone,
    on_change: Closure<dyn FnMut()>,
    on_cancel: Closure<dyn FnMut()>,
}

impl Picking {
    fn let_go(self) -> PickDone {
        let Picking {
            input,
            done,
            on_change,
            on_cancel,
        } = self;
        let _ =
            input.remove_event_listener_with_callback("change", on_change.as_ref().unchecked_ref());
        let _ =
            input.remove_event_listener_with_callback("cancel", on_cancel.as_ref().unchecked_ref());
        wasm_bindgen_futures::spawn_local(async move {
            drop((on_change, on_cancel));
        });
        done
    }
}

fn picked_ended(id: u64, chosen: bool) {
    let Some(picking) = PICKING.with(|picking| picking.borrow_mut().remove(&id)) else {
        return;
    };
    let files = chosen.then(|| picked_from(&picking.input));
    let done = picking.let_go();
    done(Ok(files));
}

fn pick(multiple: bool, done: PickDone) -> Result<u64, (PickDone, JsValue)> {
    let input = match picking_input(multiple) {
        Ok(input) => input,
        Err(error) => return Err((done, error)),
    };
    let id = next_id();
    let picking = Picking {
        input: input.clone(),
        done,
        on_change: Closure::new(move || picked_ended(id, true)),
        on_cancel: Closure::new(move || picked_ended(id, false)),
    };
    let listened = input
        .add_event_listener_with_callback("change", picking.on_change.as_ref().unchecked_ref())
        .and_then(|()| {
            input.add_event_listener_with_callback(
                "cancel",
                picking.on_cancel.as_ref().unchecked_ref(),
            )
        });
    if let Err(error) = listened {
        return Err((picking.let_go(), error));
    }
    PICKING.with(|waiting| waiting.borrow_mut().insert(id, picking));
    input.click();
    Ok(id)
}

fn picking_input(multiple: bool) -> Result<web_sys::HtmlInputElement, JsValue> {
    let document = crate::node::page()
        .document()
        .ok_or("the page has no document")?;
    let input: web_sys::HtmlInputElement = document.create_element("input")?.unchecked_into();
    input.set_type("file");
    input.set_multiple(multiple);
    Ok(input)
}

pub fn blob_of(parts: Vec<Vec<u8>>) -> Result<web_sys::Blob, JsValue> {
    let sequence = js_sys::Array::new();
    for part in parts {
        sequence.push(&js_sys::Uint8Array::from(part.as_slice()));
    }
    web_sys::Blob::new_with_u8_array_sequence(&sequence)
}

fn download_link(name: &str, url: &str) -> Result<web_sys::HtmlAnchorElement, JsValue> {
    let document = crate::node::page()
        .document()
        .ok_or("the page has no document")?;
    let link: web_sys::HtmlAnchorElement = document.create_element("a")?.unchecked_into();
    link.set_href(url);
    link.set_download(name);
    Ok(link)
}

fn download(name: &str, blob: &web_sys::Blob) -> Result<(), JsValue> {
    let url = web_sys::Url::create_object_url_with_blob(blob)?;
    let clicked = download_link(name, &url).map(|link| link.click());
    web_sys::Url::revoke_object_url(&url)?;
    clicked
}

async fn heard(unkept: oneshot::Receiver<()>) {
    if unkept.await.is_err() {
        std::future::pending::<()>().await;
    }
}

pub async fn kept(
    name: &str,
    mut parts: Parts,
    unkept: oneshot::Receiver<()>,
) -> Result<bool, String> {
    let mut unkeep_heard = Box::pin(heard(unkept));
    let mut bytes = Vec::new();
    loop {
        match futures::future::select(&mut unkeep_heard, parts.next()).await {
            Either::Left(_) => return Ok(false),
            Either::Right((Some(Ok(part)), _)) => bytes.push(part),
            Either::Right((Some(Err(error)), _)) => {
                let is_unkept = (&mut unkeep_heard).now_or_never().is_some();
                return match is_unkept {
                    true => Ok(false),
                    false => Err(error),
                };
            }
            Either::Right((None, _)) => break,
        }
    }
    drop(parts);
    if (&mut unkeep_heard).now_or_never().is_some() {
        return Ok(false);
    }
    let blob = blob_of(bytes).map_err(|error| super::logged(&error))?;
    download(name, &blob).map_err(|error| super::logged(&error))?;
    Ok(true)
}

impl Files for WebFiles {
    fn pick(&self, multiple: bool, done: PickDone) {
        if let Err((done, error)) = pick(multiple, done) {
            done(Err(super::logged(&error)));
        }
    }

    fn dropped(&self, paths: &[PathBuf]) -> Option<Result<Vec<Box<dyn Picked>>, Phrase>> {
        Some(
            paths
                .iter()
                .map(|path| {
                    gpui_kit::web::take_dropped_file(path)
                        .map(|file| Box::new(WebPicked::held(file)) as Box<dyn Picked>)
                        .ok_or_else(|| {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            phrase(
                                format!("{name} could not be opened. Add it again."),
                                format!("{name}을(를) 열지 못했습니다. 다시 추가하세요."),
                            )
                        })
                })
                .collect(),
        )
    }

    fn hold(&self, name: &str, bytes: &[u8]) -> Option<Result<Box<dyn Picked>, String>> {
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let file = web_sys::File::new_with_u8_array_sequence(&parts, name);
        Some(match file {
            Ok(file) => Ok(Box::new(WebPicked::held(file))),
            Err(error) => Err(super::logged(&error)),
        })
    }

    fn keep(&self, name: &str, parts: Parts, done: KeepDone) -> Unkeep {
        let (unkeep, unkept) = oneshot::channel();
        let name = name.to_owned();
        wasm_bindgen_futures::spawn_local(async move { done(kept(&name, parts, unkept).await) });
        let unkeep = Mutex::new(Some(unkeep));
        Box::new(move || {
            if let Some(unkeep) = unkeep.lock().expect("an unkeep").take() {
                let _ = unkeep.send(());
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use wasm_bindgen_test::wasm_bindgen_test;

    fn file(name: &str, bytes: &[u8]) -> web_sys::File {
        let sequence = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        web_sys::File::new_with_u8_array_sequence(&sequence, name).expect("a file")
    }

    async fn read(picked: &dyn Picked, offset: u64, len: u64) -> Result<Vec<u8>, String> {
        let parts: Vec<_> = picked.read(offset, len).collect().await;
        parts
            .into_iter()
            .collect::<Result<Vec<_>, _>>()
            .map(|parts| parts.concat())
    }

    type Answers = Arc<Mutex<Vec<Result<Option<Vec<Box<dyn Picked>>>, String>>>>;

    fn picking(multiple: bool) -> (u64, web_sys::HtmlInputElement, Answers) {
        let answers = Answers::default();
        let heard = answers.clone();
        let id = pick(
            multiple,
            Box::new(move |picked| heard.lock().unwrap().push(picked)),
        )
        .map_err(|(_, error)| error)
        .expect("a pick starts");
        let input = PICKING.with(|picking| {
            picking
                .borrow()
                .get(&id)
                .map(|picking| picking.input.clone())
        });
        (id, input.expect("the pick waits on its input"), answers)
    }

    fn fire(input: &web_sys::HtmlInputElement, event: &str) {
        let event = web_sys::Event::new(event).expect("an event");
        input.dispatch_event(&event).expect("dispatched");
    }

    fn waiting(id: u64) -> bool {
        PICKING.with(|picking| picking.borrow().contains_key(&id))
    }

    #[wasm_bindgen_test]
    async fn a_picked_file_is_named_sized_and_read_a_slice_at_a_time() {
        let picked = WebPicked::held(file("tape.txt", b"duck tape"));
        assert_eq!((picked.name(), picked.len()), ("tape.txt", 9));
        assert_eq!(read(&picked, 5, 4).await.unwrap(), b"tape");
        assert_eq!(read(&picked, 0, 4).await.unwrap(), b"duck");
    }

    #[wasm_bindgen_test]
    async fn a_picture_off_the_clipboard_is_held_as_a_picked_file_is() {
        let held = WebFiles.hold("image.png", b"picture");
        let picture = held.expect("the page has no disk").expect("held");
        assert_eq!((picture.name(), picture.len()), ("image.png", 7));
        assert_eq!(read(&*picture, 2, 3).await.unwrap(), b"ctu");
    }

    #[wasm_bindgen_test]
    async fn a_released_file_is_let_go_and_reads_no_more() {
        let picked = WebPicked::held(file("tape.txt", b"tape"));
        let id = picked.id;
        let orphan = WebPicked {
            id,
            name: "tape.txt".into(),
            len: 4,
        };
        drop(picked);
        assert!(PICKED.with(|held| !held.borrow().contains_key(&id)));
        assert_eq!(
            read(&orphan, 0, 4).await.unwrap_err(),
            "tape.txt is no longer held"
        );
    }

    #[wasm_bindgen_test]
    async fn files_chosen_in_the_input_answer_their_handles_once() {
        let (id, input, answers) = picking(true);
        let chosen = web_sys::DataTransfer::new().expect("a transfer");
        chosen
            .items()
            .add_with_file(&file("a.txt", b"duck"))
            .expect("added");
        chosen
            .items()
            .add_with_file(&file("b.txt", b"tape"))
            .expect("added");
        input.set_files(chosen.files().as_ref());
        fire(&input, "change");
        fire(&input, "change");
        fire(&input, "cancel");
        assert!(!waiting(id), "the pick still holds its handlers");
        let answers = std::mem::take(&mut *answers.lock().unwrap());
        let [Ok(Some(picked))] = answers.as_slice() else {
            panic!("answered {} times", answers.len());
        };
        let names: Vec<_> = picked
            .iter()
            .map(|picked| (picked.name(), picked.len()))
            .collect();
        assert_eq!(names, [("a.txt", 4), ("b.txt", 4)]);
        assert_eq!(read(picked[1].as_ref(), 0, 4).await.unwrap(), b"tape");
    }

    #[wasm_bindgen_test]
    fn a_cancelled_pick_answers_none_once_and_lets_go_of_both_handlers() {
        let (id, input, answers) = picking(false);
        fire(&input, "cancel");
        fire(&input, "change");
        assert!(!waiting(id), "the pick still holds its handlers");
        let answers = answers.lock().unwrap();
        assert!(
            matches!(answers.as_slice(), [Ok(None)]),
            "answered {} times",
            answers.len()
        );
    }

    #[wasm_bindgen_test]
    async fn a_keeps_parts_fold_into_one_blob_in_order() {
        let blob = blob_of(vec![b"duck".to_vec(), b" ".to_vec(), b"tape".to_vec()]).unwrap();
        let buffer = JsFuture::from(blob.array_buffer()).await.unwrap();
        assert_eq!(js_sys::Uint8Array::new(&buffer).to_vec(), b"duck tape");
    }

    #[wasm_bindgen_test]
    fn a_keeps_link_downloads_under_its_name() {
        let link = download_link("tape.txt", "blob:tape").unwrap();
        assert_eq!(link.download(), "tape.txt");
        assert_eq!(link.get_attribute("href").as_deref(), Some("blob:tape"));
    }

    #[wasm_bindgen_test]
    async fn a_keep_let_go_while_a_part_is_still_coming_answers_false() {
        let (unkeep, unkept) = oneshot::channel();
        let parts: Parts = Box::pin(
            futures::stream::iter(vec![Ok(b"duck".to_vec())]).chain(futures::stream::pending()),
        );
        let mut keeping = Box::pin(kept("tape.txt", parts, unkept));
        assert!(
            (&mut keeping).now_or_never().is_none(),
            "the keep waits on its next part"
        );
        unkeep.send(()).unwrap();
        assert_eq!(keeping.await, Ok(false));
    }

    #[wasm_bindgen_test]
    async fn a_keep_let_go_first_or_while_a_part_fails_answers_false_and_a_failed_part_says_why() {
        let parts: Parts = Box::pin(futures::stream::iter(vec![Ok(b"tape".to_vec())]));
        let (unkeep, unkept) = oneshot::channel();
        unkeep.send(()).unwrap();
        assert_eq!(kept("tape.txt", parts, unkept).await, Ok(false));
        let (unkeep, unkept) = oneshot::channel();
        let unkeep = std::cell::RefCell::new(Some(unkeep));
        let failing: Parts = Box::pin(futures::stream::poll_fn(move |_| {
            if let Some(unkeep) = unkeep.borrow_mut().take() {
                let _ = unkeep.send(());
            }
            std::task::Poll::Ready(Some(Err("failed part".to_owned())))
        }));
        assert_eq!(kept("tape.txt", failing, unkept).await, Ok(false));
        let failing: Parts = Box::pin(futures::stream::iter(vec![Err(
            "the node holds no blob".to_owned()
        )]));
        let (_unkeep, unkept) = oneshot::channel();
        assert_eq!(
            kept("tape.txt", failing, unkept).await,
            Err("the node holds no blob".to_owned())
        );
    }

    #[wasm_bindgen_test]
    async fn the_browsers_services_answer_its_file_dialogs() {
        use ducktape_host::contract::OsServices as _;
        ducktape_web_store::idb::open()
            .await
            .expect("IndexedDB opens");
        let disk = super::super::disk::WebDisk::load().await.expect("a mirror");
        let os = super::super::WebOs::new(disk, crate::shell::Shell::Desk);
        assert!(os.files().is_some());
    }
}
