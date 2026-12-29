//! The writes one network's outbox holds, kept on the device until each has its outcome: those of a run of the app that
//! ended first (a quit, a crash, a kill) are held again, in their order, by the next. One run at a time has the turn to
//! keep them there, so none is held by two; a browser's tab is a run of its own.
use super::*;
use borsh::{BorshDeserialize, BorshSerialize};
use noded_client::fs::Answer as Asked;
use std::path::{Path, PathBuf};

pub(super) type Turn = Box<dyn Send>;

/// A write as the next run holds it again.
#[derive(Clone, Debug, PartialEq, BorshSerialize, BorshDeserialize)]
pub(super) struct Kept {
    pub(super) by: KeptBy,
    pub(super) scheme: abi::Scheme,
    pub(super) key: Vec<u8>,
    pub(super) call: methods::Call,
    pub(super) bulk: bool,
    pub(super) landing: Landing,
    pub(super) packet: Option<KeptPacket>,
    /// The blobs of each upload it names, whose custody ends once it applies.
    pub(super) uploads: Vec<BTreeSet<Digest>>,
}

impl Kept {
    fn is_later_than(&self, kept: &Self) -> bool {
        let is_of_it = (&self.by, &self.key, &self.call) == (&kept.by, &kept.key, &kept.call);
        is_of_it & (self.landing != kept.landing)
    }
}

#[derive(Clone, Debug, PartialEq, BorshSerialize, BorshDeserialize)]
pub(super) enum KeptBy {
    View {
        program: String,
        visiting: Option<abi::NetworkId>,
    },
    Outbox {
        blobs: BTreeSet<Digest>,
    },
}

#[derive(Clone, Debug, PartialEq, BorshSerialize, BorshDeserialize)]
pub(super) struct KeptPacket {
    pub(super) link: crosspond_contract::LinkId,
    pub(super) sent: Option<SentPacket>,
}

pub(super) fn kept_at(chain: &str) -> PathBuf {
    crate::runtime::store::of_network(chain, "op.writes.borsh")
}

fn turn_at(kept: &Path) -> PathBuf {
    crate::disk::beside(kept, "turn")
}

/// What was kept of `chain` is gone, its farewells too; an outbox that has the turn there now keeps its own.
pub(in crate::runtime) fn clear_kept(chain: &str) -> impl Future<Output = ()> + use<> {
    let farewells = farewell::clear_kept(chain);
    let path = kept_at(chain);
    let turn = (crate::contract::os().disk()).hold_if_free(&turn_at(&path));
    async move {
        let _ = farewells.await;
        if let Ok(Some(_turn)) = turn.await {
            let _ = crate::disk::change_private(&path, |_| Ok(None)).await;
        }
    }
}

/// Where an outbox keeps its writes, and the seat whose keys sign the ones it finds there.
pub(super) struct Place {
    path: PathBuf,
    pub(super) seat: backend::NetworkSeat,
}

impl Place {
    pub(super) fn of(seat: &backend::NetworkSeat) -> Self {
        Self {
            path: kept_at(seat.chain()),
            seat: seat.clone(),
        }
    }

    pub(super) fn turn_if_free(&self) -> Asked<Option<Turn>> {
        crate::contract::os()
            .disk()
            .hold_if_free(&turn_at(&self.path))
    }

    pub(super) fn turn_once_free(&self) -> Asked<Turn> {
        crate::contract::os().disk().hold(&turn_at(&self.path))
    }

    pub(super) async fn read(&self) -> std::io::Result<Vec<Kept>> {
        read(&self.path).await
    }
}

async fn read(path: &Path) -> std::io::Result<Vec<Kept>> {
    let kept = crate::disk::latest_or_set_aside(path, methods::decode::<Vec<Kept>>);
    Ok(kept.await?.unwrap_or_default())
}

/// The file while this run has the turn: what an earlier one left there, and what is put here since.
#[derive(Clone)]
pub(super) struct Shelf(Arc<Held>);

struct Held {
    path: PathBuf,
    writes: Mutex<BTreeMap<u64, Kept>>,
    _turn: Mutex<Turn>,
}

impl Shelf {
    /// `left`: what the file holds, by the numbers this run gave it.
    pub(super) fn at(place: Place, turn: Turn, left: BTreeMap<u64, Kept>) -> Self {
        Self(Arc::new(Held {
            path: place.path,
            writes: Mutex::new(left),
            _turn: Mutex::new(turn),
        }))
    }

    /// These writes as they stand now, by their numbers: asked of the disk at once, in the order of the calls, and
    /// answered once that landed or was refused.
    pub(super) fn put(
        &self,
        writes: Vec<(u64, Kept)>,
    ) -> impl Future<Output = std::io::Result<()>> + use<> {
        let landing = self.change(|kept| {
            let mut moves = false;
            for (number, write) in writes {
                let is_news = kept.get(&number) != Some(&write);
                if is_news {
                    kept.insert(number, write);
                }
                moves |= is_news;
            }
            moves
        });
        async move {
            if let Some(landing) = landing {
                landing.await?;
            }
            Ok(())
        }
    }

    /// `signed` put here, and whether it may be sent now: not while the device holds that write in an earlier state,
    /// which a next run would sign again. One the device has nothing of goes, so a full one stops no other write.
    pub(super) fn put_before_it_is_sent(
        &self,
        number: u64,
        signed: Kept,
    ) -> impl Future<Output = bool> + use<> {
        let put = self.put(vec![(number, signed.clone())]);
        let shelf = self.0.clone();
        async move {
            if put.await.is_ok() {
                return true;
            }
            match read(&shelf.path).await {
                Ok(there) => !there.iter().any(|kept| signed.is_later_than(kept)),
                Err(_) => false,
            }
        }
    }

    pub(super) fn take_away(&self, number: u64) {
        drop(self.change(|kept| kept.remove(&number).is_some()));
    }

    /// Once all that was asked here has landed.
    pub(super) async fn settled(self) {
        let _ = crate::disk::latest(&self.0.path).await;
    }

    fn change(
        &self,
        moves: impl FnOnce(&mut BTreeMap<u64, Kept>) -> bool,
    ) -> Option<crate::disk::Landing> {
        let mut kept = self
            .0
            .writes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        moves(&mut kept).then(|| {
            let in_order: Vec<&Kept> = kept.values().collect();
            let bytes = (!in_order.is_empty()).then(|| methods::encode(&in_order));
            crate::disk::change_private(&self.0.path, move |_| Ok(bytes.clone()))
        })
    }
}
