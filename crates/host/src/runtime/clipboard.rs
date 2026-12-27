//! The clipboard, read and written on the window thread for one view. A browser's page is answered
//! late, once the person lets it read, so a read starts under the press and is waited for; it may refuse
//! a write, so a view hears of one only once the clipboard has it.
//! `clipboard.files` holds the files and pictures as a pick's are (`picker`), its text beside them.
#[cfg(feature = "ui")]
use super::Seat;
use super::View;
use super::wire::{
    self,
    methods::{self, Capability, refusal},
};
#[cfg(feature = "ui")]
use super::{by_hand, kernel, picker};
#[cfg(feature = "ui")]
use futures::FutureExt as _;
#[cfg(feature = "ui")]
use gpui_kit::{
    ClipboardEntry, ClipboardItem, ClipboardReadError, ClipboardWriteError, Context, Task,
};

#[derive(Default)]
pub(super) struct Clipboard {
    pending: Vec<(u64, Request)>,
}
enum Request {
    Read,
    Write(String),
    Files,
    Image(methods::SaveFile),
}

impl Clipboard {
    pub(super) fn cancel(&mut self, id: u64) {
        self.pending.retain(|(pending, _)| *pending != id);
    }
}

pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
) -> bool {
    let request = match (capability, operation) {
        (Capability::Clipboard, "read") => Ok(Request::Read),
        (Capability::Clipboard, "write") => {
            wire::decode_asked::<String>(payload).map(Request::Write)
        }
        (Capability::Clipboard, "files") => {
            wire::decode_asked::<()>(payload).map(|()| Request::Files)
        }
        (Capability::Clipboard, "image") => {
            wire::decode_asked::<methods::SaveFile>(payload).map(Request::Image)
        }
        _ => return false,
    };
    match request {
        Ok(_) if !view.take_activation() => view.refuse(
            id,
            refusal::NEEDS_GESTURE,
            "the clipboard needs a press or key",
        ),
        Ok(request) => view.clipboard.pending.push((id, request)),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
    true
}

#[cfg(feature = "ui")]
pub(super) fn mount(view: &mut View, cx: &mut Context<Seat>) {
    for (id, request) in std::mem::take(&mut view.clipboard.pending) {
        match request {
            Request::Read => {
                let mut read = cx.read_from_clipboard_async();
                match (&mut read).now_or_never() {
                    Some(read) => {
                        let pasted = view.by_hand.pasted();
                        view.reply(id, seen(read).map(|entries| words(&entries, &pasted)))
                    }
                    None => text(view, id, read),
                }
            }
            Request::Write(text) => {
                let write = cx.write_to_clipboard_async(by_hand::copied(text));
                written(view, id, write);
            }
            Request::Files => files(view, id, cx.read_from_clipboard_async()),
            Request::Image(picture) => image(view, id, picture, cx),
        }
    }
}

#[cfg(feature = "ui")]
type Read = Result<Option<ClipboardItem>, ClipboardReadError>;

#[cfg(feature = "ui")]
fn seen(read: Read) -> Result<Vec<ClipboardEntry>, wire::Error> {
    let why = match read {
        Ok(item) => return Ok(item.map(|item| item.entries).unwrap_or_default()),
        Err(ClipboardReadError::UnsupportedContent) => return Ok(Vec::new()),
        Err(ClipboardReadError::Unavailable) => {
            "The browser lets no page at this address read the clipboard."
        }
        Err(ClipboardReadError::Denied(_)) => {
            "The browser did not let this page read the clipboard. Allow it for this site, then \
             paste again."
        }
    };
    Err(picker::fault(why.to_owned()))
}

#[cfg(feature = "ui")]
fn words(entries: &[ClipboardEntry], pasted: &by_hand::Pasted) -> Vec<u8> {
    let mut text = String::new();
    for entry in entries {
        if let ClipboardEntry::String(value) = entry {
            pasted.handed(value);
            text.push_str(value.text());
        }
    }
    wire::encode(&methods::Clipboard { text })
}

#[cfg(feature = "ui")]
fn text(view: &mut View, id: u64, read: Task<Read>) {
    let pasted = view.by_hand.pasted();
    kernel::spawn_reply(
        view,
        id,
        async move { Ok(words(&seen(read.await)?, &pasted)) },
    );
}

#[cfg(feature = "ui")]
type Write = Result<(), ClipboardWriteError>;

#[cfg(feature = "ui")]
fn taken(write: Write) -> kernel::Answer {
    let refusal = match write {
        Ok(()) => return kernel::done(),
        Err(refusal) => crate::copies::why(&refusal),
    };
    let why = refusal.of(crate::locale::Tongue::English);
    Err(picker::fault(why.to_string()))
}

#[cfg(feature = "ui")]
fn written(view: &mut View, id: u64, mut write: Task<Write>) {
    match (&mut write).now_or_never() {
        Some(write) => view.reply(id, taken(write)),
        None => kernel::spawn_reply(view, id, async move { taken(write.await) }),
    }
}

#[cfg(feature = "ui")]
pub(super) fn picture_format(name: &str, bytes: &[u8]) -> Option<gpui_kit::ImageFormat> {
    use gpui_kit::ImageFormat;
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => Some(ImageFormat::Png),
        Ok(image::ImageFormat::Jpeg) => Some(ImageFormat::Jpeg),
        Ok(image::ImageFormat::Gif) => Some(ImageFormat::Gif),
        Ok(image::ImageFormat::WebP) => Some(ImageFormat::Webp),
        Ok(image::ImageFormat::Bmp) => Some(ImageFormat::Bmp),
        Ok(image::ImageFormat::Tiff) => Some(ImageFormat::Tiff),
        Ok(image::ImageFormat::Ico) => Some(ImageFormat::Ico),
        Ok(image::ImageFormat::Pnm) => Some(ImageFormat::Pnm),
        _ if name.to_ascii_lowercase().ends_with(".svg") => Some(ImageFormat::Svg),
        _ => None,
    }
}

#[cfg(feature = "ui")]
fn image(view: &mut View, id: u64, picture: methods::SaveFile, cx: &mut Context<Seat>) {
    if !kernel::reaches_node(view, id) {
        return;
    }
    let name = picture.name.clone();
    let (fetched, bytes) = tokio::sync::oneshot::channel::<Vec<u8>>();
    let (written, copied) = tokio::sync::oneshot::channel::<kernel::Answer>();
    cx.spawn(async move |_, cx| {
        let Ok(bytes) = bytes.await else {
            return;
        };
        let wrote = match picture_format(&name, &bytes) {
            Some(format) => {
                let item =
                    gpui_kit::ClipboardItem::new_image(&gpui_kit::Image::from_bytes(format, bytes));
                taken(cx.update(|cx| cx.write_to_clipboard_async(item)).await)
            }
            None => Err(wire::Error::new(
                refusal::MALFORMED_REQUEST,
                format!("{name} is not a picture"),
            )),
        };
        let _ = written.send(wrote);
    })
    .detach();
    kernel::spawn_picture_copy(view, id, picture.blobs, fetched, copied);
}

#[cfg(feature = "ui")]
fn files(view: &mut View, id: u64, read: Task<Read>) {
    let (held, pasted) = (view.picker.held(), view.by_hand.pasted());
    kernel::spawn_reply(view, id, async move {
        let (mut text, mut paths, mut pictures) = (String::new(), Vec::new(), Vec::new());
        for entry in seen(read.await)? {
            match entry {
                ClipboardEntry::String(value) => {
                    pasted.handed(&value);
                    text.push_str(value.text());
                }
                ClipboardEntry::ExternalPaths(external) => {
                    paths.extend_from_slice(external.paths())
                }
                ClipboardEntry::Image(image) => {
                    let name = format!("image.{}", image.format.extension());
                    pictures.push((name, image.bytes));
                }
            }
        }
        let opened = rt::task::blocking(move || {
            let mut files = pictures
                .into_iter()
                .map(|(name, bytes)| crate::files::Opened::bytes(name, &bytes))
                .collect::<Result<Vec<_>, _>>()
                .map(crate::files::handles)
                .map_err(picker::fault)?;
            files.extend(picker::open_paths(paths)?);
            Ok(files)
        });
        let files = opened
            .await
            .unwrap_or_else(|error| Err(picker::fault(error.to_string())))?;
        let files = held.hold(files);
        Ok(wire::encode(&methods::Pasted { files, text }))
    });
}

#[cfg(all(test, feature = "ui"))]
mod tests {
    use super::*;
    use crate::runtime::kernel::tests::view;
    use gpui_kit::{ImageFormat, TestAppContext};

    fn heard(view: &View) -> kernel::Answer {
        let mut changes = view.replies.changes();
        let mut events = Vec::new();
        rt::task::handle().block_on(async {
            view.replies.drain_into(&mut events);
            while events.is_empty() {
                changes.changed().await.expect("the replies are alive");
                view.replies.drain_into(&mut events);
            }
        });
        match events.pop() {
            Some(wire::Event::Response { result, .. }) => result,
            other => panic!("no answer: {other:?}"),
        }
    }

    #[gpui_kit::test]
    fn a_clipboard_that_answers_later_is_waited_for(cx: &mut TestAppContext) {
        let later = |cx: &TestAppContext| {
            let (allow, allowed) = tokio::sync::oneshot::channel::<()>();
            let read = cx.background_executor.spawn(async move {
                allowed.await.expect("the person answers");
                Ok(Some(ClipboardItem::new_string("two".to_owned())))
            });
            (allow, read)
        };
        type Ask = fn(&mut View, u64, Task<Read>);
        type Words = fn(&[u8]) -> String;
        let of_read: Words = |bytes| wire::decode::<methods::Clipboard>(bytes).unwrap().text;
        let of_files: Words = |bytes| wire::decode::<methods::Pasted>(bytes).unwrap().text;
        for (ask, words) in [(text as Ask, of_read), (files as Ask, of_files)] {
            let mut view = view();
            let (allow, read) = later(cx);
            ask(&mut view, 1, read);
            cx.run_until_parked();
            let mut events = Vec::new();
            view.replies.drain_into(&mut events);
            assert_eq!(events, [], "answered before the clipboard was read");
            allow.send(()).expect("the read waits");
            cx.run_until_parked();
            let answered = heard(&view).expect("the clipboard was read");
            assert_eq!(words(&answered), "two");
        }
    }

    #[cfg(feature = "page-reader")]
    #[test]
    fn the_paste_key_gives_the_address_the_clipboard_holds_once() {
        let address = "https://example.com/copied";
        for ask in [text, files] {
            let mut view = view();
            let mut gives = |pastes: bool, held: ClipboardItem| {
                view.by_hand.given(Vec::new(), pastes);
                ask(&mut view, 1, Task::ready(Ok(Some(held))));
                heard(&view).expect("the clipboard was read");
                view.by_hand.spends(address)
            };
            let theirs = || ClipboardItem::new_string(format!("see {address}"));
            assert!(!gives(false, theirs()), "read at some other press");
            assert!(gives(true, theirs()));
            assert!(!gives(false, theirs()), "read again at the next press");
            assert!(gives(true, theirs()), "pasted anew");
            let of_a_view = by_hand::copied(format!("see {address}"));
            assert!(!gives(true, of_a_view), "a view of this app copied it");
        }
    }

    #[test]
    fn a_browser_that_hands_no_clipboard_over_is_said_to() {
        let mut view = view();
        let denied = ClipboardReadError::Denied("NotAllowedError".into());
        text(&mut view, 1, Task::ready(Err(denied)));
        let refusal = heard(&view).unwrap_err();
        assert_eq!(refusal.code, refusal::HOST_FAULT);
        assert!(refusal.message.contains("Allow it for this site"));
        text(
            &mut view,
            2,
            Task::ready(Err(ClipboardReadError::UnsupportedContent)),
        );
        let held: methods::Clipboard = wire::decode(&heard(&view).unwrap()).unwrap();
        assert_eq!(held.text, "", "what no view takes is no clipboard at all");
    }

    fn unheard(view: &View) -> bool {
        let mut events = Vec::new();
        view.replies.drain_into(&mut events);
        let is_answer = |event: &wire::Event| matches!(event, wire::Event::Response { .. });
        !events.iter().chain(&view.pending).any(is_answer)
    }

    #[gpui_kit::test]
    fn a_copy_is_done_only_once_the_clipboard_has_it(cx: &mut TestAppContext) {
        let refused = ClipboardWriteError::Denied("NotAllowedError".into());
        for answer in [Ok(()), Err(refused)] {
            let mut view = view();
            let (answers, answered) = tokio::sync::oneshot::channel::<Write>();
            let write = cx
                .background_executor
                .spawn(async move { answered.await.expect("the browser answers") });
            written(&mut view, 1, write);
            cx.run_until_parked();
            assert!(unheard(&view), "said to be copied before it was");
            answers
                .send(answer.clone())
                .expect("the write is waited for");
            cx.run_until_parked();
            let Err(refusal) = heard(&view) else {
                assert_eq!(answer, Ok(()), "a refused copy was called done");
                continue;
            };
            assert!(answer.is_err());
            assert_eq!(refusal.code, refusal::HOST_FAULT);
            assert!(refusal.message.contains("did not let this page copy"));
        }
    }

    #[test]
    fn a_copy_taken_at_once_is_answered_at_once() {
        let mut view = view();
        written(&mut view, 1, Task::ready(Ok(())));
        let done = wire::Event::Response {
            id: 1,
            result: kernel::done(),
            done: true,
        };
        assert!(view.pending.contains(&done));
    }

    #[test]
    fn a_picture_is_known_by_its_bytes_and_an_svg_by_its_name() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0];
        assert_eq!(picture_format("photo.jpg", &png), Some(ImageFormat::Png));
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 0];
        assert_eq!(picture_format("x", &jpeg), Some(ImageFormat::Jpeg));
        assert_eq!(picture_format("x", b"GIF89a.."), Some(ImageFormat::Gif));
        assert_eq!(
            picture_format("Logo.SVG", b"<svg/>"),
            Some(ImageFormat::Svg)
        );
        assert_eq!(picture_format("notes.txt", b"hello"), None);
    }
}
