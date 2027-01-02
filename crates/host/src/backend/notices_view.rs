//! The view that lists the person's notices on a network that names none of its own: the one the app
//! carries, built from programs' `crates/app/notices/view` (`assets/notices/README.md`).
use super::blobs::Blob;

/// The program the carried view is seated as, which no network can list; a person reads its last
/// part where the view fails.
pub const NAME: &str = "@app/notifications";

pub fn carried() -> Blob {
    include_bytes!("../../../../assets/notices/notices_view.wasm")
        .to_vec()
        .into()
}
