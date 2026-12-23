//! The desktop's passkey touch: the auth page in the system browser, asked in its URL's fragment and answered by a
//! form POST to the loopback listener, the only place the page sends it (ducktape-industries/auth README).

use ducktape_host::backend::auth_page;
use ducktape_host::backend::passkey::{Answer, Touch};
use ducktape_host::contract::Passkeys;
use ducktape_host::locale::{Phrase, phrase};
use noded_client::relay::url_encode;

use super::loopback::Listener;

/// The auth page in the system browser, one page a touch.
pub(crate) struct AuthPage;

impl Passkeys for AuthPage {
    fn touch(&self, touch: Touch) -> rt::Fut<'static, Result<Answer, Phrase>> {
        Box::pin(ceremony(touch))
    }
}

fn request_url(page: &str, touch: &Touch, callback: &str) -> String {
    format!("{page}#{}&cb={}", touch.fragment(), url_encode(callback))
}

async fn ceremony(touch: Touch) -> Result<Answer, Phrase> {
    let page = auth_page();
    let listener = Listener::bind().await.map_err(|error| {
        phrase(
            format!("Couldn't listen for the browser: {error}"),
            format!("브라우저의 응답을 받을 준비를 하지 못했습니다: {error}"),
        )
    })?;
    open_browser(&request_url(&page, &touch, &listener.callback_url()))?;
    listener.wait().await
}

fn open_browser(url: &str) -> Result<(), Phrase> {
    match std::env::var_os("DUCKTAPE_BROWSER") {
        Some(command) => std::process::Command::new(command)
            .arg(url)
            .spawn()
            .map(drop)
            .map_err(|error| {
                phrase(
                    format!("Couldn't open the browser: {error}"),
                    format!("브라우저를 열지 못했습니다: {error}"),
                )
            }),
        None => match OPEN_URL.get() {
            Some(open) => {
                open(url.to_owned());
                Ok(())
            }
            None => {
                tracing::error!(target: "ducktape::auth", reason = "no_url_opener", "the browser page could not be opened");
                Ok(())
            }
        },
    }
}

static OPEN_URL: std::sync::OnceLock<fn(String)> = std::sync::OnceLock::new();

pub(crate) fn on_open_url(open: fn(String)) {
    let _ = OPEN_URL.set(open);
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
    use ducktape_host::backend::AUTH_PAGE;

    #[test]
    fn the_request_rides_the_fragment() {
        let url = request_url(
            AUTH_PAGE,
            &Touch::Get {
                challenge: [0xff; 32],
                step: "2/2",
            },
            "http://127.0.0.1:1/cb/x",
        );
        assert_eq!(
            url,
            format!(
                "{AUTH_PAGE}#op=get&challenge={}&step=2/2&cb=http%3A%2F%2F127.0.0.1%3A1%2Fcb%2Fx",
                B64.encode([0xff; 32])
            )
        );
        let create = request_url(
            AUTH_PAGE,
            &Touch::Create {
                user: [1; 40],
                name: "ada · testkit".into(),
            },
            "cb",
        );
        assert!(create.contains("&name=ada%20%C2%B7%20testkit&step=1/2&cb=cb"));
        assert!(create.contains(&format!("&user={}&", B64.encode([1; 40]))));
    }
}
