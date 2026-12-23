//! The clipboard, read and written on the window thread for one view.
//! `clipboard.files` reads what a paste would take: the files and
//! pictures on it, held for the view as a pick's are (`picker`), and its
//! text, in one answer, since the paste key is one activation.
#[cfg(feature = "ui")]
use super::Seat;
use super::View;
use super::wire::{
    self,
    methods::{self, Capability, refusal},
};
#[cfg(feature = "ui")]
use super::{kernel, picker};
#[cfg(feature = "ui")]
use gpui_kit::{ClipboardEntry, Context};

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
                let mut text = String::new();
                if let Some(item) = cx.read_from_clipboard() {
                    for entry in item.entries() {
                        if let ClipboardEntry::String(value) = entry {
                            text.push_str(value.text());
                        }
                    }
                }
                view.reply(id, Ok(wire::encode(&methods::Clipboard { text })));
            }
            Request::Write(text) => {
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                view.done(id);
            }
            Request::Files => files(view, id, cx),
            Request::Image(picture) => image(view, id, picture, cx),
        }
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
                cx.update(|cx| cx.write_to_clipboard(item));
                kernel::done()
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
fn files(view: &mut View, id: u64, cx: &mut Context<Seat>) {
    let (mut text, mut paths, mut pictures) = (String::new(), Vec::new(), Vec::new());
    if let Some(item) = cx.read_from_clipboard() {
        for entry in item.entries() {
            match entry {
                ClipboardEntry::String(value) => text.push_str(value.text()),
                ClipboardEntry::ExternalPaths(external) => {
                    paths.extend_from_slice(external.paths())
                }
                ClipboardEntry::Image(image) => {
                    let name = format!("image.{}", image.format.extension());
                    pictures.push((name, image.bytes.clone()));
                }
            }
        }
    }
    let held = view.picker.held();
    kernel::spawn_reply(view, id, async move {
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
    use super::picture_format;
    use gpui_kit::ImageFormat;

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
