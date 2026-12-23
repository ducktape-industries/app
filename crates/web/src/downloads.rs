//! A page's downloads: the file each saves to in the downloads folder, how far
//! each has got, and which were just saved whole.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ducktape_locale::{Tongue, Words};

thread_local! {
    static IN_FLIGHT_TARGETS: RefCell<HashSet<PathBuf>> = RefCell::default();
}

/// Whether a page may download: an artifact (a fenced `duck://` page) never does, so a
/// program's page saves nothing to this machine.
pub(crate) fn may_download(fenced: bool) -> bool {
    !fenced
}

/// One download a page started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Download {
    pub(crate) id: u32,
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) progress: Progress,
}

/// How far a download has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    /// Bytes received so far, and the whole when the server named it.
    Receiving { received: u64, total: Option<u64> },
    /// Saved whole at its path.
    Saved,
    /// Cancelled or cut off before it was whole.
    Failed,
}

impl Progress {
    pub(crate) fn fraction(self) -> Option<f32> {
        match self {
            Progress::Receiving {
                received,
                total: Some(total),
            } if total > 0 => Some((received as f64 / total as f64).min(1.) as f32),
            Progress::Saved => Some(1.),
            _ => None,
        }
    }

    pub(crate) fn ended(self) -> bool {
        !matches!(self, Progress::Receiving { .. })
    }

    pub(crate) fn said(self, t: Tongue) -> Words {
        match self {
            Progress::Receiving {
                received,
                total: Some(total),
            } => {
                let (received, total) = (megabytes(received), megabytes(total));
                t.says(
                    format!("{received} of {total}"),
                    format!("{total} 중 {received}"),
                )
            }
            Progress::Receiving {
                received,
                total: None,
            } => Words::as_is(megabytes(received)),
            Progress::Saved => t.says("Saved in Downloads", "다운로드에 저장했습니다"),
            Progress::Failed => t.says("Failed", "실패"),
        }
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.)
}

/// What CEF told of a download in one update.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Told {
    pub(crate) id: u32,
    pub(crate) received: i64,
    pub(crate) total: i64,
    pub(crate) complete: bool,
    pub(crate) stopped: bool,
}

/// Every download of one page, oldest first, and the files saved whole since
/// the page last took them.
#[derive(Default)]
pub(crate) struct Downloads {
    rows: Vec<Download>,
    saved: Vec<PathBuf>,
}

impl Downloads {
    pub(crate) fn rows(&self) -> &[Download] {
        &self.rows
    }

    /// Starts download `id` of the file the server suggests, in `folder`:
    /// answers the path it saves to, a name no file and no download still
    /// under way in any page holds.
    pub(crate) fn begin(&mut self, id: u32, folder: &Path, suggested: &str) -> PathBuf {
        if let Some(row) = self.rows.iter().find(|row| row.id == id) {
            return row.path.clone();
        }
        let held = |path: &Path| {
            path.exists() || IN_FLIGHT_TARGETS.with_borrow(|targets| targets.contains(path))
        };
        let path = target(folder, suggested, held);
        IN_FLIGHT_TARGETS.with_borrow_mut(|targets| targets.insert(path.clone()));
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.rows.push(Download {
            id,
            name,
            path: path.clone(),
            progress: Progress::Receiving {
                received: 0,
                total: None,
            },
        });
        path
    }

    /// Takes an update of a download begun here; answers whether its row
    /// changed. A row that ended stays as it ended.
    pub(crate) fn update(&mut self, told: Told) -> bool {
        let Some(row) = self.rows.iter_mut().find(|row| row.id == told.id) else {
            return false;
        };
        if row.progress.ended() {
            return false;
        }
        let progress = match (told.complete, told.stopped) {
            (true, _) => Progress::Saved,
            (false, true) => Progress::Failed,
            (false, false) => Progress::Receiving {
                received: u64::try_from(told.received).unwrap_or_default(),
                total: u64::try_from(told.total).ok().filter(|total| *total > 0),
            },
        };
        let moved = row.progress != progress;
        if progress == Progress::Saved {
            self.saved.push(row.path.clone());
        }
        if progress.ended() {
            IN_FLIGHT_TARGETS.with_borrow_mut(|targets| targets.remove(&row.path));
        }
        row.progress = progress;
        moved
    }

    /// The files saved whole since the last take.
    pub(crate) fn take_saved(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.saved)
    }

    /// Drops an ended download's row; its file stays.
    pub(crate) fn dismiss(&mut self, id: u32) {
        self.rows
            .retain(|row| row.id != id || !row.progress.ended());
    }
}

/// The folder downloads save to: `Downloads` in the home folder.
pub(crate) fn folder() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Downloads")
}

/// The path a download of `suggested` saves to in `folder`: its own name
/// when nothing `held` there has it, else the first `name (n).ext` free.
pub(crate) fn target(folder: &Path, suggested: &str, held: impl Fn(&Path) -> bool) -> PathBuf {
    let name = Path::new(suggested)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "download".to_owned());
    let first = folder.join(&name);
    if !held(&first) {
        return first;
    }
    let (stem, extension) = split(&name);
    (1u64..)
        .map(|n| folder.join(format!("{stem} ({n}){extension}")))
        .find(|path| !held(path))
        .unwrap_or(first)
}

fn split(name: &str) -> (&str, &str) {
    let compound = name
        .strip_suffix(".gz")
        .or_else(|| name.strip_suffix(".xz"))
        .or_else(|| name.strip_suffix(".bz2"))
        .or_else(|| name.strip_suffix(".zst"))
        .and_then(|rest| rest.strip_suffix(".tar"));
    let at = match compound {
        Some(rest) if !rest.is_empty() => Some(rest.len()),
        _ => name.rfind('.').filter(|at| *at > 0),
    };
    match at {
        Some(at) => name.split_at(at),
        None => (name, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn receiving(id: u32, received: i64, total: i64) -> Told {
        Told {
            id,
            received,
            total,
            complete: false,
            stopped: false,
        }
    }

    #[test]
    fn a_download_saves_under_its_own_name_while_that_is_free() {
        let folder = Path::new("/home/kevin/Downloads");
        let path = target(folder, "Ducktape.tar.gz", |_| false);
        assert_eq!(path, folder.join("Ducktape.tar.gz"));
    }

    #[test]
    fn a_taken_name_gets_the_first_free_number_before_its_extension() {
        let folder = Path::new("/d");
        let taken: HashSet<PathBuf> = ["/d/report.pdf", "/d/report (1).pdf"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let path = target(folder, "report.pdf", |path| taken.contains(path));
        assert_eq!(path, folder.join("report (2).pdf"));
        let archive = target(folder, "app.tar.gz", |path| {
            path == Path::new("/d/app.tar.gz")
        });
        assert_eq!(archive, folder.join("app (1).tar.gz"));
        let bare = target(folder, "README", |path| path == Path::new("/d/README"));
        assert_eq!(bare, folder.join("README (1)"));
        let hidden = target(folder, ".env", |path| path == Path::new("/d/.env"));
        assert_eq!(hidden, folder.join(".env (1)"));
    }

    #[test]
    fn a_suggested_name_never_leaves_the_folder() {
        let folder = Path::new("/d");
        assert_eq!(
            target(folder, "../../etc/passwd", |_| false),
            folder.join("passwd")
        );
        assert_eq!(target(folder, "", |_| false), folder.join("download"));
        assert_eq!(target(folder, "..", |_| false), folder.join("download"));
    }

    #[test]
    fn two_downloads_of_one_name_save_to_two_files() {
        let mut downloads = Downloads::default();
        let folder = Path::new("/nonexistent-j790");
        let first = downloads.begin(1, folder, "a.zip");
        let second = downloads.begin(2, folder, "a.zip");
        assert_eq!(first, folder.join("a.zip"));
        assert_eq!(second, folder.join("a (1).zip"));
        assert_eq!(
            downloads.begin(1, folder, "a.zip"),
            first,
            "a download asked again keeps its path"
        );
    }

    #[test]
    fn a_download_reports_its_progress_then_is_saved_once() {
        let mut downloads = Downloads::default();
        let path = downloads.begin(7, Path::new("/nonexistent-j790"), "big.dmg");
        assert!(downloads.update(receiving(7, 250, 1000)));
        assert_eq!(downloads.rows()[0].progress.fraction(), Some(0.25));
        assert_eq!(
            downloads.rows()[0].progress.said(Tongue::English),
            "0.0 MB of 0.0 MB"
        );
        assert!(
            !downloads.update(receiving(7, 250, 1000)),
            "an update that moves nothing changes nothing"
        );
        assert!(downloads.take_saved().is_empty());
        let done = Told {
            complete: true,
            ..receiving(7, 1000, 1000)
        };
        assert!(downloads.update(done));
        assert_eq!(downloads.rows()[0].progress, Progress::Saved);
        assert_eq!(downloads.take_saved(), vec![path]);
        assert!(!downloads.update(done), "a saved download stays saved");
        assert!(
            downloads.take_saved().is_empty(),
            "and is shown in the file manager once"
        );
    }

    #[test]
    fn a_stopped_download_fails_and_shows_nothing() {
        let mut downloads = Downloads::default();
        downloads.begin(3, Path::new("/nonexistent-j790"), "x.bin");
        let stopped = Told {
            stopped: true,
            ..receiving(3, 10, 0)
        };
        assert!(downloads.update(stopped));
        assert_eq!(downloads.rows()[0].progress, Progress::Failed);
        assert!(downloads.take_saved().is_empty());
        assert!(!downloads.update(receiving(3, 20, 0)));
    }

    #[test]
    fn an_unknown_total_has_no_fraction_and_says_what_arrived() {
        let progress = Progress::Receiving {
            received: 2_500_000,
            total: None,
        };
        assert_eq!(progress.fraction(), None);
        assert_eq!(progress.said(Tongue::Korean), "2.5 MB");
        let mut downloads = Downloads::default();
        downloads.begin(4, Path::new("/nonexistent-j790"), "s.iso");
        downloads.update(receiving(4, 2_500_000, -1));
        assert_eq!(downloads.rows()[0].progress, progress);
    }

    #[test]
    fn only_an_ended_download_is_dismissed() {
        let mut downloads = Downloads::default();
        let folder = Path::new("/nonexistent-j790");
        downloads.begin(1, folder, "a");
        downloads.begin(2, folder, "b");
        downloads.update(Told {
            complete: true,
            ..receiving(2, 1, 1)
        });
        downloads.dismiss(1);
        downloads.dismiss(2);
        let left: Vec<u32> = downloads.rows().iter().map(|row| row.id).collect();
        assert_eq!(left, vec![1]);
    }

    #[test]
    fn two_pages_downloading_one_name_at_once_save_to_two_files() {
        let folder = Path::new("/nonexistent-j790-pages");
        let (mut one, mut other) = (Downloads::default(), Downloads::default());
        let first = one.begin(1, folder, "same.zip");
        let second = other.begin(1, folder, "same.zip");
        assert_eq!(first, folder.join("same.zip"));
        assert_eq!(second, folder.join("same (1).zip"));
        one.update(Told {
            stopped: true,
            ..receiving(1, 0, 0)
        });
        let third = Downloads::default().begin(2, folder, "same.zip");
        assert_eq!(third, first, "a download that ended frees its name");
    }

    #[test]
    fn only_a_page_outside_the_fence_downloads() {
        assert!(may_download(false), "a web page downloads");
        assert!(!may_download(true), "an artifact saves nothing");
    }

    #[test]
    fn an_update_of_a_download_not_begun_here_is_ignored() {
        let mut downloads = Downloads::default();
        assert!(!downloads.update(receiving(9, 1, 2)));
        assert!(downloads.rows().is_empty());
    }
}
