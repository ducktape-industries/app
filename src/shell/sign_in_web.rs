//! The desktop's password step as the browser answers it: a page's key is the
//! browser's own and never under a password, so the step says how to sign in.

use super::entities::Account;
use gpui_kit::Context;

const BY_CODE: &str = "In the browser, sign in with a passkey, a recovery key or another device.";
const BY_CODE_KO: &str = "브라우저에서는 패스키, 복구 키 또는 다른 기기로 로그인하세요.";

pub(crate) fn unlock(account: &mut Account, _: String, cx: &mut Context<Account>) {
    let said = ducktape_host::locale::Tongue::of(cx).says(BY_CODE, BY_CODE_KO);
    account.fail(said, cx);
}
