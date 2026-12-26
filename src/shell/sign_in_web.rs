//! The desktop's password step as the browser answers it: a page's key is the
//! browser's own and never under a password, so the step says how to sign in.

use super::entities::Account;
use ducktape_host::locale::Both;
use gpui_kit::Context;

const BY_CODE: Both<&str> = Both::new(
    "In the browser, sign in with a passkey, recovery words or another device.",
    "브라우저에서는 패스키, 복구 단어 또는 다른 기기로 로그인하세요.",
);

pub(crate) fn unlock(account: &mut Account, _: String, cx: &mut Context<Account>) {
    account.fail(BY_CODE, cx);
}
