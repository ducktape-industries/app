//! The grants the person gave outside sessions: which session asked, and the hash of its
//! token. Each grant runs the app verbs; the one owner of that list, kept whole in the
//! profile's config directory each time it changes.
use ducktape_host::locale::Both;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::Digest as _;
use tracing::warn;

const TARGET: &str = "ducktape::gateway";

/// The one right a grant gives, as the card and Settings name it.
pub(crate) const RIGHT: (Both<&str>, Both<&str>) = (
    Both::new("App windows", "앱 창"),
    Both::new(
        "Open links, list, focus and close the app's windows, and run Spotlight's actions, including the actions a screen open on this device offers. A screen's action is only as safe as that screen is trusted.",
        "링크를 열고, 앱의 창을 나열·선택·닫고, 이 기기에 떠 있는 화면이 내놓은 행동을 포함한 Spotlight 동작을 실행합니다. 화면의 행동은 그 화면을 믿는 만큼만 안전합니다.",
    ),
);

/// One grant: the session that asked and its token's hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grant {
    pub(crate) id: u64,
    pub(crate) session: String,
    token: String,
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

    pub(crate) fn give(&mut self, session: &str) -> (Grant, String) {
        let token = noded_client::hex::hex_encode(&rand::random::<[u8; 32]>());
        self.kept.next += 1;
        let grant = Grant {
            id: self.kept.next,
            session: session.to_owned(),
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

    #[test]
    fn a_token_holds_its_grant_until_it_is_revoked_and_no_other_token_holds_it() {
        let mut grants = Grants::in_memory();
        let (grant, token) = grants.give("Claude Code");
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
        let (grant, token) = grants.give("aside");
        let kept = std::fs::read_to_string(&file).unwrap();
        assert!(!kept.contains(&token), "the file holds no token");
        let mut again = Grants::load(file);
        assert_eq!(again.admitted(&token).map(|held| held.id), Some(grant.id));
        let (next, _) = again.give("aside");
        assert!(next.id > grant.id, "ids are never given twice");
    }

    #[test]
    fn a_kept_grant_that_also_reached_a_network_is_no_grant() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gateway-grants.json");
        let token = "a token for a grant that reached a network";
        let rights = serde_json::json!({ "level": "write", "app": true });
        let grant = serde_json::json!({
            "id": 1,
            "session": "aside",
            "network": "duckpond",
            "founded": 1,
            "rights": rights,
            "token": hashed(token),
        });
        let kept = serde_json::json!({ "next": 1, "grants": [grant] });
        std::fs::write(&file, kept.to_string()).unwrap();
        let grants = Grants::load(file);
        assert!(grants.admitted(token).is_none());
        assert!(grants.listed().is_empty());
    }
}
