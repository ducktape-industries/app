//! The app gateway as Settings draws it: how to connect a session and the rights it can be
//! given, and the grants it holds, read from the gateway, which owns them, each time the page
//! draws, and drawn again when the gateway says they changed.
use gpui_kit::Context;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionRow {
    pub(crate) id: u64,
    pub(crate) session: String,
    pub(crate) chain: String,
    pub(crate) rights: String,
}

pub(crate) struct Connect {
    pub(crate) socket: String,
    pub(crate) guide: String,
}

#[derive(Default)]
pub(crate) struct Sessions;

impl Sessions {
    pub(crate) fn new() -> Self {
        Self
    }

    pub(crate) fn granted(&self) -> Vec<SessionRow> {
        (crate::gateway::granted().into_iter())
            .map(|grant| SessionRow {
                id: grant.id,
                chain: grant.chain(),
                rights: grant.rights.named().join(" · "),
                session: grant.session,
            })
            .collect()
    }

    pub(crate) fn connect(&self) -> Result<Connect, String> {
        let socket = crate::profile::gateway_socket()?;
        Ok(Connect {
            guide: crate::gateway::guide(&socket),
            socket: socket.display().to_string(),
        })
    }

    pub(crate) fn offered(&self) -> Vec<(&'static str, &'static str)> {
        crate::gateway::Rights::offered()
    }

    pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    pub(crate) fn revoke(&self, id: u64) {
        crate::gateway::revoke(id);
    }
}
