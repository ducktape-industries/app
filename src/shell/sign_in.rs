//! The desktop's own sign-in step, driven through `Account`'s callbacks:
//! the one that needs what only the desktop links (the key crate's
//! password-locked files). It has the shape the launcher's fields call
//! (`fn(&mut Account, [String,] &mut Context<Account>)`), beside
//! `Account`'s own methods.

use super::entities::{Account, Secret, spawn_on_runtime};
use crate::backend;
use gpui_kit::Context;

pub(crate) fn unlock(account: &mut Account, password: String, cx: &mut Context<Account>) {
    let password_kept = account.get().key == backend::KeySeat::Password;
    if !account.unlock(cx) || !password_kept {
        return;
    }
    if password.is_empty() {
        return account.fail("Type this key's password first.", cx);
    }
    let password = Secret::new(password);
    let keyring = account.keyring().to_owned();
    let network = account.network().to_owned();
    let opener = async move {
        let opened = tokio::task::spawn_blocking(move || {
            backend::open_password_locked(&keyring, &network, &password)
        })
        .await
        .unwrap_or_else(|_| Err("opening this device's key did not finish".into()));
        match opened {
            Ok(key) => {
                let key: std::sync::Arc<dyn noded_client::Signer> = std::sync::Arc::new(key);
                (Ok(Some(key)), Ok(()))
            }
            Err(error) => (Ok(None), Err(backend::user_error(error))),
        }
    };
    let Some(work) = backend::open_with(account.network(), true, opener) else {
        return;
    };
    spawn_on_runtime(cx, work, |account, said, cx| match said {
        Some(Err(error)) => {
            account.seat_moved(cx);
            account.unlock_failed(error, cx)
        }
        Some(Ok(())) | None => account.seat_moved(cx),
    })
    .detach();
    account.seat_moved(cx);
}
