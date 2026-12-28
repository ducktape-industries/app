//! What the gateway hands the shell: the cards the person answers and the app verbs the
//! shell's router runs, each with the channel its answer comes back on.
use futures::channel::oneshot;
use serde::{Deserialize, Serialize};

/// Where a link opens: the app's own place for it, a window of its own, or a pane of the
/// console's desk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Opens {
    #[default]
    Desk,
    Window,
    Pane,
}

/// One app verb an outside session sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppVerb {
    /// Open a link where `opens` says.
    Open { link: String, opens: Opens },
    /// List the app's windows.
    Windows,
    /// Bring a window to the front.
    Focus { window: u64 },
    /// Close a window.
    Close { window: u64 },
    /// List the app's own rows and what the networks have by a name `query` fits, the best fit first.
    Actions { query: String },
    /// Run the row listed under `network` (as Spotlight names it; none for a row of the whole app) and `key`.
    Run {
        network: Option<String>,
        key: String,
        values: std::collections::BTreeMap<String, String>,
    },
}

/// One pane a window shows: its program and the item it shows, if it names one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Shown {
    pub(crate) program: String,
    pub(crate) item: Option<String>,
}

/// One of the app's windows as an outside session sees it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct WindowRow {
    pub(crate) id: u64,
    pub(crate) kind: &'static str,
    pub(crate) front: bool,
    pub(crate) shown: bool,
    pub(crate) panes: Vec<Shown>,
}

/// One Spotlight row as an action: the network it runs on (none for the whole app's), its key, fixed in code, and its words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Action {
    pub(crate) network: Option<String>,
    pub(crate) key: String,
    pub(crate) kind: String,
    pub(crate) title: String,
    pub(crate) meta: String,
    pub(crate) inputs: Vec<ActionInput>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct ActionInput {
    pub(crate) name: String,
    pub(crate) about: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Acted {
    Done(String),
    Refused(String),
    Cancelled,
    Unconfirmed,
}

/// What the shell's router made of an app verb.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppAnswer {
    /// The link opened; the window in front after it, if one of ours is.
    Opened {
        window: Option<u64>,
    },
    /// The app's windows.
    Windows(Vec<WindowRow>),
    /// The window came to the front.
    Focused,
    /// The window closed.
    Closed,
    /// A float of a pane on another network stays open as a pop-out.
    KeptOut,
    /// The rows, and the networks not looked through whole for them.
    Actions {
        rows: Vec<Action>,
        missed: Vec<String>,
    },
    /// The row ran.
    Ran,
    Acted(Acted),
    /// No window of ours the verb may touch has that id.
    NoSuchWindow,
    /// No row is listed under that network and key now, nor is the key a link there.
    NoSuchAction,
}

/// What the gateway asks of the shell.
#[derive(Debug)]
pub(crate) enum Asked {
    /// An app verb for the router.
    Verb {
        verb: AppVerb,
        answer: oneshot::Sender<AppAnswer>,
    },
    /// The grants changed: the settings list reads them again.
    GrantsChanged,
}
