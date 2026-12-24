//! The auth host's relay slots, `/r/<id>`: a one-shot mailbox — POST
//! stores a `result`, GET hands it out once, 204 until then. Two devices
//! joining pass a request and a consent through two slots named from the
//! code ([`slot`], [`post`], [`take`]).

use std::time::Duration;

use base64::Engine as _;
use ducktape_locale::{Phrase, phrase};

pub const FORM: &str = "application/x-www-form-urlencoded";
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use sha2::{Digest as _, Sha256};

/// How often a slot is asked for its answer.
pub const POLL: Duration = Duration::from_millis(1500);

fn slot_url(page: &str, id: &str) -> Result<String, Phrase> {
    let mut url = url::Url::parse(page).map_err(|error| {
        phrase(
            format!("The auth host address is unusable: {error}"),
            format!("인증 호스트 주소를 쓸 수 없습니다: {error}"),
        )
    })?;
    url.set_path(&format!("/r/{id}"));
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.into())
}

/// The relay slot for one side of a code: `request` (new → old) or
/// `consent` (old → new).
pub fn slot(page: &str, code: &str, side: &str) -> Result<String, Phrase> {
    let mut hash = Sha256::new();
    hash.update(b"ducktape:link:v1\0");
    hash.update(side.as_bytes());
    hash.update(b"\0");
    hash.update(code.as_bytes());
    slot_url(page, &B64.encode(hash.finalize()))
}

/// `json` into the slot at `url`, over the connection's `http`.
pub async fn post(client: &crate::Client, url: &str, json: String) -> Result<(), Phrase> {
    let reply = client
        .http()
        .post_text(url, FORM, format!("result={}", url_encode(&json)))
        .await
        .map_err(|_| {
            phrase(
                "Can't reach the auth host. Check the connection and try again.",
                "인증 호스트에 연결할 수 없습니다. 연결 상태를 확인하고 다시 시도하세요.",
            )
        })?;
    match (200..300).contains(&reply.status()) {
        true => Ok(()),
        false => Err(phrase(
            format!("The auth host refused the message ({}).", reply.said()),
            format!("인증 호스트가 메시지를 받지 않았습니다 ({}).", reply.said()),
        )),
    }
}

/// One GET of a slot, over the connection's `http`: its message, or `None`
/// while nothing has arrived.
pub async fn take(client: &crate::Client, url: &str) -> Result<Option<String>, Phrase> {
    let reply = client.http().get(url).await.map_err(|_| {
        phrase(
            "Can't reach the auth host.",
            "인증 호스트에 연결할 수 없습니다.",
        )
    })?;
    match reply.status() {
        200 => reply
            .bytes()
            .await
            .map(|bytes| Some(String::from_utf8_lossy(&bytes).into_owned()))
            .map_err(|_| {
                phrase(
                    "Lost the message on the way.",
                    "메시지를 받는 도중에 끊겼습니다.",
                )
            }),
        204 => Ok(None),
        _ => Err(phrase(
            format!("The auth host refused ({}).", reply.said()),
            format!("인증 호스트가 거절했습니다 ({}).", reply.said()),
        )),
    }
}

/// RFC 3986's unreserved characters as they are, every other byte
/// percent-encoded: how a value rides to the auth host, as a form field
/// or in the page URL's fragment.
pub fn url_encode(value: &str) -> String {
    value
        .bytes()
        .map(
            |byte| match byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                true => (byte as char).to_string(),
                false => format!("%{byte:02X}"),
            },
        )
        .collect()
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn the_two_sides_of_a_code_are_different_slots() {
        let page = "https://auth.test/";
        let request = slot(page, "KQ4M9XPT", "request").unwrap();
        let consent = slot(page, "KQ4M9XPT", "consent").unwrap();
        assert_ne!(request, consent);
        let id = request.rsplit('/').next().unwrap();
        assert_eq!(id.len(), 43);
        assert!(request.starts_with("https://auth.test/r/"));
    }
}
