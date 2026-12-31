//! What a person opens a network with, however it came to this device: typed, pasted, scanned or pressed.

use ducklink::{ChainId, Lets, NetworkLink};
use ducktape_locale::Phrase;
use node_seal::reach::{Pass, Unread};
use publisher::LINKS;

use super::{by_link, open_access, reach};

const SCHEME: &str = "duck://";
/// What a page in a browser, or the system, hands a link to this app under.
const HANDED_UNDER: [&str; 3] = [LINKS, "ducktape://", SCHEME];

#[derive(Debug, PartialEq, Eq)]
pub enum Brought {
    Link(NetworkLink),
    Access(Pass),
}

impl Brought {
    /// The URL of the node to reach.
    pub fn opened(self) -> Result<String, Phrase> {
        let invited = self.invites();
        let url = match self {
            Self::Link(link) => by_link::open_link(&link)?,
            Self::Access(pass) => open_access(pass),
        };
        reach::note_invited(&url, invited);
        Ok(url)
    }

    fn invites(&self) -> bool {
        match self {
            Self::Link(link) => {
                (link.brings.as_ref()).is_some_and(|brings| matches!(brings.lets, Lets::Invited(_)))
            }
            Self::Access(pass) => pass.invite.is_some(),
        }
    }
}

/// What `text` opens a network with, or why it does not. None where it is no such thing: an address, a link to a page
/// of a network, or one to a program. Apple's systems write `duck:///#` for the `duck://#` access info begins with.
pub fn brought(text: &str) -> Option<Result<Brought, Phrase>> {
    let brought = text.trim();
    let handed = (HANDED_UNDER.iter()).find_map(|under| brought.strip_prefix(under));
    let handed = handed.map(|path| path.strip_prefix('/').unwrap_or(path));
    let handed = handed.map(|path| format!("{SCHEME}{path}"));
    let link = handed.as_deref().unwrap_or(brought);
    if names_a_network(link) {
        let link = NetworkLink::meant(link)?;
        return Some(link.map(Brought::Link).map_err(|refused| unread(&refused)));
    }
    match Pass::read(link) {
        Ok(pass) => Some(Ok(Brought::Access(pass))),
        Err(Unread::Prefix) => None,
        Err(Unread::Unsigned) => Some(Err(phrase!(this_link_adds_a_computer))),
        Err(Unread::Letters | Unread::Shape | Unread::Signature) => {
            Some(Err(phrase!(this_link_was_cut_short)))
        }
    }
}

pub fn opens_a_network(text: &str) -> bool {
    brought(text).is_some()
}

/// What `text`, written into the field that asks for a network, opens one with: what [`brought`] reads, or a
/// network's name alone, as people say and copy it, which opens as its link does. A dot or a port makes it an address,
/// and so does `http://` before the name of a computer that reads as a network's. A link pressed or scanned is never a
/// name alone.
pub fn written(text: &str) -> Option<Result<Brought, Phrase>> {
    let text = text.trim();
    let is_a_name = !text.contains('#') && text.to_ascii_lowercase().parse::<ChainId>().is_ok();
    match is_a_name {
        true => brought(&format!("{SCHEME}{text}")),
        false => brought(text),
    }
}

pub fn opens_as_written(text: &str) -> bool {
    written(text).is_some()
}

/// Whether `text`, as the code another device shows for its network, leads there: what opens a network, or the web
/// address of one that has no link, with nothing after it, as a page of somebody else's site has.
pub fn leads_to_a_network(text: &str) -> bool {
    opens_a_network(text) || is_a_web_address_alone(text.trim())
}

fn is_a_web_address_alone(text: &str) -> bool {
    let address = url::Url::parse(text).ok();
    address.is_some_and(|address| {
        let is_the_whole_site =
            address.path() == "/" && address.query().is_none() && address.fragment().is_none();
        address.scheme() == "https" && address.has_host() && is_the_whole_site
    })
}

fn names_a_network(text: &str) -> bool {
    let Some((scheme, named)) = text.split_at_checked(SCHEME.len()) else {
        return false;
    };
    let (named, letters) = match named.split_once('#') {
        Some((named, letters)) => (named, Some(letters)),
        None => (named, None),
    };
    let named = named.strip_suffix('/').unwrap_or(named);
    let is_one_name = !named.is_empty() && !named.contains('/');
    let is_a_network = letters.is_some() || named.to_ascii_lowercase().parse::<ChainId>().is_ok();
    scheme.eq_ignore_ascii_case(SCHEME) && is_one_name && is_a_network
}

fn unread(refused: &ducklink::Refused) -> Phrase {
    match refused.reason == abi::reason::UNSUPPORTED {
        true => phrase!(this_link_was_made_by),
        false => phrase!(this_link_was_cut_short),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NETWORK: &str = "duck://tls-65e87242";

    fn named(text: &str) -> Option<String> {
        match brought(text)? {
            Ok(Brought::Link(link)) => Some(link.to_string()),
            _ => None,
        }
    }

    #[test]
    fn a_networks_link_is_read_in_each_form_it_comes_in() {
        for written in [
            "duck://tls-65e87242",
            " duck://tls-65e87242/\n",
            "DUCK://TLS-65E87242",
        ] {
            assert_eq!(named(written).as_deref(), Some(NETWORK), "{written}");
        }
        for under in HANDED_UNDER {
            let handed = format!("{under}tls-65e87242");
            assert_eq!(named(&handed).as_deref(), Some(NETWORK), "{handed}");
        }
    }

    #[test]
    fn what_opens_no_network_is_left_to_whoever_reads_it() {
        for other in [
            "duck://tls-65e87242/@ducktape-industries/pages/7",
            "duck://chat",
            "duck://chat/general",
            "tls-65e87242",
            "https://example.org",
            "",
        ] {
            assert!(!opens_a_network(other), "{other}");
        }
    }

    #[test]
    fn a_networks_name_written_alone_opens_it_as_its_link_does() {
        let link = brought(NETWORK);
        for name in ["tls-65e87242", " TLS-65E87242\n", "Tls-65E87242"] {
            assert_eq!(written(name), link, "{name:?}");
            assert_eq!(brought(name), None, "pressed or scanned: {name:?}");
        }
        for address in [
            "tls-65e87242.local",
            "tls-65e87242.example.com",
            "tls-65e87242:8545",
            "http://tls-65e87242",
            "tls-65e87242/",
            "tls#65e87242",
            "tls-65e8724",
            "garage",
            "localhost",
        ] {
            assert!(!opens_as_written(address), "{address}");
        }
    }

    #[test]
    fn a_code_leads_to_a_network_by_its_link_or_by_a_web_address_alone() {
        for leads in [
            "duck://garage-65e87242",
            "https://garage.ducktape.industries",
            "https://garage.example.org:8443/\n",
        ] {
            assert!(leads_to_a_network(leads), "{leads}");
        }
        for other in [
            "https://example.org/menu",
            "https://example.org/?table=4",
            "https://example.org/#lunch",
            "http://example.org",
            "WIFI:S:garage;;",
            "",
        ] {
            assert!(!leads_to_a_network(other), "{other}");
        }
    }

    #[test]
    fn a_link_cut_short_says_so() {
        for cut in [
            "duck://tls-65e87242#ab",
            "duck://#DNVQBG36DJEMZESZFY",
            "duck://#DNVQBG36DJ, hello",
        ] {
            let said = Some(Err(phrase!(this_link_was_cut_short)));
            assert_eq!(brought(cut), said, "{cut}");
        }
    }
}
