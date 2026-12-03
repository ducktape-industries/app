//! The setup channel an unfounded node answers under its setup code: its facts, the apps it
//! offers, what it seeds a network with, and the founding itself.

use node_seal::SetupCode;
use noded_client::wire::{Found, Offered, OnboardingAsk, SetupAnswer, SetupAsk};
use noded_client::{Client, Error};

use crate::onboarding::Onboarding;

const ONBOARDING_PAGE: u32 = 100;
const FOUNDED_ALREADY: &str = "This node is founded already. Connect to it instead.";
pub(crate) const ANOTHER_VERSION: &str =
    "This node and the app are different versions. Update the node, then try again.";

/// An unfounded node's key and the addresses its halo may be reached at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub node: Vec<u8>,
    pub halo: Vec<String>,
}

/// A founded network's node key, its halo key and what the founder's node reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Founded {
    pub node: Vec<u8>,
    pub halo: Vec<u8>,
    pub read: Vec<String>,
}

pub fn code(text: &str) -> Result<SetupCode, String> {
    SetupCode::parse(text)
        .map_err(|_| "A setup code is 32 letters and digits, as the node printed it.".to_owned())
}

pub async fn facts(client: &Client, code: &SetupCode) -> Result<Facts, String> {
    facts_of(set_up(client, code, &SetupAsk::Facts).await?)
}

pub async fn catalog(client: &Client, code: &SetupCode) -> Result<Vec<Offered>, String> {
    catalog_of(set_up(client, code, &SetupAsk::Catalog).await?)
}

pub async fn onboarding(client: &Client, code: &SetupCode) -> Result<Onboarding, String> {
    let mut files = Vec::new();
    let mut after = None;
    loop {
        let limit = ONBOARDING_PAGE;
        let ask = SetupAsk::Onboarding(OnboardingAsk { after, limit });
        let page = match set_up(client, code, &ask).await? {
            SetupAnswer::Onboarding(page) => page,
            SetupAnswer::Refused(why) => return Err(why),
            _ => return Err("The node answered something other than its onboarding.".to_owned()),
        };
        files.extend(page.files);
        after = page.next;
        if after.is_none() {
            return Onboarding::read(&files);
        }
    }
}

pub async fn found(client: &Client, code: &SetupCode, found: Found) -> Result<Founded, String> {
    founded_of(set_up(client, code, &SetupAsk::Found(found)).await?)
}

async fn set_up(client: &Client, code: &SetupCode, ask: &SetupAsk) -> Result<SetupAnswer, String> {
    let closed = code
        .close(&abi::encode(ask))
        .map_err(|unsealed| unsealed.to_string())?;
    let answered = client.setup(closed).await.map_err(refused)?;
    let opened = code
        .open(&answered)
        .map_err(|unsealed| unsealed.to_string())?;
    answer_of(&opened)
}

fn refused(error: Error) -> String {
    match error {
        Error::Failed { status: 403, .. } => "That setup code does not match this node.".to_owned(),
        Error::Failed { status: 410, .. } => FOUNDED_ALREADY.to_owned(),
        Error::Failed { status: 400, .. } => {
            "This node is older than the app. Update it, then try again.".to_owned()
        }
        error => error.to_string(),
    }
}

fn answer_of(opened: &[u8]) -> Result<SetupAnswer, String> {
    abi::decode(opened).map_err(|_| ANOTHER_VERSION.to_owned())
}

fn facts_of(answer: SetupAnswer) -> Result<Facts, String> {
    match answer {
        SetupAnswer::Facts { node, halo } => Ok(Facts { node, halo }),
        SetupAnswer::Founded { .. } => Err(FOUNDED_ALREADY.to_owned()),
        SetupAnswer::Refused(why) => Err(why),
        _ => Err("The node answered something other than its facts.".to_owned()),
    }
}

fn catalog_of(answer: SetupAnswer) -> Result<Vec<Offered>, String> {
    match answer {
        SetupAnswer::Catalog(catalog) => Ok(catalog),
        SetupAnswer::Refused(why) => Err(why),
        _ => Err("The node answered something other than its catalog.".to_owned()),
    }
}

fn founded_of(answer: SetupAnswer) -> Result<Founded, String> {
    match answer {
        SetupAnswer::Founded { node, halo, read } => Ok(Founded { node, halo, read }),
        SetupAnswer::Refused(why) => Err(why),
        _ => Err("The node did not found the network.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setup_answer_in_another_versions_shape_says_the_versions_differ() {
        #[derive(borsh::BorshSerialize)]
        enum OlderSetupAnswer {
            Facts {
                node: Vec<u8>,
                seal: [u8; 32],
                halo: Vec<String>,
            },
        }
        let older = OlderSetupAnswer::Facts {
            node: vec![7; 32],
            seal: [9; 32],
            halo: vec!["127.0.0.1:4000".to_owned()],
        };
        let read = answer_of(&borsh::to_vec(&older).unwrap());
        assert!(read.is_err_and(|why| why == ANOTHER_VERSION));
    }

    #[test]
    fn a_setup_code_reads_as_printed_and_refuses_anything_else() {
        let minted = SetupCode::mint();
        assert!(code(&minted.to_string()) == Ok(minted));
        assert!(code("not a code").is_err());
    }

    #[test]
    fn a_refused_setup_says_what_the_node_meant() {
        let failed = |status| Error::Failed {
            status,
            sentence: String::new(),
        };
        assert_eq!(
            refused(failed(403)),
            "That setup code does not match this node."
        );
        assert_eq!(refused(failed(410)), FOUNDED_ALREADY);
        assert_eq!(
            refused(failed(400)),
            "This node is older than the app. Update it, then try again."
        );
    }

    #[test]
    fn each_step_reads_its_own_answer_and_says_why_another_is_not_it() {
        let halo = vec!["127.0.0.1:4101".to_owned()];
        let facts = SetupAnswer::Facts {
            node: vec![7; 32],
            halo: halo.clone(),
        };
        let node = vec![7; 32];
        assert_eq!(facts_of(facts), Ok(Facts { node, halo }));
        let founded = || SetupAnswer::Founded {
            node: vec![1],
            halo: vec![2],
            read: vec!["/shared".to_owned()],
        };
        assert_eq!(facts_of(founded()), Err(FOUNDED_ALREADY.to_owned()));
        let read = vec!["/shared".to_owned()];
        let expected = Founded {
            node: vec![1],
            halo: vec![2],
            read,
        };
        assert_eq!(founded_of(founded()), Ok(expected));
        assert!(catalog_of(SetupAnswer::Catalog(Vec::new())).is_ok_and(|apps| apps.is_empty()));
        let refused = || SetupAnswer::Refused("no".to_owned());
        assert!(catalog_of(refused()).is_err_and(|why| why == "no"));
        assert_eq!(founded_of(refused()), Err("no".to_owned()));
        assert_eq!(
            founded_of(SetupAnswer::Catalog(Vec::new())),
            Err("The node did not found the network.".to_owned())
        );
    }
}
