//! The app gateway: an outside session on this device sends ops, queries and app verbs to
//! the app over its profile's gateway socket, each under the grant the person gave it
//! (`grants`), answered as JSON (`server`).
mod chain;
mod grants;
mod routes;
mod server;
mod shell;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

pub(crate) use grants::{Grant, Rights};
pub(crate) use routes::guide;
pub(crate) use shell::{Action, AppAnswer, AppVerb, Asked, Opens, Shown, WindowRow};

pub(crate) fn grants_file(config: &std::path::Path) -> PathBuf {
    config.join("gateway-grants.json")
}

pub(crate) fn serve(
    listener: std::os::unix::net::UnixListener,
    grants: PathBuf,
    shell: futures::channel::mpsc::UnboundedSender<Asked>,
) -> Result<(), String> {
    server::serve(listener, grants::Grants::load(grants), shell)
}

pub(crate) fn granted() -> Vec<Grant> {
    server::granted()
}

pub(crate) fn revoke(id: u64) {
    server::revoke(id);
}
