//! The desktop's own sign-in step, driven through `Account`'s callbacks:
//! the one that needs what only the desktop links (the key crate's
//! password-locked files). It has the shape the launcher's fields call
//! (`fn(&mut Account, [String,] &mut Context<Account>)`), beside
//! `Account`'s own methods.

use super::entities::{Account, Secret, spawn_on_runtime};
use crate::backend;
use gpui_kit::Context;

pub(crate) fn unlock(account: &mut Account, password: String, cx: &mut Context<Account>) {
    if !account.unlock(cx) || !account.get().key_exists {
        return;
    }
    if password.is_empty() {
        return account.fail("Type this key's password first.", cx);
    }
    let password = Secret::new(password);
    let keyring = account.keyring().to_owned();
    let network = account.network().to_owned();
    let work = async move {
        let opened =
            tokio::task::spawn_blocking(move || backend::open_password_locked(&keyring, &password))
                .await
                .unwrap_or_else(|_| Err("opening this device's key did not finish".into()));
        match opened {
            Ok(key) => Ok(backend::seat_key(&network, std::sync::Arc::new(key)).await),
            Err(error) => Err(backend::user_error(error)),
        }
    };
    let call = spawn_on_runtime(cx, work, |account, opened, cx| match opened {
        Ok(pubkey) => account.unlocked(pubkey, cx),
        Err(error) => account.unlock_failed(error, cx),
    });
    account.begin_call(call, cx);
}
