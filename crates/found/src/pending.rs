//! A plan's browser sign-in begun by one run and finished by a later one: kept in the workspace,
//! readable by its owner alone, until the code it comes back with is traded.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use ducktape_founding::sign_in::Pending;
use serde::{Deserialize, Serialize};

use crate::decide::At;

const FILE: &str = "founding-sign-in.json";

/// A sign-in begun for the question at one state, and the account it makes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Begun {
    pub at: At,
    pub provider: String,
    pub name: String,
    pub pending: Pending,
}

pub fn keep(workspace: &Path, begun: &Begun) -> Result<(), String> {
    let path = path(workspace);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    let text = serde_json::to_vec(begun).map_err(|error| error.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(&path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    file.write_all(&text)
        .map_err(|error| format!("{}: {error}", path.display()))
}

pub fn begun(workspace: &Path) -> Result<Option<Begun>, String> {
    let path = path(workspace);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub fn forget(workspace: &Path) -> Result<(), String> {
    let path = path(workspace);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

fn path(workspace: &Path) -> PathBuf {
    workspace.join(FILE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_wire::methods::ModelPlan;

    #[test]
    fn a_begun_sign_in_is_kept_for_its_owner_until_forgotten() {
        let workspace = tempfile::tempdir().unwrap();
        assert_eq!(begun(workspace.path()).unwrap(), None);
        let (_url, pending) = ducktape_founding::sign_in::start(ModelPlan::Claude).unwrap();
        let kept = Begun {
            at: At {
                founding: 7,
                seen: 3,
            },
            provider: "anthropic".to_owned(),
            name: "claude".to_owned(),
            pending,
        };
        keep(workspace.path(), &kept).unwrap();
        assert_eq!(begun(workspace.path()).unwrap(), Some(kept));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(path(workspace.path()))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        forget(workspace.path()).unwrap();
        assert_eq!(begun(workspace.path()).unwrap(), None);
    }

    #[test]
    fn a_begun_sign_in_is_no_founder_record() {
        let workspace = tempfile::tempdir().unwrap();
        let (_url, pending) = ducktape_founding::sign_in::start(ModelPlan::ChatGpt).unwrap();
        let kept = Begun {
            at: At {
                founding: 1,
                seen: 1,
            },
            provider: "openai".to_owned(),
            name: "chatgpt".to_owned(),
            pending,
        };
        keep(workspace.path(), &kept).unwrap();
        assert_eq!(crate::consent::kept(workspace.path()).unwrap(), Vec::new());
    }
}
