//! What each node this device knows last said of its door, the port devices come in by from outside its
//! network (`/v1/halo/door`), kept with the node in its network's record (`networks`): it is wanted
//! most while the node is out of reach.

use noded_client::hex::{hex_decode, hex_encode};
use noded_client::wire::HaloDoor;
use serde::{Deserialize, Serialize};

use super::networks::edit_networks;
use crate::contract::Door;

/// A node's word on its door, in the hex of what it wrote, and the Unix second it was heard at.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeardDoor {
    pub said: String,
    pub at: i64,
}

impl HeardDoor {
    pub fn new(door: &HaloDoor, at: i64) -> Self {
        Self {
            said: hex_encode(&abi::encode(door)),
            at,
        }
    }

    pub fn read(&self) -> Option<Door> {
        let written = hex_decode(&self.said).ok()?;
        Door::said(abi::decode(&written).ok()?)
    }
}

pub fn note_door(url: &str, door: Option<&HaloDoor>, at: i64) {
    let url = url.to_owned();
    let heard = door.map(|door| HeardDoor::new(door, at));
    edit_networks(move |records| {
        if let Some(node) = records.iter_mut().find_map(|record| record.node_mut(&url)) {
            node.door.clone_from(&heard);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::NodeRecord;
    use abi::open::{Later, Open};
    use noded_client::wire::OnRouter;

    #[test]
    fn a_door_is_read_back_as_it_was_said_and_one_said_in_later_words_is_none() {
        let router = OnRouter::Refused {
            why: "nothing answered".into(),
        };
        let mut door = HaloDoor {
            port: 50_060,
            router: Open::of(&router),
            kept_from_beside: Later(true),
        };
        let kept = NodeRecord {
            door: Some(HeardDoor::new(&door, 7)),
            ..NodeRecord::default()
        };
        let written = serde_json::to_string(&kept).unwrap();
        let kept: NodeRecord = serde_json::from_str(&written).unwrap();
        let heard = kept.door.unwrap();
        assert_eq!(heard.at, 7);
        assert_eq!(
            heard.read(),
            Some(Door {
                port: 50_060,
                router: router.clone(),
                kept_from_beside: true,
            })
        );
        let said_before = abi::encode(&(50_060u16, Open::of(&router)));
        let before = HeardDoor {
            said: hex_encode(&said_before),
            at: 7,
        };
        let read = before.read().unwrap();
        assert_eq!((read.router, read.kept_from_beside), (router, false));
        door.router = Open::carried(vec![u8::MAX]);
        assert_eq!(HeardDoor::new(&door, 7).read(), None);
    }

    #[test]
    fn a_node_kept_before_doors_were_has_none() {
        let kept: NodeRecord = serde_json::from_str(r#"{"url":"http://a","reached":1}"#).unwrap();
        assert_eq!(kept.door, None);
    }
}
