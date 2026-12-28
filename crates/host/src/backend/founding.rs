//! The founder's key this device keeps.

use std::sync::Arc;

use ducktape_locale::Phrase;
use noded_client::Signer;

pub async fn founder_key(network: &str, founded: u64) -> Result<(String, Arc<dyn Signer>), Phrase> {
    let os = crate::contract::os();
    let remotes = &os.dirs().remotes;
    let keyring = noded_client::keyring::founding(os.disk(), remotes, network, founded).await?;
    match os.make_device_key(&keyring).await {
        Ok(key) => Ok((keyring, key)),
        Err(refused) => Err(refused.sentence()),
    }
}

pub async fn held_founder_key(
    keyring: Option<String>,
    network: &str,
    founded: u64,
) -> Result<(String, Arc<dyn Signer>), Phrase> {
    let os = crate::contract::os();
    let gone = || phrase!(this_device_no_longer_holds, network);
    let keyring = match keyring {
        Some(keyring) => keyring,
        None => {
            noded_client::keyring::bound(os.disk(), &os.dirs().remotes, network, founded, None)?
                .ok_or_else(gone)?
        }
    };
    let kept = os.network_keys(&keyring).await;
    match kept.map(|keys| keys.moved.or(keys.classical)) {
        Ok(Some(key)) => Ok((keyring, key)),
        Ok(None) => Err(gone()),
        Err(refused) => Err(refused.sentence()),
    }
}
