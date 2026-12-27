use std::{
    fs::File,
    os::fd::{AsRawFd, BorrowedFd, OwnedFd},
    sync::Arc,
};

use filedescriptor::Pipe;
use smol::io::AsyncWriteExt as _;
use strum::IntoEnumIterator;
use wayland_client::{Connection, protocol::wl_data_offer::WlDataOffer};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1;

use crate::linux::{
    Copied, OfferedAs,
    platform::{PIPE_READ_TIMEOUT, read_fd_with_timeout},
};
use gpui::{BackgroundExecutor, ClipboardEntry, ClipboardItem, Image, ImageFormat, hash};

/// Text mime types that we'll offer to other programs.
pub(crate) const TEXT_MIME_TYPES: [&str; 3] =
    ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
pub(crate) const FILE_LIST_MIME_TYPE: &str = "text/uri-list";

/// Text mime types that we'll accept from other programs.
pub(crate) const ALLOWED_TEXT_MIME_TYPES: [&str; 2] = ["text/plain;charset=utf-8", "UTF8_STRING"];

pub(crate) struct Clipboard {
    connection: Connection,
    executor: BackgroundExecutor,
    self_mime: String,

    // Internal clipboard
    contents: Option<Arc<Copied>>,
    primary_contents: Option<Arc<Copied>>,

    // External clipboard
    cached_read: Option<ClipboardItem>,
    current_offer: Option<DataOffer<WlDataOffer>>,
    cached_primary_read: Option<ClipboardItem>,
    current_primary_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>,
}

pub(crate) trait ReceiveData {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>);
}

impl ReceiveData for WlDataOffer {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

impl ReceiveData for ZwpPrimarySelectionOfferV1 {
    fn receive_data(&self, mime_type: String, fd: BorrowedFd<'_>) {
        self.receive(mime_type, fd);
    }
}

#[derive(Clone, Debug)]
/// Wrapper for `WlDataOffer` and `ZwpPrimarySelectionOfferV1`, used to help track mime types.
pub(crate) struct DataOffer<T: ReceiveData> {
    pub inner: T,
    mime_types: Vec<String>,
}

impl<T: ReceiveData> DataOffer<T> {
    pub fn new(offer: T) -> Self {
        Self {
            inner: offer,
            mime_types: Vec::new(),
        }
    }

    pub fn add_mime_type(&mut self, mime_type: String) {
        self.mime_types.push(mime_type)
    }

    fn has_mime_type(&self, mime_type: &str) -> bool {
        self.mime_types.iter().any(|t| t == mime_type)
    }

    fn read_bytes(&self, connection: &Connection, mime_type: &str) -> Option<Vec<u8>> {
        let pipe = Pipe::new().unwrap();
        self.inner.receive_data(mime_type.to_string(), unsafe {
            BorrowedFd::borrow_raw(pipe.write.as_raw_fd())
        });
        let fd = pipe.read;
        drop(pipe.write);

        connection.flush().unwrap();

        match read_fd_with_timeout(fd, PIPE_READ_TIMEOUT, crate::CLIPBOARD_WAIT.get().copied()) {
            Ok(bytes) => Some(bytes),
            Err(err) => {
                log::error!("error reading clipboard pipe: {err:?}");
                None
            }
        }
    }

    fn read_text(&self, connection: &Connection) -> Option<ClipboardItem> {
        let mime_type = self.mime_types.iter().find(|&mime_type| {
            ALLOWED_TEXT_MIME_TYPES
                .iter()
                .any(|&allowed| allowed == mime_type)
        })?;
        let bytes = self.read_bytes(connection, mime_type)?;
        let text_content = match String::from_utf8(bytes) {
            Ok(content) => content,
            Err(e) => {
                log::error!("Failed to convert clipboard content to UTF-8: {}", e);
                return None;
            }
        };

        // Normalize the text to unix line endings, otherwise
        // copying from eg: firefox inserts a lot of blank
        // lines, and that is super annoying.
        let result = text_content.replace("\r\n", "\n");
        Some(ClipboardItem::new_string(result))
    }

    fn read_image(&self, connection: &Connection) -> Option<ClipboardItem> {
        for format in ImageFormat::iter() {
            let mime_type = format.mime_type();
            if !self.has_mime_type(mime_type) {
                continue;
            }

            if let Some(bytes) = self.read_bytes(connection, mime_type) {
                let id = hash(&bytes);
                return Some(ClipboardItem {
                    entries: vec![ClipboardEntry::Image(Image { format, bytes, id })],
                });
            }
        }
        None
    }
}

impl Clipboard {
    pub fn new(connection: Connection, executor: BackgroundExecutor) -> Self {
        Self {
            connection,
            executor,
            self_mime: format!("pid/{}", std::process::id()),

            contents: None,
            primary_contents: None,

            cached_read: None,
            current_offer: None,
            cached_primary_read: None,
            current_primary_offer: None,
        }
    }

    pub fn set(&mut self, item: ClipboardItem) -> Vec<String> {
        let copied = self.contents.insert(Copied::new(item, &self.executor));
        offered_mime_types(copied, &self.self_mime)
    }

    pub fn set_primary(&mut self, item: ClipboardItem) -> Vec<String> {
        let copied = Copied::new(item, &self.executor);
        let copied = self.primary_contents.insert(copied);
        offered_mime_types(copied, &self.self_mime)
    }

    pub fn set_offer(&mut self, data_offer: Option<DataOffer<WlDataOffer>>) {
        self.cached_read = None;
        self.current_offer = data_offer;
    }

    pub fn set_primary_offer(&mut self, data_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>) {
        self.cached_primary_read = None;
        self.current_primary_offer = data_offer;
    }

    pub fn send(&self, mime_type: String, fd: OwnedFd) {
        self.send_copied(self.contents.clone(), mime_type, fd);
    }

    pub fn send_primary(&self, mime_type: String, fd: OwnedFd) {
        self.send_copied(self.primary_contents.clone(), mime_type, fd);
    }

    fn send_copied(&self, copied: Option<Arc<Copied>>, mime_type: String, fd: OwnedFd) {
        let Some(copied) = copied else {
            return;
        };
        self.executor
            .spawn(async move {
                if let Some(bytes) = bytes_as(&copied, &mime_type) {
                    write_to_pipe(fd, bytes).await;
                }
            })
            .detach();
    }

    pub fn send_bytes(&self, fd: OwnedFd, bytes: Vec<u8>) {
        self.executor
            .spawn(async move { write_to_pipe(fd, &bytes).await })
            .detach();
    }

    pub fn read(&mut self) -> Option<ClipboardItem> {
        let offer = self.current_offer.as_ref()?;
        if let Some(cached) = self.cached_read.clone() {
            return Some(cached);
        }

        if offer.has_mime_type(&self.self_mime) {
            return self.contents.as_ref().map(|copied| copied.item().clone());
        }

        let item = offer
            .read_text(&self.connection)
            .or_else(|| offer.read_image(&self.connection))?;

        self.cached_read = Some(item.clone());
        Some(item)
    }

    pub fn read_primary(&mut self) -> Option<ClipboardItem> {
        let offer = self.current_primary_offer.as_ref()?;
        if let Some(cached) = self.cached_primary_read.clone() {
            return Some(cached);
        }

        if offer.has_mime_type(&self.self_mime) {
            return self
                .primary_contents
                .as_ref()
                .map(|copied| copied.item().clone());
        }

        let item = offer
            .read_text(&self.connection)
            .or_else(|| offer.read_image(&self.connection))?;

        self.cached_primary_read = Some(item.clone());
        Some(item)
    }
}

fn offered_mime_types(copied: &Copied, self_mime: &str) -> Vec<String> {
    let offered = copied.offered_as().into_iter().flat_map(mime_types_of);
    let offered = offered.map(str::to_owned);
    offered.chain([self_mime.to_owned()]).collect()
}

fn mime_types_of(offered: OfferedAs) -> Vec<&'static str> {
    match offered {
        OfferedAs::Text => TEXT_MIME_TYPES.to_vec(),
        OfferedAs::Picture(format) => vec![format.mime_type()],
    }
}

fn bytes_as<'a>(copied: &'a Copied, mime_type: &str) -> Option<&'a [u8]> {
    let mut offered = copied.offered_as().into_iter();
    let asked = offered.find(|offered| mime_types_of(*offered).contains(&mime_type))?;
    copied.bytes(asked)
}

async fn write_to_pipe(fd: OwnedFd, bytes: &[u8]) {
    let written = match smol::Async::new(File::from(fd)) {
        Ok(mut pipe) => pipe.write_all(bytes).await,
        Err(error) => Err(error),
    };
    if let Err(error) = written {
        log::debug!("a program stopped reading what it asked of the clipboard: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use std::{
        io::Read as _,
        os::fd::{FromRawFd as _, IntoRawFd as _},
    };

    fn pipe() -> (File, OwnedFd) {
        let pipe = Pipe::new().unwrap();
        // SAFETY: each end is let go of by the pipe and owned here alone.
        unsafe {
            (
                File::from_raw_fd(pipe.read.into_raw_fd()),
                OwnedFd::from_raw_fd(pipe.write.into_raw_fd()),
            )
        }
    }

    #[gpui::test]
    fn each_type_offered_is_answered_with_its_own_bytes(cx: &mut TestAppContext) {
        let executor = &cx.background_executor;
        let words = Copied::new(ClipboardItem::new_string("words".to_owned()), executor);
        assert_eq!(
            offered_mime_types(&words, "pid/7"),
            [&TEXT_MIME_TYPES[..], &["pid/7"]].concat()
        );
        for mime_type in TEXT_MIME_TYPES {
            assert_eq!(bytes_as(&words, mime_type), Some(&b"words"[..]));
        }
        assert_eq!(bytes_as(&words, "image/png"), None);

        let gif = Image::from_bytes(ImageFormat::Gif, b"GIF89a".to_vec());
        let picture = Copied::new(ClipboardItem::new_image(&gif), executor);
        assert_eq!(
            offered_mime_types(&picture, "pid/7"),
            ["image/gif", "image/png", "pid/7"]
        );
        assert_eq!(bytes_as(&picture, "image/gif"), Some(&b"GIF89a"[..]));
        for mime_type in TEXT_MIME_TYPES {
            assert_eq!(bytes_as(&picture, mime_type), None);
        }
    }

    #[test]
    fn a_program_that_reads_slowly_holds_nothing_up() {
        let (mut read, write) = pipe();
        let picture = vec![7; 1 << 20];
        let mut sent = std::pin::pin!(write_to_pipe(write, &picture));
        smol::block_on(async {
            assert!(
                smol::future::poll_once(&mut sent).await.is_none(),
                "more than a pipe holds waits for its reader"
            );
        });
        let reader = std::thread::spawn(move || {
            let mut pasted = Vec::new();
            read.read_to_end(&mut pasted).unwrap();
            pasted
        });
        smol::block_on(sent);
        assert_eq!(reader.join().unwrap(), picture);
    }

    #[test]
    fn a_program_that_stops_reading_ends_the_write() {
        let (read, write) = pipe();
        drop(read);
        smol::block_on(write_to_pipe(write, &[7; 1 << 20]));
    }
}
