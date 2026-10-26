//! The desktop's sign-in steps as the browser answers them: a page signs in
//! with the code its banner shows, so each step says so on the account.

use super::entities::Account;
use gpui_kit::Context;

const BY_CODE: &str = "In the browser, sign in with the code at the top of the page.";

pub(crate) fn unlock(account: &mut Account, _: String, cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}

pub(crate) fn recovery_key_start(account: &mut Account, cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}

pub(crate) fn phrase_check(account: &mut Account, _: [String; 3], cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}

pub(crate) fn recover_submit(account: &mut Account, _: String, cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}

pub(crate) fn passkey_create(account: &mut Account, _: String, cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}

pub(crate) fn passkey_sign_in(account: &mut Account, cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}
