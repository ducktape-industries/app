//! Share the app's log, from the Account tab: what the app took of this phone (`spent.log`) and then the app's log,
//! the older file of each first, copied into one named for this phone and the minute and handed to the OS for the
//! person to send where they choose.

use super::Root;
use ducktape_host::backend::app_log::Launches;
use ducktape_host::contract::{KeepDone, Unkeep};
use ducktape_host::locale::phrase;
use gpui_kit::Context;
use rt::time::{SystemTime, UNIX_EPOCH};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SHARES: AtomicU64 = AtomicU64::new(0);

impl Root {
    /// The log on its way to the OS, one at a time: the row takes no press until this one is answered.
    pub(super) fn share_log(&mut self, cx: &mut Context<Self>) {
        let os = ducktape_host::contract::os();
        let (Some(log), true) = (crate::os::app_log(), os.files().is_some()) else {
            self.refused(
                phrase(
                    "This build keeps no log to share.",
                    "이 빌드에는 공유할 로그가 없습니다.",
                ),
                cx,
            );
            return;
        };
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let name = name(&crate::os::phone(), seconds);
        let logs: Vec<Launches> = (crate::os::spent_log().into_iter())
            .chain([log.clone()])
            .collect();
        let cache = os.dirs().cache.clone();
        self.shares_log = true;
        cx.notify();
        cx.spawn(async move |root, cx| {
            let prepared = cx
                .background_executor()
                .spawn(async move { prepare(&logs, &cache, &name) })
                .await;
            let answer = match prepared {
                Ok(prepared) => {
                    let (told, heard) = futures::channel::oneshot::channel();
                    let done: KeepDone = Box::new(move |answer| {
                        if told.send(answer).is_err() {
                            tracing::debug!(target: "ducktape::phone", "the log's share was answered after the shell went");
                        }
                    });
                    hand(prepared, crate::os::keep_with_the_os, done);
                    heard.await.unwrap_or(Ok(false))
                }
                Err(error) => Err(error.to_string()),
            };
            root.update(cx, |root, cx| root.log_answered(answer.err(), cx))
                .unwrap_or_default();
        })
        .detach();
    }

    pub(super) fn log_answered(&mut self, wrong: Option<String>, cx: &mut Context<Self>) {
        self.shares_log = false;
        cx.notify();
        if let Some(error) = wrong {
            let said = phrase(
                format!("The log was not shared: {error}"),
                format!("로그를 공유하지 못했습니다: {error}"),
            );
            self.refused(said, cx);
        }
    }
}

struct Prepared {
    folder: PathBuf,
    path: PathBuf,
}

fn prepare(logs: &[Launches], cache: &Path, name: &str) -> std::io::Result<Prepared> {
    let folder = cache.join(format!(
        "log-share-{}",
        SHARES.fetch_add(1, Ordering::Relaxed)
    ));
    match copied(logs, &folder, name) {
        Ok(path) => Ok(Prepared { folder, path }),
        Err(error) => {
            removed(&folder);
            Err(error)
        }
    }
}

fn hand(
    prepared: Prepared,
    keep_with_the_os: impl FnOnce(&Path, KeepDone) -> Unkeep,
    done: KeepDone,
) {
    let Prepared { folder, path } = prepared;
    let unkeep = keep_with_the_os(
        &path,
        Box::new(move |answer| {
            removed(&folder);
            done(answer);
        }),
    );
    drop(unkeep);
}

fn copied(logs: &[Launches], folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    if folder.exists() {
        std::fs::remove_dir_all(folder)?;
    }
    std::fs::create_dir_all(folder)?;
    let path = folder.join(name);
    let mut copy = File::create_new(&path)?;
    for log in logs {
        log.copy_into(&mut copy)?;
    }
    copy.sync_all()?;
    Ok(path)
}

fn removed(folder: &Path) {
    if let Err(error) = std::fs::remove_dir_all(folder) {
        tracing::warn!(target: "ducktape::phone", %error, folder = %folder.display(), "a shared log's copy was not removed");
    }
}

fn name(phone: &str, seconds: u64) -> String {
    let day = ducktape_host::runtime::day(seconds, ducktape_host::locale::Tongue::English);
    let minute = seconds % 86_400 / 60;
    format!(
        "ducktape-{}-{}-{:02}{:02}Z.log",
        slug(phone),
        slug(&day),
        minute / 60,
        minute % 60
    )
}

fn slug(words: &str) -> String {
    words
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '.'))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests;
