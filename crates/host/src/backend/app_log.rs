//! The app's log, one format on every shell: tracing's lines at `info` and what `RUST_LOG` adds,
//! without colour, and a panic's place and backtrace among them as `app_panic`, kept in `app.log`
//! and `app.previous.log`, each turned over before a line would take it past `BYTES_PER_FILE`;
//! a shell's own layer, such as the desktop's halo lines, hears the same lines.

use same_file::Handle;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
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
        Self::bounded(dir, BYTES_PER_FILE)
    }

    fn bounded(dir: &Path, bytes_per_file: u64) -> Self {
        Self {
            this: dir.join("app.log"),
            previous: dir.join("app.previous.log"),
            bytes_per_file,
        }
    }

    pub fn path(&self) -> &Path {
        &self.this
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
            .open(&self.this)?;
        let held = Handle::from_file(file.try_clone()?)?;
        Ok(Log {
            launches: self.clone(),
            file,
            held,
        })
    }

    pub fn copy_to(&self, to: &Path) -> io::Result<()> {
        let mut copy = File::create_new(to)?;
        for path in [&self.previous, &self.this] {
            match File::open(path) {
                Ok(mut log) => {
                    io::copy(&mut log, &mut copy)?;
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        copy.sync_all()
    }
}

#[derive(Debug)]
pub struct Log {
    launches: Launches,
    file: File,
    held: Handle,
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
}

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.holds_the_path()? {
            self.reopened()?;
        }
        let held = self.file.metadata()?.len();
        let would_pass_the_bound =
            held.saturating_add(bytes.len() as u64) > self.launches.bytes_per_file;
        let holds_lines = held > 0;
        let turns = would_pass_the_bound && holds_lines;
        if turns {
            self.launches.turn()?;
            self.reopened()?;
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

pub fn install(
    log: Option<Log>,
    stderr: bool,
    shell: Option<Box<dyn Layer<Registry> + Send + Sync>>,
) {
    let to_stderr = stderr.then(|| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(io::stderr)
            .with_filter(filter())
    });
    let _ = tracing_subscriber::registry()
        .with(shell.map(|shell| shell.with_filter(filter())))
        .with(log.map(file_layer))
        .with(to_stderr)
        .try_init();
    install_panic_hook();
}

fn filter() -> EnvFilter {
    let env = std::env::var("RUST_LOG").unwrap_or_default();
    EnvFilter::builder()
        .parse(format!("info,{env}"))
        .unwrap_or_else(|_| EnvFilter::new("info"))
}

fn file_layer<S>(log: Log) -> impl Layer<S>
where
    S: tracing::Subscriber + for<'span> tracing_subscriber::registry::LookupSpan<'span>,
{
    tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(std::sync::Mutex::new(log))
        .with_filter(filter())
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
        default(info);
    }));
}

#[cfg(test)]
mod tests;
