use super::*;
use crate::backend::halo_log::Kept;
use crate::shell::layers::tests::drawn;
use ducktape_host::backend::app_log::Launches;
use ducktape_host::contract::HaloLogRead;
use gpui_kit::{
    InputEvent as _, MouseMoveEvent, ScrollDelta, ScrollEvent, VisualTestContext, point,
};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::watch;

/// A halo log of its own, in a folder that goes with it.
pub(in crate::shell) struct Halos {
    pub(in crate::shell) log: Arc<Kept>,
    _dir: tempfile::TempDir,
}

impl Halos {
    pub(in crate::shell) fn new() -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let log = Kept::open(&Launches::of(dir.path(), "halo")).expect("a log");
        Self {
            log: Arc::new(log),
            _dir: dir,
        }
    }

    /// Writes `runs` lines, each under its number, every tenth a warning.
    pub(in crate::shell) fn write(&self, runs: Range<u32>) {
        for run in runs {
            let level = match run % 10 {
                0 => tracing::Level::WARN,
                _ => tracing::Level::INFO,
            };
            self.write_line(run, level, "a run was handed over");
        }
    }

    pub(in crate::shell) fn write_line(&self, run: u32, level: tracing::Level, message: &str) {
        let line = HaloLine {
            at: 1_790_121_600 + i64::from(run),
            level,
            target: "halo".to_owned(),
            message: message.to_owned(),
            fields: vec![("run".to_owned(), run.to_string())],
        };
        self.log.write(line).expect("a line written");
    }
}

/// A log that counts what is read of it.
pub(in crate::shell) struct Counted {
    log: Arc<Kept>,
    reads: AtomicUsize,
}

impl Counted {
    pub(in crate::shell) fn over(halos: &Halos) -> Arc<Self> {
        Arc::new(Self {
            log: halos.log.clone(),
            reads: AtomicUsize::new(0),
        })
    }

    /// How many reads were made since the last time it was asked.
    pub(in crate::shell) fn reads(&self) -> usize {
        self.reads.swap(0, Ordering::Relaxed)
    }
}

impl HaloLog for Counted {
    fn path(&self) -> &Path {
        self.log.path()
    }

    fn before(&self, place: u64) -> io::Result<HaloLogRead> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.log.before(place)
    }

    fn after(&self, place: u64) -> io::Result<HaloLogRead> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.log.after(place)
    }

    fn grows(&self) -> watch::Receiver<u64> {
        self.log.grows()
    }
}

/// Every line drawn, by its run, with where it stands.
pub(in crate::shell) fn runs(native: &mut VisualTestContext) -> Vec<(u32, [f32; 4])> {
    let rows = drawn(native).into_iter();
    rows.filter(|(role, _, _)| role == "Label" || role == "Button")
        .filter_map(|(_, name, at)| {
            let (_, run) = name.split_once("run=")?;
            Some((run.parse().ok()?, at))
        })
        .collect()
}

pub(in crate::shell) fn shows(native: &mut VisualTestContext, run: u32, high: f32) -> bool {
    let on_screen = |[_, top, _, bottom]: [f32; 4]| top >= 0. && bottom <= high;
    (runs(native).into_iter()).any(|(row, at)| row == run && on_screen(at))
}

pub(in crate::shell) fn says(native: &mut VisualTestContext, name: &str) -> bool {
    drawn(native).iter().any(|(_, said, _)| said == name)
}

pub(in crate::shell) fn click(native: &mut VisualTestContext, name: &str) {
    let shown = drawn(native);
    let Some((_, _, [left, top, right, bottom])) = shown.iter().find(|(_, said, _)| said == name)
    else {
        panic!("no {name} in {shown:?}");
    };
    let middle = point(px((left + right) / 2.), px((top + bottom) / 2.));
    native.simulate_click(middle, gpui_kit::Modifiers::none());
    native.run_until_parked();
}

/// Turns the wheel while what the log told is still on its way: nothing else runs.
pub(in crate::shell) fn wheel_amid(native: &mut VisualTestContext, down: f32) {
    let turned = ScrollEvent {
        position: point(px(200.), px(200.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-down))),
        ..Default::default()
    };
    native.update(|window, cx| {
        window.dispatch_event(turned.to_platform_input(), cx);
    });
}

pub(in crate::shell) fn wheel(native: &mut VisualTestContext, down: f32) {
    let position = point(px(200.), px(200.));
    native.simulate_event(MouseMoveEvent {
        position,
        ..Default::default()
    });
    native.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-down))),
        ..Default::default()
    });
    native.run_until_parked();
}
