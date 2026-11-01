//! What a `duck://` address is answered with: what the app reads of its network for it
//! ([`crate::serve`]), whichever engine draws the page.

pub const SCHEME: &str = "duck";

pub struct Served {
    pub status: u16,
    pub mime: String,
    pub body: Vec<u8>,
    pub location: Option<String>,
}

pub type Answer = Box<dyn FnOnce(Served) + Send>;

pub struct Network {
    pub read: Box<dyn Fn(String, Answer) + Send + Sync>,
    pub serves: fn(&str) -> bool,
}
