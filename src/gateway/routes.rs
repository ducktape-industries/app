//! The gateway's routes, one table: each one's method and path, what it needs, and what a
//! session is told of it. The server dispatches by it and `guide` writes it out, so a route
//! is served only as it is told.
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum App {
    Open,
    Windows,
    Focus,
    Close,
    Actions,
    Run,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verb {
    Grant,
    Revoke,
    App(App),
}

pub(super) struct Route {
    pub(super) method: &'static str,
    pub(super) path: &'static str,
    pub(super) verb: Verb,
    said: &'static str,
}

const fn route(method: &'static str, path: &'static str, verb: Verb, said: &'static str) -> Route {
    Route {
        method,
        path,
        verb,
        said,
    }
}

pub(super) const ROUTES: &[Route] = &[
    route(
        "POST",
        "/v1/grant",
        Verb::Grant,
        r#" {"session": "<who you are, where>"}: waits while the person allows or cancels it on a card; Allow answers {"token"}"#,
    ),
    route("DELETE", "/v1/grant", Verb::Revoke, ": ends this grant"),
    route(
        "POST",
        "/v1/open",
        Verb::App(App::Open),
        r#" {"link", "as": "desk" | "window" | "pane"}: opens a duck:// link"#,
    ),
    route(
        "GET",
        "/v1/windows",
        Verb::App(App::Windows),
        ": the app's windows",
    ),
    route(
        "POST",
        "/v1/windows/focus",
        Verb::App(App::Focus),
        r#" {"window"}"#,
    ),
    route(
        "POST",
        "/v1/windows/close",
        Verb::App(App::Close),
        r#" {"window"}"#,
    ),
    route(
        "GET",
        "/v1/actions",
        Verb::App(App::Actions),
        r#"?query=<words>: the app's own actions, and the rooms, people, tasks, documents and other things the person's networks have by that name, each with its "network", "key" and the "inputs" it asks ({"name", "about"}; a screen's action may ask some); "missed" names the networks not looked through whole, where a thing not listed may still be"#,
    ),
    route(
        "POST",
        "/v1/actions/run",
        Verb::App(App::Run),
        r#" {"network", "key", "values"}: runs one row, a link by opening it; "network" is null for a row of the whole app; "values" names a text for each of its "inputs"; a screen's action answers once it is done: {"ran": true, "outcome": "done", "said"}, {"ran": false, "outcome": "refused", "said"}, {"ran": false, "outcome": "cancelled"}, or {"ran": null, "outcome": "unconfirmed"} when the screen closed first"#,
    ),
];

pub(super) fn routed(method: &str, path: &str) -> Option<&'static Route> {
    ROUTES
        .iter()
        .find(|route| route.method == method && route.path == path)
}

pub(crate) fn guide(socket: &Path) -> String {
    let quoted = format!("'{}'", socket.to_string_lossy().replace('\'', r"'\''"));
    let listed = |needs: fn(Verb) -> bool| {
        (ROUTES.iter())
            .filter(|route| needs(route.verb))
            .map(|route| format!("  {} {}{}", route.method, route.path, route.said))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "The Ducktape app on this computer serves a local gateway: HTTP/1.1 over a unix socket, there while the app runs.\n\
         It opens and manages this app's windows, finds by name what is on the person's networks, and runs Spotlight's actions. It reads and changes nothing on a network beyond that: an agent acts on a network by connecting to it as an account of its own.\n\
         Send each request with curl --unix-socket {quoted} http://app<path>, a JSON body with -d.\n\
         Ask for a grant first: the person allows or cancels it on a card in the app.\n\n\
         Without a token:\n{}\n\n\
         With the header \"Authorization: Bearer <token>\":\n{}\n\n\
         Lists take ?limit= and ?after=, and answer \"next\". A failure answers {{\"error\", \"sentence\"}}.",
        listed(|verb| verb == Verb::Grant),
        listed(|verb| verb != Verb::Grant),
    )
}
