//! The gateway's routes, one table: each one's method and path, what it needs, and what a
//! session is told of it. The server dispatches by it and `guide` writes it out, so a route
//! is served only as it is told.
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Free {
    Networks,
    Grant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Chain {
    Schema,
    Query,
    Op,
    Revoke,
}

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
    Free(Free),
    Chain(Chain),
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
        "GET",
        "/v1/networks",
        Verb::Free(Free::Networks),
        ": the networks you may ask a grant for",
    ),
    route(
        "POST",
        "/v1/grant",
        Verb::Free(Free::Grant),
        r#" {"session": "<who you are, where>", "network": "<a name /v1/networks gives>", "rights": "read" | "write" | "approve_each", "app": false | true}: waits while the person allows or cancels it on a card; Allow answers {"token", "chain", "rights"}"#,
    ),
    route(
        "POST",
        "/v1/schema",
        Verb::Chain(Chain::Schema),
        r#" {"program", "op"?, "query"?, "whole"?}: how a program's ops and queries are written"#,
    ),
    route(
        "POST",
        "/v1/query",
        Verb::Chain(Chain::Query),
        r#" {"program", "query"}: the reply as JSON; {"program": "programs", "query": "roster"} lists the programs that run"#,
    ),
    route(
        "POST",
        "/v1/op",
        Verb::Chain(Chain::Op),
        r#" {"program", "op"}: signed with the person's key for the grant's network and sent, under approve_each once they approve it on a card; answers once a block carries it"#,
    ),
    route(
        "DELETE",
        "/v1/grant",
        Verb::Chain(Chain::Revoke),
        ": ends this grant",
    ),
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
        r#"?query=<words>: Spotlight's rows, each with its "network" and "key""#,
    ),
    route(
        "POST",
        "/v1/actions/run",
        Verb::App(App::Run),
        r#" {"network", "key"}: runs one row; "network" is null for a row of the whole app"#,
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
         Send each request with curl --unix-socket {quoted} http://app<path>, a JSON body with -d.\n\
         Ask for a grant first: the person allows or cancels it on a card in the app.\n\n\
         Without a token:\n{}\n\n\
         With the header \"Authorization: Bearer <token>\":\n{}\n\n\
         With a grant whose \"app\" is true:\n{}\n\n\
         Lists take ?limit= and ?after=, and answer \"next\". A failure answers {{\"error\", \"sentence\"}}.",
        listed(|verb| matches!(verb, Verb::Free(_))),
        listed(|verb| matches!(verb, Verb::Chain(_))),
        listed(|verb| matches!(verb, Verb::App(_))),
    )
}
