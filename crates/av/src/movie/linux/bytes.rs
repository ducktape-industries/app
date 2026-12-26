//! A film's bytes as its player takes them: read a block at a time, a few blocks kept, so that a play holds the part it
//! is at and never the whole file. Each read is numbered, so what a read let go still sends lands nowhere.
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Arc, mpsc};

use ducktape_locale::{Both, Phrase};

use super::News;
use crate::movie::MovieBytes;

const BLOCK: u64 = 1 << 20;

/// How many blocks are kept past those one ask takes: the sound's and the pictures' stand apart in the file.
const KEPT: usize = 4;

pub(super) const CUT_SHORT: Both<&str> = Both::new(
    "fewer bytes of it came than its file holds",
    "파일에 있는 것보다 적은 바이트가 왔습니다",
);

pub(super) struct Blocks {
    from: Arc<dyn MovieBytes>,
    tell: mpsc::Sender<News>,
    length: u64,
    ahead: u64,
    kept: BTreeMap<u64, Block>,
    /// The most blocks one ask took.
    widest: usize,
    reads: u64,
    takes: u64,
}

struct Block {
    read: u64,
    wants: u64,
    bytes: Vec<u8>,
    taken: u64,
    _reading: Option<Box<dyn Send>>,
}

impl Block {
    fn holds(&self, part: &Range<usize>) -> bool {
        self.bytes.len() >= part.end
    }
}

fn part(block: u64, range: &Range<u64>) -> Range<usize> {
    let starts = block * BLOCK;
    let from = range.start.saturating_sub(starts);
    let to = (range.end - starts).min(BLOCK);
    from as usize..to as usize
}

impl Blocks {
    pub(super) fn new(from: Arc<dyn MovieBytes>, length: u64, tell: mpsc::Sender<News>) -> Self {
        Self {
            from,
            tell,
            length,
            ahead: 0,
            kept: BTreeMap::new(),
            widest: 0,
            reads: 0,
            takes: 0,
        }
    }

    #[cfg(test)]
    pub(super) fn kept(&self) -> usize {
        self.kept.len()
    }

    /// Reads one block past what is taken, from now on.
    pub(super) fn read_ahead(&mut self) {
        self.ahead = 1;
    }

    /// The bytes of `range`, which the file holds, or none until the blocks they are in have come.
    pub(super) fn take(&mut self, range: Range<u64>) -> Option<Vec<u8>> {
        self.takes += 1;
        let blocks = range.start / BLOCK..=(range.end - 1) / BLOCK;
        let asked = *blocks.start()..=blocks.end() + self.ahead;
        self.widest = self.widest.max(asked.clone().count());
        for block in asked {
            self.ask(block);
        }
        let parts = blocks.map(|block| (&self.kept[&block], part(block, &range)));
        if !parts.clone().all(|(block, part)| block.holds(&part)) {
            return None;
        }
        let mut taken = Vec::with_capacity((range.end - range.start) as usize);
        parts.for_each(|(block, part)| taken.extend_from_slice(&block.bytes[part]));
        Some(taken)
    }

    pub(super) fn landed(&mut self, read: u64, piece: &[u8]) {
        if let Some(block) = self.kept.values_mut().find(|block| block.read == read) {
            block.bytes.extend_from_slice(piece);
        }
    }

    pub(super) fn over(&mut self, read: u64, how: Result<(), Phrase>) -> Result<(), Phrase> {
        let Some(block) = self.kept.values_mut().find(|block| block.read == read) else {
            return Ok(());
        };
        block._reading = None;
        how?;
        match block.bytes.len() as u64 == block.wants {
            true => Ok(()),
            false => Err(CUT_SHORT.into()),
        }
    }

    fn ask(&mut self, block: u64) {
        let starts = block * BLOCK;
        if starts >= self.length {
            return;
        }
        if let Some(kept) = self.kept.get_mut(&block) {
            kept.taken = self.takes;
            return;
        }
        self.let_go();
        self.reads += 1;
        let (read, wants) = (self.reads, (self.length - starts).min(BLOCK));
        let (pieces, end) = (self.tell.clone(), self.tell.clone());
        let piece = Box::new(move |piece: &[u8]| {
            let _ = pieces.send(News::Landed(read, piece.to_vec()));
        });
        let end = Box::new(move |how| {
            let _ = end.send(News::Read(read, how));
        });
        let reading = self.from.read(starts, wants, piece, end);
        let asked = Block {
            read,
            wants,
            bytes: Vec::new(),
            taken: self.takes,
            _reading: Some(reading),
        };
        self.kept.insert(block, asked);
    }

    fn let_go(&mut self) {
        while self.kept.len() >= self.widest + KEPT {
            let unasked = self.kept.iter().filter(|(_, kept)| kept.taken < self.takes);
            let oldest = unasked.min_by_key(|(_, kept)| kept.taken);
            let Some(block) = oldest.map(|(block, _)| *block) else {
                return;
            };
            self.kept.remove(&block);
        }
    }
}
