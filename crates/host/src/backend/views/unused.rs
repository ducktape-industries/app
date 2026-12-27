//! What of the networks' code stays on this device: what each network known here listed last, and beside that what the one just read listed before.
//! A program's folder in its network's section cache names the code a runner prepared out of it, so what the runner keeps goes with the last folder naming it.
//! A network whose last list this device does not have keeps every program it has a folder for, and what a network that was left had goes only by a known network's list.
//! The modules the app itself carries (`crate::code`) keep what a runner prepared out of them.
//! What is kept is looked up before what is in use, so code that comes meanwhile is never let go.
use super::BlobId;
use super::components::Components;
use crate::backend::{blobs, networks, prefs};
use crate::contract::ViewRunner;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PREPARED: &str = "prepared";
const SECTIONS: &str = "sections";
const MODULES: &str = "modules";

/// What this device keeps of the networks' code: each network's folder with its programs' folders in it, and the whole
/// programs beside them.
pub struct Stored {
    networks: BTreeMap<PathBuf, Vec<PathBuf>>,
    programs: Vec<PathBuf>,
}

impl Stored {
    pub async fn now() -> Self {
        let store = blobs::store();
        let mut networks = BTreeMap::new();
        for root in store.folders(&kept(SECTIONS)).await {
            let programs = store.folders(&root).await;
            networks.insert(root, programs);
        }
        let programs = blobs::programs_kept().await;
        Self { networks, programs }
    }

    fn listed_last(&self, root: &Path) -> BTreeSet<String> {
        match super::kept::listed_in(root) {
            Some(listed) => (listed.programs.iter())
                .map(|program| blobs::named(&program.code))
                .collect(),
            None => (self.networks.get(root).into_iter().flatten())
                .map(|folder| name_of(folder))
                .collect(),
        }
    }
}

/// What each network held open lists, and the sha256 of each module and view this device hands over itself.
pub struct InUse {
    pub open: Vec<(Arc<Components>, Vec<BlobId>)>,
    pub app: Vec<[u8; 32]>,
}

pub(super) fn root_of(chain: &str, endpoint: &str) -> PathBuf {
    use sha2::Digest as _;
    let authority = abi::encode(&(chain, endpoint));
    let namespace = abi::hex(&sha2::Sha256::digest(authority));
    kept(SECTIONS).join(namespace)
}

fn kept(folder: &str) -> PathBuf {
    super::super::dirs().cache.join(folder)
}

fn folder_in(root: &Path, code: &BlobId) -> PathBuf {
    root.join(blobs::named(code))
}

fn name(folder: &Path, hash: &[u8; 32]) {
    let file = folder.join(abi::hex(hash)).with_extension(PREPARED);
    if file.exists() {
        return;
    }
    let named = std::fs::create_dir_all(folder).and_then(|()| std::fs::File::create(file));
    if let Err(error) = named {
        tracing::debug!(target: "ducktape::app", %error, "the code a runner prepares was not named");
    }
}

fn named_in(folder: &Path) -> impl Iterator<Item = [u8; 32]> + use<> {
    within(folder).filter_map(|path| {
        let ours = path.extension().is_some_and(|kind| kind == PREPARED);
        let hash = noded_client::hex::hex_decode(path.file_stem()?.to_str()?).ok()?;
        ours.then_some(hash)?.try_into().ok()
    })
}

fn within(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path())
}

fn folders(root: &Path) -> Vec<PathBuf> {
    within(root).filter(|path| path.is_dir()).collect()
}

fn name_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn let_go<'a>(folders: impl IntoIterator<Item = &'a PathBuf>, used: &BTreeSet<String>) -> usize {
    let folders = folders.into_iter();
    let unused = folders.filter(|folder| !used.contains(&name_of(folder)));
    unused
        .filter(|folder| blobs::store().remove(folder))
        .count()
}

fn let_go_of_grammars_a_network_gave() {
    let modules = kept(MODULES);
    blobs::let_go(folders(&modules).iter().map(|folder| name_of(folder)));
    let _ = std::fs::remove_dir_all(modules);
}

impl Components {
    pub fn prepares(&self, code: &BlobId, hash: &[u8; 32]) {
        name(&folder_in(self.root(), code), hash);
    }

    pub fn let_go_of_unused(
        &self,
        stored: Stored,
        listed: BTreeSet<BlobId>,
        in_use: impl FnOnce() -> InUse,
        runner: &dyn ViewRunner,
    ) {
        let prepared = runner.kept();
        let InUse { open, app } = in_use();
        let mut used: BTreeSet<String> = listed.iter().map(blobs::named).collect();
        let here = open.iter().filter(|(open, _)| open.root() == self.root());
        used.extend(here.flat_map(|(_, codes)| codes).map(blobs::named));
        let replaced_in = |root: &Path, used: &BTreeSet<String>| {
            (stored.networks.get(root)).map_or(0, |programs| let_go(programs, used))
        };
        let mut replaced = replaced_in(self.root(), &used);
        let known = known_roots().filter(|known| known.contains(self.root()));
        let Some(mut roots) = known else {
            return;
        };
        let open_now: BTreeSet<_> = (open.iter().map(|(open, _)| open.root()))
            .chain([self.root()])
            .collect();
        for closed in (roots.iter()).filter(|root| !open_now.contains(root.as_path())) {
            let last = stored.listed_last(closed);
            replaced += replaced_in(closed, &last);
            used.extend(last);
        }
        for (open, codes) in &open {
            used.extend(codes.iter().map(blobs::named));
            used.extend(stored.listed_last(open.root()));
        }
        roots.extend(open_now.into_iter().map(Path::to_owned));
        let known = roots.iter().map(|root| name_of(root)).collect();
        let left = let_go(stored.networks.keys(), &known);
        let_go_of_grammars_a_network_gave();
        let blobs = blobs::let_go_of_programs(stored.programs, &used);
        let named: BTreeSet<_> = (roots.iter())
            .flat_map(|root| folders(root))
            .flat_map(|folder| named_in(&folder))
            .chain(app)
            .collect();
        let unused: BTreeSet<_> = prepared.difference(&named).copied().collect();
        runner.forget(&unused);
        tracing::info!(
            target: "ducktape::perf",
            networks = left,
            replaced,
            blobs,
            prepared = unused.len(),
            "unused_code_let_go"
        );
    }
}

fn known_roots() -> Option<BTreeSet<PathBuf>> {
    let records = networks::networks_in(&prefs::read_prefs().ok()?);
    let roots = records.iter().filter_map(|record| {
        let chain = record.chain()?;
        let nodes = record.nodes.iter();
        Some(nodes.map(move |node| root_of(&chain, node.url.trim_end_matches('/'))))
    });
    Some(roots.flatten().collect())
}

#[cfg(test)]
mod tests;
