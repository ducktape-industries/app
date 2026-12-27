//! An answer the node sends packed, as one zstd stream, undone as it comes.

use crate::words::own;
use crate::{Error, Result};
use bytes::{Buf as _, Bytes};
use futures::StreamExt as _;
use futures::stream::try_unfold;
use zstd::stream::raw::{Decoder, InBuffer, Operation as _, OutBuffer};
use zstd::zstd_safe::DCtx;

type Pieces = rt::BoxStream<'static, Result<Bytes>>;

/// What `packed` holds, in pieces no larger than zstd's block, however small they came.
pub(crate) fn unpacked(packed: Pieces) -> Result<Pieces> {
    let unpacking = Unpacking {
        packed,
        decoder: Decoder::new().map_err(unread)?,
        piece: Bytes::new(),
        spent: true,
    };
    Ok(Box::pin(try_unfold(unpacking, next)))
}

struct Unpacking {
    packed: Pieces,
    decoder: Decoder<'static>,
    piece: Bytes,
    /// All that `piece` holds was handed on.
    spent: bool,
}

async fn next(mut unpacking: Unpacking) -> Result<Option<(Bytes, Unpacking)>> {
    loop {
        if unpacking.spent {
            let Some(piece) = unpacking.packed.next().await else {
                return Ok(None);
            };
            unpacking.piece = piece?;
        }
        let plain = unpacking.run().map_err(unread)?;
        if !plain.is_empty() {
            return Ok(Some((plain, unpacking)));
        }
    }
}

impl Unpacking {
    fn run(&mut self) -> std::io::Result<Bytes> {
        let room = DCtx::out_size();
        let mut plain = Vec::with_capacity(room);
        let mut packed = InBuffer::around(&self.piece);
        self.decoder
            .run(&mut packed, &mut OutBuffer::around(&mut plain))?;
        let taken = packed.pos();
        self.piece.advance(taken);
        self.spent = self.piece.is_empty() && plain.len() < room;
        Ok(plain.into())
    }
}

fn unread(error: std::io::Error) -> Error {
    Error::Transport(own(error))
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use futures::TryStreamExt as _;

    fn sent(packed: Vec<u8>, piece: usize) -> Pieces {
        let pieces = Bytes::from(packed);
        let cuts = (0..pieces.len()).step_by(piece);
        let sent: Vec<Result<Bytes>> = cuts
            .map(|at| Ok(pieces.slice(at..pieces.len().min(at + piece))))
            .collect();
        Box::pin(futures::stream::iter(sent))
    }

    #[tokio::test]
    async fn a_packed_answer_is_read_wherever_it_is_cut_and_never_large_at_once() {
        let mut plain = vec![7; 3 << 20];
        plain.extend((0..1 << 20).map(|at: u32| (at.wrapping_mul(2_654_435_761) >> 24) as u8));
        let packed = zstd::encode_all(&plain[..], 3).unwrap();
        for piece in [1000, packed.len()] {
            let pieces = unpacked(sent(packed.clone(), piece)).unwrap();
            let pieces: Vec<Bytes> = pieces.try_collect().await.unwrap();
            let largest = pieces.iter().map(Bytes::len).max();
            assert!(largest <= Some(DCtx::out_size()), "{largest:?}");
            assert_eq!(pieces.concat(), plain);
        }
    }

    #[tokio::test]
    async fn a_cut_answer_gives_all_that_came_before_the_cut() {
        use zstd::stream::raw::Encoder;
        let mut encoder = Encoder::new(3).unwrap();
        let mut packed = Vec::with_capacity(1 << 10);
        let mut out = OutBuffer::around(&mut packed);
        encoder
            .run(&mut InBuffer::around(b"what came"), &mut out)
            .unwrap();
        encoder.flush(&mut out).unwrap();
        let pieces = unpacked(sent(packed, 5)).unwrap();
        let pieces: Vec<Bytes> = pieces.try_collect().await.unwrap();
        assert_eq!(pieces.concat(), b"what came");
    }

    #[tokio::test]
    async fn bytes_that_are_no_packed_answer_are_an_error() {
        let page = b"<!doctype html><html></html>".to_vec();
        let read: Result<Vec<Bytes>> = unpacked(sent(page, 1 << 10)).unwrap().try_collect().await;
        assert!(matches!(read, Err(Error::Transport(_))), "{read:?}");
    }
}
