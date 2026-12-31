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
pub const DOWNLOAD_PAGE: &str = concat!(env!("PUBLISHER_SITE"), "/download");
pub const PRIVACY_POLICY: &str = concat!(env!("PUBLISHER_SITE"), "/privacy/");
pub const CARD_PICTURE: &str = concat!(env!("PUBLISHER_SITE"), "/cards/duck.jpg");
/// Where a network's link is looked up when it names no introducer: that one's key in hex, and its address.
pub const INTRODUCER: (&str, &str) = (
    env!("PUBLISHER_INTRODUCER_KEY"),
    env!("PUBLISHER_INTRODUCER_AT"),
);
pub const APPLE_TEAM: &str = env!("PUBLISHER_APPLE_TEAM");
/// Where a crash report goes once a person sends it, and none where this publisher takes none. No other request goes there.
pub const REPORTS: Option<&str> = where_one_is_named(env!("PUBLISHER_REPORTS"));
const PROGRAMS: &str = env!("PUBLISHER_PROGRAMS");

const fn where_one_is_named(said: &str) -> Option<&str> {
    match said.is_empty() {
        true => None,
        false => Some(said),
    }
}

/// Whether this publisher makes `program`, and so can mend it: one under its own name, or one every network runs, which
/// stands under nobody's.
pub fn makes(program: &str) -> bool {
    is_under(PROGRAMS, program)
}

fn is_under(programs: &str, program: &str) -> bool {
    let own = programs
        .strip_prefix('@')
        .and_then(|own| own.strip_suffix('*'));
    !program.contains('/') || own.is_some_and(|own| program.starts_with(own))
}

#[test]
fn a_program_is_the_publishers_by_its_name() {
    for (programs, program, makes) in [
        ("@mina/*", "valset", true),
        ("@mina/*", "mina/orders", true),
        ("@mina/*", "minas/orders", false),
        ("@mina/*", "ada/orders", false),
        ("", "mina/orders", false),
        ("", "valset", true),
    ] {
        assert_eq!(is_under(programs, program), makes, "{programs} {program}");
    }
}
