//! The owners the runtime holds, for `crate::memory`: each seat's view and
//! pictures, each notifier, and the code the runner keeps compiled.

use super::*;
use crate::memory::{Group, Owned};

pub(crate) fn owners() -> Vec<Owned> {
    owners_among(&networks())
}

fn owners_among(networks: &[Arc<Network>]) -> Vec<Owned> {
    let mut owners = Vec::new();
    let mut named: HashMap<[u8; 32], String> = HashMap::new();
    for network in networks {
        for ((program, instance), seat) in lock(&network.seats).iter() {
            match &lock(seat).slot {
                Slot::Ready(view) => {
                    let name = format!("{program}/{instance}");
                    owners.push(Owned {
                        group: Group::View,
                        name: name.clone(),
                        bytes: view.memory_bytes() as u64,
                        resident: view.memory_resident(),
                        clean: false,
                    });
                    owners.push(Owned {
                        group: Group::Pictures,
                        name,
                        bytes: view.pictures.bytes(),
                        resident: None,
                        clean: false,
                    });
                    if let Some(hash) = view.hash {
                        named.entry(hash).or_insert_with(|| (*program).to_owned());
                    }
                }
                Slot::Compiled(code) => {
                    (named.entry(code.hash)).or_insert_with(|| (*program).to_owned());
                }
                _ => {}
            }
        }
    }
    for (mut owned, code) in crate::memory::tracked() {
        if let Some(hash) = code {
            match owned.group {
                Group::PreparedCode => {
                    if let Some(program) = named.get(&hash) {
                        owned.name = format!("{program} · {}", owned.name);
                    }
                }
                _ => {
                    named.entry(hash).or_insert_with(|| owned.name.clone());
                }
            }
        }
        owners.push(owned);
    }
    for held in crate::contract::runner().code_memory() {
        let short = noded_client::hex::hex_encode(&held.hash[..4]);
        let name = match (named.get(&held.hash), held.describe) {
            (Some(program), false) => program.clone(),
            (Some(program), true) => format!("{program} describe"),
            (None, true) => format!("describe {short}"),
            (None, false) => format!("code {short}"),
        };
        owners.push(Owned {
            group: Group::Code,
            name,
            bytes: held.mapped,
            resident: held.resident,
            clean: true,
        });
    }
    owners
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_buffers_use_the_program_name_without_becoming_clean_code() {
        let network = Network::new();
        let seat = Mounted::seat();
        let mut view = crate::runtime::kernel::tests::view();
        let hash = [83; 32];
        view.hash = Some(hash);
        lock(&seat).slot = Slot::Ready(Box::new(view));
        lock(&network.seats).insert(("owners-tests-prepared", 8), seat);
        let buffer = crate::memory::track(
            Group::PreparedCode,
            "prepared-buffer".to_owned(),
            Some(hash),
        );
        buffer.set(1234, None);
        let reading = owners_among(std::slice::from_ref(&network));
        lock(&network.seats).clear();
        let owned = reading
            .iter()
            .find(|owned| {
                owned.group == Group::PreparedCode
                    && owned.name == "owners-tests-prepared · prepared-buffer"
            })
            .unwrap();
        assert_eq!(owned.bytes, 1234);
        assert_eq!(owned.resident, None);
        assert!(!owned.clean);
    }

    #[test]
    fn every_networks_views_are_owners() {
        let network = Network::new();
        let seat = Mounted::seat();
        lock(&seat).slot = Slot::Ready(Box::new(crate::runtime::kernel::tests::view()));
        lock(&network.seats).insert(("owners-tests-view", 7), seat);
        let listed = owners_among(&[Network::new(), network.clone()])
            .iter()
            .any(|owned| owned.group == Group::View && owned.name == "owners-tests-view/7");
        lock(&network.seats).clear();
        assert!(
            listed,
            "a view on another network than the one in hand is no owner"
        );
    }
}
