//! The app gateway: an outside session on this device runs app verbs over its profile's
//! gateway socket, under the grant the person gave it (`grants`), answered as JSON
//! (`server`).
mod grants;
mod routes;
mod server;
mod shell;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

pub(crate) use grants::{Grant, RIGHT};
pub(crate) use routes::guide;
pub(crate) use shell::{
    Acted, Action, ActionInput, AppAnswer, AppVerb, Asked, Opens, Shown, WindowRow,
};

pub(crate) fn grants_file(config: &std::path::Path) -> PathBuf {
    config.join("gateway-grants.json")
}

pub(crate) fn serve(
    listener: std::os::unix::net::UnixListener,
    grants: PathBuf,
    shell: futures::channel::mpsc::UnboundedSender<Asked>,
) -> Result<(), ducktape_host::locale::Phrase> {
    server::serve(listener, grants::Grants::load(grants), shell)
}

pub(crate) fn granted() -> Vec<Grant> {
    server::granted()
}

pub(crate) fn revoke(id: u64) {
    server::revoke(id);
}
