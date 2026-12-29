//! The farewells left on one network, kept on the device until each is said or taken back: one whose app ended
//! first (a crash, a kill, a quit cut short) is said by the next run to reach the network with its key seated.
//! A browser's tabs share the file, so each holds what it left there for as long as it runs.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type Left = BTreeMap<u64, (Vec<u8>, String, methods::Call)>;

/// One farewell's place in the file. Dropped, it is taken back there; once going ([`Kept::going`]), it
/// stays until it was said.
pub(super) struct Kept {
    entry: Arc<Mutex<Entry>>,
    going: bool,
}

struct Entry {
    path: PathBuf,
    number: u64,
    place: Place,
}

enum Place {
    Unwritten,
    Written(Hold),
    TakenBack,
}

type Hold = Option<Box<dyn Send>>;

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn spoken_for() -> std::sync::MutexGuard<'static, BTreeSet<u64>> {
    static SPOKEN_FOR: Mutex<BTreeSet<u64>> = Mutex::new(BTreeSet::new());
    locked(&SPOKEN_FOR)
}

pub(super) fn path(chain: &str) -> PathBuf {
    crate::runtime::store::of_network(chain, "op.farewells.borsh")
}

pub(in super::super) fn clear_kept(chain: &str) -> crate::disk::Landing {
    crate::disk::change_private(&path(chain), |_| Ok(None))
}

async fn hold(path: &Path, number: u64) -> Hold {
    if !cfg!(feature = "browser") {
        return None;
    }
    let name = crate::disk::beside(path, &number.to_string());
    let held = crate::contract::os().disk().hold(&name);
    held.await.ok()
}

fn change(path: &Path, change: impl Fn(&mut Left) + Send + Sync + 'static) -> crate::disk::Landing {
    crate::disk::change_private(path, move |bytes| {
        let mut left = match bytes {
            Some(bytes) => methods::decode::<Left>(bytes).map_err(crate::disk::unreadable)?,
            None => Left::new(),
        };
        change(&mut left);
        Ok((!left.is_empty()).then(|| methods::encode(&left)))
    })
}

pub(super) async fn read(path: &Path) -> Left {
    let kept = crate::disk::latest_or_set_aside(path, methods::decode::<Left>);
    kept.await.ok().flatten().unwrap_or_default()
}

impl Kept {
    pub(super) fn new(path: PathBuf) -> Self {
        let number = rand::random();
        spoken_for().insert(number);
        Self::at(path, number, Place::Unwritten)
    }

    fn at(path: PathBuf, number: u64, place: Place) -> Self {
        let entry = Entry {
            path,
            number,
            place,
        };
        Self {
            entry: Arc::new(Mutex::new(entry)),
            going: false,
        }
    }

    pub(super) fn write(
        &self,
        key: Vec<u8>,
        program: &'static str,
        call: methods::Call,
    ) -> impl Future<Output = ()> + use<> {
        let entry = self.entry.clone();
        async move {
            let (path, number) = {
                let entry = locked(&entry);
                (entry.path.clone(), entry.number)
            };
            let held = hold(&path, number).await;
            let mut entry = locked(&entry);
            if matches!(entry.place, Place::TakenBack) {
                return;
            }
            entry.place = Place::Written(held);
            drop(change(&path, move |left| {
                left.insert(number, (key.clone(), program.to_owned(), call.clone()));
            }));
        }
    }

    pub(super) async fn found(path: &Path, number: u64) -> Option<Self> {
        if !spoken_for().insert(number) {
            return None;
        }
        let kept = Self::at(path.to_owned(), number, Place::Unwritten).going();
        let held = hold(path, number).await;
        let still_there = read(path).await.contains_key(&number);
        locked(&kept.entry).place = Place::Written(held);
        still_there.then_some(kept)
    }

    pub(super) fn going(mut self) -> Self {
        self.going = true;
        self
    }

    pub(super) fn said(mut self) {
        self.going = false;
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let mut entry = locked(&self.entry);
        spoken_for().remove(&entry.number);
        if self.going {
            return;
        }
        let Place::Written(held) = std::mem::replace(&mut entry.place, Place::TakenBack) else {
            return;
        };
        let number = entry.number;
        let landing = change(&entry.path, move |left| {
            left.remove(&number);
        });
        if held.is_some() {
            rt::task::spawn(async move {
                let _ = landing.await;
                drop(held);
            });
        }
    }
}
