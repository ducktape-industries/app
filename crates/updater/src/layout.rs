//! Where a release is published: a public bucket served over HTTPS at
//! [`BASE_URL`]. The publisher names each archive from its content and
//! platform and signs that url into the channel's manifest; the app
//! downloads from the url a manifest names, else from this name.
//!
//! ```text
//! https://dl.ducktape.industries/app/stable.json                        a channel's manifest and its signature
//! https://dl.ducktape.industries/app/development.json                   the other channel's
//! https://dl.ducktape.industries/app/Ducktape-<sha256>-<os>-<arch>.tar.gz   one archive per platform
//! https://dl.ducktape.industries/app/Ducktape-<sha256>-<os>-<arch>.dmg      an installer, where a platform has one
//! ```
//!
//! A channel is ONE file ([`crate::SignedManifest`]): an upload replaces
//! it whole, so no reader sees a manifest beside another one's signature.
//! An archive's or installer's name carries its whole sha256, so a name
//! never changes bytes: the bucket serves them as immutable and only the
//! small channel files under a short cache.

use crate::sha::Sha;

/// Where every app release file is published: the app's prefix in a
/// bucket other repos (programs, modules-lab) publish into as well.
pub const BASE_URL: &str = "https://dl.ducktape.industries/app/";

/// A release channel: one signed manifest under [`BASE_URL`], its sequence the commit's committer time, one order across every channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    #[default]
    Stable,
    Nightly,
    Development,
}

impl Channel {
    pub const ALL: [Channel; 2] = [Channel::Stable, Channel::Development];

    /// The manifest's `channel` field and its file's stem.
    pub fn name(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Nightly => "nightly",
            Channel::Development => "development",
        }
    }

    pub fn of(name: &str) -> Option<Channel> {
        [Channel::Stable, Channel::Nightly, Channel::Development]
            .into_iter()
            .find(|channel| channel.name() == name)
    }

    /// The channel file's name under [`BASE_URL`]: its manifest and the
    /// signature over it.
    pub fn file(self) -> String {
        format!("{}.json", self.name())
    }
}

/// `Ducktape-<sha256>-<os>-<arch>.tar.gz`: the archive's name, from its own
/// sha256 and the platform key it runs on ([`crate::Platform::key`]).
pub fn archive_name(sha: &Sha, platform_key: &str) -> String {
    format!("Ducktape-{sha}-{platform_key}.tar.gz")
}

pub fn archive_url(base: &str, sha: &Sha, platform_key: &str) -> String {
    format!("{base}{}", archive_name(sha, platform_key))
}

/// `Ducktape-<sha256>-<os>-<arch>.<extension>`: an installer's name, such as
/// the macOS disk image a person opens to install the app.
pub fn installer_name(sha: &Sha, platform_key: &str, extension: &str) -> String {
    format!("Ducktape-{sha}-{platform_key}.{extension}")
}

pub fn installer_url(base: &str, sha: &Sha, platform_key: &str, extension: &str) -> String {
    format!("{base}{}", installer_name(sha, platform_key, extension))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_the_fixed_shape() {
        assert_eq!(Channel::Stable.file(), "stable.json");
        assert_eq!(Channel::Nightly.file(), "nightly.json");
        assert_eq!(Channel::of("nightly"), Some(Channel::Nightly));
        assert_eq!(Channel::Development.file(), "development.json");
        assert_eq!(Channel::of("development"), Some(Channel::Development));
        assert_eq!(Channel::of("beta"), None);
        assert_eq!(Channel::ALL, [Channel::Stable, Channel::Development]);
        assert_eq!(Channel::default(), Channel::Stable);
        assert!(BASE_URL.starts_with("https://") && BASE_URL.ends_with('/'));
        let sha = Sha::digest(b"archive");
        let platform = crate::manifest::Platform {
            os: "macos",
            arch: "aarch64",
        };
        assert_eq!(
            archive_name(&sha, &platform.key()),
            format!("Ducktape-{sha}-macos-aarch64.tar.gz")
        );
        assert_eq!(
            installer_name(&sha, &platform.key(), "dmg"),
            format!("Ducktape-{sha}-macos-aarch64.dmg")
        );
        assert_eq!(
            installer_url(BASE_URL, &sha, &platform.key(), "dmg"),
            format!("{BASE_URL}Ducktape-{sha}-macos-aarch64.dmg")
        );
    }
}
