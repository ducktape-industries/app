//! The log this computer's halos write, `halo.log` and the `halo.previous.log` it turned over from:
//! a line of JSON per event, and each line's place in it, counted from the oldest byte kept as the
//! app opened, so a place names the same line after the files turn.
use std::fs::File;
use std::io::{self, Write as _};
use std::ops::Range;
use std::os::unix::fs::FileExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use ducktape_host::backend::app_log::{Launches, Log, Room};
use ducktape_host::contract::{HaloLine, HaloLog, HaloLogLine, HaloLogRead};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// What one read asks of the file, the size std reads a file by (`std::io::BufReader`).
const READ: u64 = 8 * 1024;

pub(crate) struct Kept {
    path: PathBuf,
    files: Mutex<Files>,
    grown: watch::Sender<u64>,
}

struct Files {
    log: Log,
    previous: Option<Piece>,
    this: Piece,
}

#[derive(Clone)]
struct Piece {
    places: Range<u64>,
    file: Arc<File>,
}

#[derive(Serialize, Deserialize)]
struct Written {
    at: i64,
    level: String,
    target: String,
    message: String,
    fields: Vec<(String, String)>,
}

impl Kept {
    pub(crate) fn open(launches: &Launches) -> io::Result<Self> {
        let previous = match File::open(launches.previous()) {
            Ok(file) => Some(Piece::from(0, Arc::new(file))?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let log = launches.resume()?;
        let from = previous.as_ref().map_or(0, |piece| piece.places.end);
        let this = Piece::from(from, log.file())?;
        Ok(Self {
            path: launches.path().to_path_buf(),
            grown: watch::Sender::new(this.places.end),
            files: Mutex::new(Files {
                log,
                previous,
                this,
            }),
        })
    }

    pub(crate) fn write(&self, line: HaloLine) -> io::Result<()> {
        let mut text = serde_json::to_vec(&Written::from(line))?;
        text.push(b'\n');
        let (written, end) = {
            let mut files = self.files();
            let written = files.write(&text);
            (written, files.this.places.end)
        };
        self.grown.send_replace(end);
        written
    }

    fn files(&self) -> MutexGuard<'_, Files> {
        self.files
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn pieces(&self) -> [Option<Piece>; 2] {
        let files = self.files();
        [files.previous.clone(), Some(files.this.clone())]
    }
}

impl Files {
    fn write(&mut self, text: &[u8]) -> io::Result<()> {
        if self.log.make_room(text.len() as u64)? == Room::InAnotherFile {
            let next = Piece::from(self.this.places.end, self.log.file())?;
            self.previous = Some(std::mem::replace(&mut self.this, next));
        }
        let written = (&*self.this.file).write_all(text);
        self.this.places.end = self.this.places.start + self.this.file.metadata()?.len();
        written
    }
}

impl Piece {
    fn from(start: u64, file: Arc<File>) -> io::Result<Self> {
        let end = start + file.metadata()?.len();
        Ok(Self {
            places: start..end,
            file,
        })
    }

    fn bytes(&self, places: Range<u64>) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; (places.end - places.start) as usize];
        self.file
            .read_exact_at(&mut bytes, places.start - self.places.start)?;
        Ok(bytes)
    }

    fn before(&self, place: u64) -> io::Result<HaloLogRead> {
        let end = place.min(self.places.end);
        let mut asked = READ;
        loop {
            let start = end.saturating_sub(asked).max(self.places.start);
            let bytes = self.bytes(start..end)?;
            let whole_from = match start == self.places.start {
                true => Some(0),
                false => (bytes.iter().position(|byte| *byte == b'\n'))
                    .map(|cut| cut + 1)
                    .filter(|from| *from < bytes.len()),
            };
            if let Some(from) = whole_from {
                let reached = start + from as u64;
                return Ok(HaloLogRead {
                    lines: lines(&bytes[from..], reached),
                    reached,
                });
            }
            asked *= 2;
        }
    }

    fn after(&self, place: u64) -> io::Result<HaloLogRead> {
        let start = place.max(self.places.start);
        let mut asked = READ;
        loop {
            let end = (start + asked).min(self.places.end);
            let bytes = self.bytes(start..end)?;
            let whole_to = match end == self.places.end {
                true => Some(bytes.len()),
                false => (bytes.iter().rposition(|byte| *byte == b'\n')).map(|cut| cut + 1),
            };
            if let Some(to) = whole_to {
                return Ok(HaloLogRead {
                    lines: lines(&bytes[..to], start),
                    reached: start + to as u64,
                });
            }
            asked *= 2;
        }
    }
}

impl HaloLog for Kept {
    fn path(&self) -> &Path {
        &self.path
    }

    fn before(&self, place: u64) -> io::Result<HaloLogRead> {
        let pieces = self.pieces();
        let holds = |piece: &&Piece| piece.places.start < place && !piece.places.is_empty();
        match pieces.iter().flatten().rev().find(holds) {
            Some(piece) => piece.before(place),
            None => Ok(HaloLogRead::nothing_at(place)),
        }
    }

    fn after(&self, place: u64) -> io::Result<HaloLogRead> {
        let pieces = self.pieces();
        let holds = |piece: &&Piece| place < piece.places.end && !piece.places.is_empty();
        match pieces.iter().flatten().find(holds) {
            Some(piece) => piece.after(place),
            None => Ok(HaloLogRead::nothing_at(place)),
        }
    }

    fn grows(&self) -> watch::Receiver<u64> {
        self.grown.subscribe()
    }
}

fn lines(bytes: &[u8], from: u64) -> Vec<HaloLogLine> {
    let mut place = from;
    let mut lines = Vec::new();
    for text in bytes.split_inclusive(|byte| *byte == b'\n') {
        let read = serde_json::from_slice::<Written>(text).ok();
        if let Some(line) = read.and_then(Written::line) {
            lines.push(HaloLogLine { place, line });
        }
        place += text.len() as u64;
    }
    lines
}

impl From<HaloLine> for Written {
    fn from(line: HaloLine) -> Self {
        Self {
            at: line.at,
            level: line.level.to_string(),
            target: line.target,
            message: line.message,
            fields: line.fields,
        }
    }
}

impl Written {
    fn line(self) -> Option<HaloLine> {
        Some(HaloLine {
            at: self.at,
            level: self.level.parse().ok()?,
            target: self.target,
            message: self.message,
            fields: self.fields,
        })
    }
}

#[cfg(test)]
mod tests;
