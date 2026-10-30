//! A passkey onto an account from the launcher's account step: the host's flows (`backend::passkey`), each touch
//! the shell's own.

use super::entities::{Account, spawn_on_runtime};
use crate::backend;
use gpui_kit::Context;

pub(crate) fn create(account: &mut Account, name: String, cx: &mut Context<Account>) {
    run(account, Some(name), cx);
}

pub(crate) fn sign_in(account: &mut Account, cx: &mut Context<Account>) {
    run(account, None, cx);
}

fn run(account: &mut Account, create: Option<String>, cx: &mut Context<Account>) {
    let Some(name) = account.passkey_begin(create, cx) else {
        return;
    };
    let (client, network, pubkey) = (
        account.client(),
        account.network().to_owned(),
        account.get().signer_key.clone(),
    );
    let work = async move {
        match &name {
            Some(name) => backend::passkey::create_account(&client, &network, name).await,
            None => backend::passkey::sign_in(&client, &network).await,
        }
        .map(|()| pubkey)
    };
    let ceremony = spawn_on_runtime(cx, work, |account, joined, cx| match joined {
        Ok(pubkey) => account.passkey_done(pubkey, cx),
        Err(error) => account.passkey_failed(error, cx),
    });
    account.hold_passkey(ceremony);
}
