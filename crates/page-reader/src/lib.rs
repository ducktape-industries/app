//! What a web page says of itself in its Open Graph tags, read by this device as a link preview is:
//! GETs over `https://` that carry nothing of the person (`internet`), each redirect and the page's
//! picture an address checked anew (`web`), its tags (`page`) and that picture drawn anew
//! (`picture`). Only an address anyone on the internet reaches is opened, since what is read may be
//! shown to anyone.
mod internet;
mod page;
mod picture;
mod web;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    pub description: Option<String>,
    pub picture: Option<Picture>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// `None` where the page cannot be read or names no title.
pub async fn read(address: &str) -> Option<Page> {
    web::read(&internet::Internet::new()?, address).await
}

#[cfg(test)]
mod tests;
