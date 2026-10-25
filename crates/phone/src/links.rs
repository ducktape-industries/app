const HTTPS_LINK: &str = "https://ducktape.industries/link/";

pub(crate) fn incoming(link: String) -> Option<String> {
    if let Some(path) = link.strip_prefix(HTTPS_LINK) {
        let canonical = format!("duck://{path}");
        return ducklink::Link::parse(&canonical).ok().map(|_| canonical);
    }
    Some(match link.strip_prefix("ducktape://") {
        Some(path) => format!("duck://{path}"),
        None => link,
    })
}

#[cfg(test)]
#[path = "links/tests.rs"]
mod tests;
