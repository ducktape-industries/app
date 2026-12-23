//! iOS: the shared screen through ReplayKit. The app's broadcast extension (`phone/ios/Broadcast`) captures the
//! whole screen in its own process and sends its pictures as BGRA rows to a loopback port this side listens on only
//! while a share waits, after the share's token; [`Broadcaster`] hands both to it and shows the system's picker.
#![cfg_attr(not(target_os = "ios"), allow(dead_code))]
use ducktape_locale::{Phrase, phrase};
use std::io::Read;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;

use crate::backend::{CAMERA_STOP_POLL_INTERVAL, Got, Source};
use crate::feed::{CameraFeed, Picture, Status};
use crate::screen::rows_to_bgra;

pub const TOKEN: usize = 16;
const SIDE: u32 = 4096;

pub struct Broadcaster {
    pub pick: fn(port: u16) -> Option<[u8; TOKEN]>,
}

static BROADCASTER: OnceLock<Broadcaster> = OnceLock::new();

pub fn broadcasts_through(broadcaster: Broadcaster) {
    let _ = BROADCASTER.set(broadcaster);
}

pub(crate) struct Screen {
    stream: TcpStream,
    pictures: mpsc::Receiver<Result<Picture, Status>>,
    shown: bool,
}

fn failed(error: std::io::Error) -> Status {
    Status::failed(&error)
}

pub(crate) fn open(feed: &Arc<CameraFeed>) -> Result<Screen, Status> {
    let broadcaster = BROADCASTER.get().ok_or(Status::NoDevice)?;
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    feed.once_stopped(move || {
        let _ = TcpStream::connect(("127.0.0.1", port));
    });
    let token = (broadcaster.pick)(port).ok_or_else(|| {
        Status::Failed(phrase(
            "The screen share could not be offered.",
            "화면 공유를 시작할 수 없었습니다.",
        ))
    })?;
    let stream = first_admitted(&listener, &token, feed)?;
    drop(listener);
    let reader = stream.try_clone().map_err(failed)?;
    let (tell, pictures) = mpsc::channel();
    std::thread::Builder::new()
        .name("av-broadcast".into())
        .spawn(move || read(reader, &tell))
        .map_err(failed)?;
    Ok(Screen {
        stream,
        pictures,
        shown: false,
    })
}

fn first_admitted(
    listener: &TcpListener,
    token: &[u8; TOKEN],
    feed: &CameraFeed,
) -> Result<TcpStream, Status> {
    loop {
        let (stream, _) = listener.accept().map_err(failed)?;
        if feed.stop.load(Ordering::Relaxed) {
            return Err(Status::Gone(Phrase::default()));
        }
        if let Some(stream) = admitted(stream, token) {
            return Ok(stream);
        }
    }
}

fn admitted(mut stream: TcpStream, token: &[u8; TOKEN]) -> Option<TcpStream> {
    stream
        .set_read_timeout(Some(CAMERA_STOP_POLL_INTERVAL))
        .ok()?;
    let mut heard = [0; TOKEN];
    stream.read_exact(&mut heard).ok()?;
    stream.set_read_timeout(None).ok()?;
    (heard == *token).then_some(stream)
}

fn read(mut stream: TcpStream, tell: &mpsc::Sender<Result<Picture, Status>>) {
    loop {
        let picture = next_picture(&mut stream);
        let ended = picture.is_err();
        if tell.send(picture).is_err() || ended {
            return;
        }
    }
}

fn next_picture(stream: &mut impl Read) -> Result<Picture, Status> {
    let gone = |_| Status::Gone(Phrase::default());
    let mut header = [0; 12];
    stream.read_exact(&mut header).map_err(gone)?;
    let word = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let (width, height, row) = (word(0), word(4), word(8) as usize);
    let fits = (1..=SIDE).contains(&width) && (1..=SIDE).contains(&height);
    if !fits || row != width as usize * 4 {
        return Err(Status::Failed(phrase(
            "The screen share sent a picture no screen has the size of.",
            "화면 공유가 화면 크기에 맞지 않는 영상을 보냈습니다.",
        )));
    }
    let mut rows = vec![0; row * height as usize];
    stream.read_exact(&mut rows).map_err(gone)?;
    rows_to_bgra(&rows, row, width, height, false).ok_or_else(|| {
        Status::Failed(phrase(
            "The screen share sent only part of a picture.",
            "화면 공유가 영상을 일부만 보냈습니다.",
        ))
    })
}

impl Source for Screen {
    fn next(&mut self, wait: Duration, wanted: bool, _: bool) -> Result<Got, Status> {
        let mut latest = match self.pictures.recv_timeout(wait) {
            Ok(picture) => picture?,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                return Ok(if self.shown { Got::Frame } else { Got::Nothing });
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Status::Gone(Phrase::default()));
            }
        };
        while let Ok(picture) = self.pictures.try_recv() {
            latest = picture?;
        }
        self.shown = true;
        Ok(if wanted {
            Got::Picture(latest)
        } else {
            Got::Frame
        })
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use ducktape_locale::Phrase;
    use std::io::Write as _;
    use std::net::{TcpListener, TcpStream};

    use super::{TOKEN, admitted, first_admitted, next_picture};
    use crate::feed::{CameraFeed, Status};
    use std::sync::Arc;

    #[test]
    fn a_picture_reads_as_its_header_says() {
        let mut sent = vec![1, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0];
        sent.extend([1, 2, 3, 0, 4, 5, 6, 0]);
        let picture = next_picture(&mut sent.as_slice()).unwrap();
        assert_eq!((picture.width, picture.height), (1, 2));
        assert_eq!(picture.bgra, [1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn a_closed_broadcast_is_gone() {
        let cut = [1, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0, 1, 2];
        assert_eq!(
            next_picture(&mut cut.as_slice()),
            Err(Status::Gone(Phrase::default()))
        );
        assert_eq!(
            next_picture(&mut [].as_slice()),
            Err(Status::Gone(Phrase::default()))
        );
    }

    #[test]
    fn a_header_of_no_screen_fails_before_anything_is_kept() {
        let narrow = [2, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0];
        assert!(matches!(
            next_picture(&mut narrow.as_slice()),
            Err(Status::Failed(_))
        ));
        let huge = [255, 255, 255, 255, 255, 255, 255, 255, 252, 255, 255, 255];
        assert!(matches!(
            next_picture(&mut huge.as_slice()),
            Err(Status::Failed(_))
        ));
        let empty = [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0];
        assert!(matches!(
            next_picture(&mut empty.as_slice()),
            Err(Status::Failed(_))
        ));
    }

    #[test]
    fn a_share_let_go_ends_its_wait_for_the_broadcast() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let at = listener.local_addr().unwrap();
        let feed = Arc::new(CameraFeed::default());
        feed.once_stopped(move || _ = TcpStream::connect(at));
        let lease = feed.stopping();
        let waits = feed.clone();
        let waiting =
            std::thread::spawn(move || first_admitted(&listener, &[7; TOKEN], &waits).map(|_| ()));
        lease.end();
        assert_eq!(
            waiting.join().unwrap(),
            Err(Status::Gone(Phrase::default()))
        );
    }

    #[test]
    fn only_the_peer_with_the_token_is_admitted() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let at = listener.local_addr().unwrap();
        let token = [7; TOKEN];
        let mut stranger = TcpStream::connect(at).unwrap();
        stranger.write_all(&[8; TOKEN]).unwrap();
        assert!(admitted(listener.accept().unwrap().0, &token).is_none());
        let _silent = TcpStream::connect(at).unwrap();
        assert!(admitted(listener.accept().unwrap().0, &token).is_none());
        let mut ours = TcpStream::connect(at).unwrap();
        ours.write_all(&token).unwrap();
        assert!(admitted(listener.accept().unwrap().0, &token).is_some());
    }
}
