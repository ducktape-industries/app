//! The app's log, one format on every shell: tracing's lines at `info` and what `RUST_LOG` adds,
//! without colour, and a panic's place and backtrace among them as `app_panic`, kept in `app.log`
//! and `app.previous.log`, each turned over before a line would take it past `BYTES_PER_FILE`;
//! the lines a shell keeps itself, such as the desktop's halos', go to its own log and not here.

use same_file::Handle;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::Metadata;
use tracing_subscriber::filter::{FilterExt as _, filter_fn};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, Layer, Registry};

const BYTES_PER_FILE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Launches {
    this: PathBuf,
    previous: PathBuf,
    bytes_per_file: u64,
}

impl Launches {
    pub fn in_dir(dir: &Path) -> Self {
        Self::of(dir, "app")
    }

    /// The log `name` in `dir`: `<name>.log` and `<name>.previous.log`.
    pub fn of(dir: &Path, name: &str) -> Self {
        Self::bounded(dir, name, BYTES_PER_FILE)
    }

    pub fn bounded(dir: &Path, name: &str, bytes_per_file: u64) -> Self {
        Self {
            this: dir.join(format!("{name}.log")),
            previous: dir.join(format!("{name}.previous.log")),
            bytes_per_file,
        }
    }

    pub fn path(&self) -> &Path {
        &self.this
    }

    pub fn previous(&self) -> &Path {
        &self.previous
    }

    pub fn begin(&self) -> io::Result<Log> {
        self.made_dir()?;
        self.turn()?;
        self.opened()
    }

    pub fn resume(&self) -> io::Result<Log> {
        self.made_dir()?;
        self.opened()
    }

    fn made_dir(&self) -> io::Result<()> {
        match self.this.parent() {
            Some(dir) => std::fs::create_dir_all(dir),
            None => Ok(()),
        }
    }

    fn turn(&self) -> io::Result<()> {
        match std::fs::rename(&self.this, &self.previous) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn opened(&self) -> io::Result<Log> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .read(true)
            .open(&self.this)?;
        let held = Handle::from_file(file.try_clone()?)?;
        Ok(Log {
            launches: self.clone(),
            file: Arc::new(file),
            held,
        })
    }

    pub fn copy_into(&self, copy: &mut File) -> io::Result<()> {
        for path in [&self.previous, &self.this] {
            match File::open(path) {
                Ok(mut log) => {
                    io::copy(&mut log, copy)?;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Log {
    launches: Launches,
    file: Arc<File>,
    held: Handle,
}

/// Where the log's next line goes, once there is room for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    InThisFile,
    InAnotherFile,
}

impl Log {
    fn holds_the_path(&self) -> io::Result<bool> {
        match Handle::from_path(&self.launches.this) {
            Ok(named) => Ok(named == self.held),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn reopened(&mut self) -> io::Result<()> {
        *self = self.launches.opened()?;
        Ok(())
    }

    /// The file the lines go to now, for reading what it holds and appending to it.
    pub fn file(&self) -> Arc<File> {
        self.file.clone()
    }

    /// Makes room for `bytes` more: another file where this one is no longer the path's, or would
    /// pass its bound.
    pub fn make_room(&mut self, bytes: u64) -> io::Result<Room> {
        let named = self.holds_the_path()?;
        if !named {
            self.reopened()?;
        }
        let held = self.file.metadata()?.len();
        let would_pass_the_bound = held.saturating_add(bytes) > self.launches.bytes_per_file;
        let holds_lines = held > 0;
        let turns = would_pass_the_bound && holds_lines;
        if turns {
            self.launches.turn()?;
            self.reopened()?;
        }
        Ok(match named && !turns {
            true => Room::InThisFile,
            false => Room::InAnotherFile,
        })
    }
}

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.make_room(bytes.len() as u64)?;
        (&*self.file).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.file).flush()
    }
}

/// The lines a shell keeps in a log of its own.
pub struct ShellLines {
    pub takes: fn(&Metadata<'_>) -> bool,
    pub keeps: Box<dyn Layer<Registry> + Send + Sync>,
}

pub fn install(log: Option<Log>, stderr: bool, shell: Option<ShellLines>) {
    let taken = shell.as_ref().map_or(none as Takes, |shell| shell.takes);
    let to_stderr = stderr.then(|| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(io::stderr)
            .with_filter(filter())
    });
    let _ = tracing_subscriber::registry()
        .with(shell.map(|shell| {
            let takes: Takes = shell.takes;
            shell.keeps.with_filter(filter().and(filter_fn(takes)))
        }))
        .with(log.map(|log| file_layer(log, taken)))
        .with(to_stderr)
        .try_init();
    install_panic_hook();
}

type Takes = fn(&Metadata<'_>) -> bool;

fn none(_: &Metadata<'_>) -> bool {
    false
}

fn filter() -> EnvFilter {
    let env = std::env::var("RUST_LOG").unwrap_or_default();
    EnvFilter::builder()
        .parse(format!("info,{env}"))
        .unwrap_or_else(|_| EnvFilter::new("info"))
}

fn file_layer<S>(log: Log, taken: Takes) -> impl Layer<S>
where
    S: tracing::Subscriber + for<'span> tracing_subscriber::registry::LookupSpan<'span>,
{
    tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(log))
        .with_filter(filter().and(filter_fn(move |line| !taken(line))))
}

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|at| format!("{}:{}:{}", at.file(), at.line(), at.column()))
            .unwrap_or_default();
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(
            target: "ducktape::app",
            event = "app_panic",
            thread = std::thread::current().name().unwrap_or("?"),
            payload = info.payload_as_str().unwrap_or("non-string panic payload"),
            location,
            backtrace = %backtrace,
            "panicked at: {info}"
        );
        #[cfg(feature = "ui")]
        crate::crash::panicked(info, &backtrace);
        default(info);
    }));
}

#[cfg(test)]
mod tests;
