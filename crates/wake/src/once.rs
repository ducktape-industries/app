//! Which of two told a notice on this device: its push, which the push's handler shows, or the app's own banner. They
//! run apart and either may be first, so each keeps what it told where the other looks before it rings. The handler
//! keeps the pushes that came (`tells`), and the app raises no banner beside one (`came`). The app, as the person leaves
//! it, keeps its banners whose push has not come (`leaves`), and that push then takes the banner's place without a sound
//! (`bannered`). Neither is silent for one it only expects.
use std::collections::{BTreeMap, BTreeSet};

use ducktape_locale::Phrase;
use push_role::{Opened, What};

use crate::kept::{held, news};
use crate::talks::through;
use crate::{Items, Network};

/// The app's banners by the id of the push that tells the same (`Woken::id`), each by the id its OS keeps it under.
const BANNERED: &str = "push-bannered";

fn came_at(chain: &str) -> String {
    format!("push-came:{chain}")
}

/// The handler's: the push that `opened` came here and tells its notice. Those the app was told of since go.
pub(crate) async fn tells(
    items: &dyn Items,
    network: &Network,
    opened: &Opened,
) -> Result<(), Phrase> {
    let &Opened::Told {
        change: told,
        what: What::Notice,
        ..
    } = opened
    else {
        return Ok(());
    };
    let through = through(items, network).await;
    let change = |kept: Option<Vec<u8>>| {
        let mut came: BTreeSet<u64> = held(kept.as_deref());
        came.retain(|change| *change > through);
        came.insert(told);
        news(kept.as_deref(), &came)
    };
    items
        .change(&came_at(&network.chain), Box::new(change))
        .await
}

/// Whether a push came here that tells the notice `change` of `chain`.
pub async fn came(items: &dyn Items, chain: &str, change: u64) -> bool {
    let kept = items.get(&came_at(chain)).await.ok().flatten();
    let came: BTreeSet<u64> = held(kept.as_deref());
    came.contains(&change)
}

/// The app's: the person leaves it with `banners` raised whose push has not come.
pub async fn leaves(items: &dyn Items, banners: &BTreeMap<String, String>) -> Result<(), Phrase> {
    let left = |kept: Option<Vec<u8>>| news(kept.as_deref(), banners);
    items.change(BANNERED, Box::new(left)).await
}

/// The app's banner of the notice the push `id` tells, by its OS's id, where it told it before the person left.
pub async fn bannered(items: &dyn Items, id: &str) -> Option<String> {
    let kept = items.get(BANNERED).await.ok().flatten();
    let mut banners: BTreeMap<String, String> = held(kept.as_deref());
    banners.remove(id)
}
