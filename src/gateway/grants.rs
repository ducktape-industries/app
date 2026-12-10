//! The grants the person gave outside sessions: which session, on which chain, with what
//! rights, and the hash of each one's token. The one owner of that list, kept whole in the
//! profile's config directory each time it changes.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::Digest as _;
use tracing::warn;

const TARGET: &str = "ducktape::gateway";

/// How far a grant reaches into the chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Level {
    /// Queries and schemas only.
    Read,
    /// Ops too, signed and sent as asked.
    Write,
    /// Ops too, each shown to the person first.
    ApproveEach,
}

/// What a grant allows: its reach into the chain, and whether it runs app verbs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Rights {
    pub(crate) level: Level,
    pub(crate) app: bool,
}

impl Rights {
    pub(crate) fn named(&self) -> Vec<&'static str> {
        let level = match self.level {
            Level::Read => "Read",
            Level::Write => "Write",
            Level::ApproveEach => "Approve each op",
        };
        match self.app {
            true => vec![level, "App windows"],
            false => vec![level],
        }
    }
}

/// One grant: the session that asked, the chain it holds for, its rights, and its token's
/// hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Grant {
    pub(crate) id: u64,
    pub(crate) session: String,
    pub(crate) network: String,
    pub(crate) founded: u64,
    pub(crate) rights: Rights,
    token: String,
}

impl Grant {
    pub(crate) fn chain(&self) -> String {
        crate::backend::send::chain_name(&self.network, self.founded)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    next: u64,
    grants: Vec<Grant>,
}

/// The list and where it is kept; `None` keeps it in memory alone.
pub(crate) struct Grants {
    file: Option<PathBuf>,
    kept: Kept,
}

fn hashed(token: &str) -> String {
    noded_client::hex::hex_encode(&sha2::Sha256::digest(token.as_bytes()))
}

impl Grants {
    pub(crate) fn load(file: PathBuf) -> Self {
        let kept = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                warn!(target: TARGET, event = "grants_unread", file = %file.display(), %error, "the gateway's grants did not read: every session asks again");
                Kept::default()
            }),
            Err(_) => Kept::default(),
        };
        Self {
            file: Some(file),
            kept,
        }
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Self {
        Self {
            file: None,
            kept: Kept::default(),
        }
    }

    pub(crate) fn give(
        &mut self,
        session: &str,
        network: &str,
        founded: u64,
        rights: Rights,
    ) -> (Grant, String) {
        let token = noded_client::hex::hex_encode(&rand::random::<[u8; 32]>());
        self.kept.next += 1;
        let grant = Grant {
            id: self.kept.next,
            session: session.to_owned(),
            network: network.to_owned(),
            founded,
            rights,
            token: hashed(&token),
        };
        self.kept.grants.push(grant.clone());
        self.keep();
        (grant, token)
    }

    pub(crate) fn admitted(&self, token: &str) -> Option<Grant> {
        let hash = hashed(token);
        (self.kept.grants.iter())
            .find(|grant| ducktape_host::http1::same(&grant.token, &hash))
            .cloned()
    }

    pub(crate) fn revoke(&mut self, id: u64) -> bool {
        let before = self.kept.grants.len();
        self.kept.grants.retain(|grant| grant.id != id);
        let revoked = self.kept.grants.len() != before;
        if revoked {
            self.keep();
        }
        revoked
    }

    pub(crate) fn listed(&self) -> Vec<Grant> {
        self.kept.grants.clone()
    }

    fn keep(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let written = serde_json::to_vec(&self.kept)
            .map_err(std::io::Error::other)
            .and_then(|bytes| write_private(file, &bytes));
        if let Err(error) = written {
            warn!(target: TARGET, event = "grants_unkept", file = %file.display(), %error, "the gateway's grants hold until the app quits");
        }
    }
}

fn write_private(file: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let next = file.with_extension("json.next");
    let mut written = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&next)?;
    written.write_all(bytes)?;
    written.sync_all()?;
    std::fs::rename(&next, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: Rights = Rights {
        level: Level::Read,
        app: false,
    };

    #[test]
    fn a_token_holds_its_grant_until_it_is_revoked_and_no_other_token_holds_it() {
        let mut grants = Grants::in_memory();
        let (grant, token) = grants.give("Claude Code", "duckpond", 1, READ);
        assert_eq!(grant.chain(), "duckpond+1");
        assert_eq!(grants.admitted(&token).map(|held| held.id), Some(grant.id));
        assert!(grants.admitted("not the token").is_none());
        assert!(grants.revoke(grant.id));
        assert!(grants.admitted(&token).is_none());
        assert!(!grants.revoke(grant.id));
    }

    #[test]
    fn the_list_keeps_hashes_and_outlives_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gateway-grants.json");
        let mut grants = Grants::load(file.clone());
        let (grant, token) = grants.give("aside", "duckpond", 1, READ);
        let kept = std::fs::read_to_string(&file).unwrap();
        assert!(!kept.contains(&token), "the file holds no token");
        let mut again = Grants::load(file);
        assert_eq!(again.admitted(&token).map(|held| held.id), Some(grant.id));
        let (next, _) = again.give("aside", "duckpond", 1, READ);
        assert!(next.id > grant.id, "ids are never given twice");
    }
}
