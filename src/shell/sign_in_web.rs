//! The desktop's password step as the browser answers it: a page's key is the
//! browser's own and never under a password, so the step says how to sign in.

use super::entities::Account;
use gpui_kit::Context;

const BY_CODE: &str = "In the browser, sign in with a passkey, a recovery key or another device.";

pub(crate) fn unlock(account: &mut Account, _: String, cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}
