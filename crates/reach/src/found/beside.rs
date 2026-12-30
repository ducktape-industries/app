//! A computer this device goes to itself, at the addresses it knows of it: from a network both are on, where nobody
//! introduces the two, or where it is on the internet. It says of its network what an introducer would, by a card of its
//! own (`card_of`).

use noded_client::Client;
use noded_client::endpoint::UNADDRESSED;
use noded_client::ways::{Carried, Links, Opened, Opener};

use super::*;

/// Has `halo` dial each of `computers` at every address it names.
pub(super) fn tells_where(halo: &Halo, computers: &[Computer]) {
    for Computer { key, at } in computers {
        if let Ok(computer) = PublicKey::decode(Copying(key.as_slice())) {
            halo.peer_at(&computer, at.clone());
        }
    }
}

/// The card `computer` gives over its link with `halo`, where it is its own and of the network that is `sought`.
pub(super) async fn card_of(
    halo: &Arc<Halo>,
    computer: &PublicKey,
    sought: &Sought,
) -> Result<Known, Nowhere> {
    let Sought::Known(goes_by) = sought else {
        return Err(Nowhere::Another);
    };
    let base = Base {
        url: format!("https://{:016x}{UNADDRESSED}", rand::random::<u64>()),
        at: At::Nowhere,
    };
    let client = Client::new(&base.url);
    let mut leading = Leading::by(Arc::new(Itself {
        halo: halo.clone(),
        computer: computer.clone(),
    }));
    leading.from(vec![base]);
    let found = client.card_since(goes_by.set).await.map_err(|why| {
        tracing::info!(%computer, %why, "a computer gave no card of its network");
        Nowhere::Away
    })?;
    sought.opened_by(&found, computer).map_err(|why| {
        tracing::info!(%computer, %why, "a computer is of another network than the link that names it");
        Nowhere::Another
    })
}

/// Opens each stream to `computer` over its link with `halo`, however far this device's reach says it has come.
struct Itself {
    halo: Arc<Halo>,
    computer: PublicKey,
}

impl Opener for Itself {
    fn open(&self) -> Opened {
        let (halo, computer) = (self.halo.clone(), self.computer.clone());
        Box::pin(async move {
            let plane = halo.plane();
            let stream = plane.open(halo_lane::LANE, &computer, Class::Client, &[]);
            let stream = stream.await.map_err(|error| {
                io::Error::new(io::ErrorKind::NotConnected, Told(untaken(&own(error))))
            })?;
            Ok(Box::new(Box::pin(stream)) as Box<dyn Carried>)
        })
    }

    fn links(&self, stands: bool) -> Links {
        let (halo, computer) = (self.halo.clone(), self.computer.clone());
        Box::pin(async move {
            match stands {
                true => halo.linked(&computer).await,
                false => halo.unlinked(&computer).await,
            }
        })
    }
}
