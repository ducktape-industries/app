//! The desktop's password step as the browser answers it: a page's key is the
//! browser's own and never under a password, so the step says how to sign in.

use super::entities::Account;
use ducktape_host::locale::Phrase;
use gpui_kit::Context;

const BY_CODE: Phrase = crate::sentences::in_browser_sign_in_with;

pub(crate) fn unlock(account: &mut Account, _: String, cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}
