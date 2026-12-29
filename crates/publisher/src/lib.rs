//! Who publishes this app: the repository's `publisher.env`, and the addresses under what it names.

/// Each channel's manifest and the archives it names.
pub const APP_RELEASES: &str = concat!(env!("PUBLISHER_DOWNLOADS"), "/app/");
/// The one ducktape node release, core's stable, which an app of either channel founds a network with.
pub const NODE_RELEASE: &str = concat!(env!("PUBLISHER_DOWNLOADS"), "/ducktape");
/// The ed25519 key releases are signed by, in hex.
pub const RELEASE_KEY: &str = env!("PUBLISHER_RELEASE_KEY");
/// The page passkeys are made and used on: its host is the RP ID each is scoped to for good.
pub const AUTH_PAGE: &str = env!("PUBLISHER_AUTH_PAGE");
/// The web address of a `duck://` link, which a phone opens in the app.
pub const LINKS: &str = concat!(env!("PUBLISHER_SITE"), "/link/");
pub const PRIVACY_POLICY: &str = concat!(env!("PUBLISHER_SITE"), "/privacy/");
pub const CARD_PICTURE: &str = concat!(env!("PUBLISHER_SITE"), "/cards/duck.jpg");
/// Where a network's link is looked up when it names no introducer: that one's key in hex, and its address.
pub const INTRODUCER: (&str, &str) = (
    env!("PUBLISHER_INTRODUCER_KEY"),
    env!("PUBLISHER_INTRODUCER_AT"),
);
pub const APPLE_TEAM: &str = env!("PUBLISHER_APPLE_TEAM");
