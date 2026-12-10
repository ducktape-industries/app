//! Device sync's headless half: each device's keys and the card others reach it by, the signed
//! age envelope its messages travel in, the state devices merge, and the relay's request shapes.

pub mod card;
pub mod device;
pub mod envelope;
pub mod relay;
pub mod state;

pub use card::{Card, DeviceId, DeviceKeys};
pub use device::{Asking, Device, Sending, Took};
pub use envelope::{Message, Refused, Unsealable, open, seal};
pub use state::{Member, Members, Merged, Stamp, Stamped, State};
