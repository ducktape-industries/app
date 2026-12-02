//! The setup channel an unfounded node answers under its setup code: its facts, the apps it
//! offers, whether its programs speak as this app does, what it seeds a network with, and the
//! founding itself.

use std::collections::BTreeMap;

use borsh::BorshDeserialize;
use borsh::schema::{BorshSchema, BorshSchemaContainer, Declaration, Definition, Fields};
use halo_contract as halo;
use node_seal::SetupCode;
use noded_client::wire::{Found, Offered, OnboardingAsk, SetupAnswer, SetupAsk, Shape, ShapesAsk};
use noded_client::{Client, Error};

use crate::onboarding::Onboarding;

const ONBOARDING_PAGE: u32 = 100;
const FOUNDED_ALREADY: &str = "This node is founded already. Connect to it instead.";
pub(crate) const ANOTHER_VERSION: &str =
    "This node and the app are different versions. Update the node, then try again.";
const SPOKEN_OTHERWISE: &str = "This node's programs and the app are different versions. Update both to the newest Ducktape, then try again.";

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

pub async fn speaks(client: &Client, code: &SetupCode) -> Result<(), String> {
    let programs = vec![halo::PROGRAM.to_owned()];
    let ask = SetupAsk::Shapes(ShapesAsk { programs });
    spoken(shapes_of(set_up(client, code, &ask).await?)?)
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

fn shapes_of(answer: SetupAnswer) -> Result<Vec<Shape>, String> {
    match answer {
        SetupAnswer::Shapes(shapes) => Ok(shapes),
        SetupAnswer::Refused(why) => Err(why),
        _ => Err("The node answered something other than its programs' shapes.".to_owned()),
    }
}

fn spoken(shapes: Vec<Shape>) -> Result<(), String> {
    let halo = shapes.iter().find(|shape| shape.id == halo::PROGRAM);
    let same = halo.is_some_and(|shape| {
        let op = reads_as::<halo::Op>(&shape.op);
        let query = reads_as::<halo::Query>(&shape.query);
        let reply = reads_as::<halo::Reply>(&shape.reply);
        op && query && reply
    });
    match same {
        true => Ok(()),
        false => Err(SPOKEN_OTHERWISE.to_owned()),
    }
}

fn reads_as<T: BorshSchema>(shape: &[u8]) -> bool {
    let declared = BorshSchemaContainer::try_from_slice(shape);
    declared.is_ok_and(|pack| extends(&BorshSchemaContainer::for_type::<T>(), &pack))
}

fn extends(app: &BorshSchemaContainer, pack: &BorshSchemaContainer) -> bool {
    let ours = app.get_definition(app.declaration());
    let theirs = pack.get_definition(pack.declaration());
    match (ours, theirs) {
        (
            Some(Definition::Enum {
                tag_width,
                variants,
            }),
            Some(Definition::Enum {
                tag_width: width,
                variants: offered,
            }),
        ) => {
            let kept = |variant: &(i64, String, Declaration)| {
                let (_, _, declared) = variant;
                offered.contains(variant) && reached(app, declared) == reached(pack, declared)
            };
            tag_width == width && variants.iter().all(kept)
        }
        _ => reached(app, app.declaration()) == reached(pack, pack.declaration()),
    }
}

fn reached(schema: &BorshSchemaContainer, root: &Declaration) -> BTreeMap<Declaration, Definition> {
    let mut definitions = BTreeMap::new();
    let mut next = vec![root.clone()];
    while let Some(declaration) = next.pop() {
        if definitions.contains_key(&declaration) {
            continue;
        }
        let Some(definition) = schema.get_definition(&declaration) else {
            continue;
        };
        next.extend(declared_by(definition));
        definitions.insert(declaration, definition.clone());
    }
    definitions
}

fn declared_by(definition: &Definition) -> Vec<Declaration> {
    match definition {
        Definition::Primitive(_) => Vec::new(),
        Definition::Sequence { elements, .. } => vec![elements.clone()],
        Definition::Tuple { elements } => elements.clone(),
        Definition::Enum { variants, .. } => (variants.iter())
            .map(|(_, _, declaration)| declaration.clone())
            .collect(),
        Definition::Struct {
            fields: Fields::NamedFields(named),
        } => (named.iter())
            .map(|(_, declaration)| declaration.clone())
            .collect(),
        Definition::Struct {
            fields: Fields::UnnamedFields(unnamed),
        } => unnamed.clone(),
        Definition::Struct {
            fields: Fields::Empty,
        } => Vec::new(),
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
    fn a_pack_whose_halo_speaks_as_the_app_does_passes_and_any_other_is_refused() {
        let container = |schema: BorshSchemaContainer| borsh::to_vec(&schema).unwrap();
        let shape = |reply| Shape {
            id: halo::PROGRAM.to_owned(),
            op: container(BorshSchemaContainer::for_type::<halo::Op>()),
            query: container(BorshSchemaContainer::for_type::<halo::Query>()),
            reply,
        };
        let same = container(BorshSchemaContainer::for_type::<halo::Reply>());
        assert_eq!(spoken(vec![shape(same)]), Ok(()));
        let drifted = container(BorshSchemaContainer::for_type::<Vec<String>>());
        let refused = Err(SPOKEN_OTHERWISE.to_owned());
        assert_eq!(spoken(vec![shape(drifted)]), refused);
        assert_eq!(spoken(vec![shape(b"not a schema".to_vec())]), refused);
        assert_eq!(spoken(Vec::new()), refused);
        assert!(shapes_of(SetupAnswer::Refused("no".to_owned())).is_err_and(|why| why == "no"));
    }

    #[expect(dead_code, reason = "each Op is read only as its schema")]
    mod shaped {
        pub mod app {
            #[derive(borsh::BorshSchema)]
            pub enum Op {
                Claim { node: Vec<u8> },
                Code(String),
            }
        }

        pub mod appended {
            #[derive(borsh::BorshSchema)]
            pub enum Op {
                Claim { node: Vec<u8> },
                Code(String),
                Leave,
            }
        }

        pub mod changed {
            #[derive(borsh::BorshSchema)]
            pub enum Op {
                Claim { node: Vec<u16> },
                Code(String),
            }
        }

        pub mod inserted {
            #[derive(borsh::BorshSchema)]
            pub enum Op {
                Claim { node: Vec<u8> },
                Leave,
                Code(String),
            }
        }

        pub mod missing {
            #[derive(borsh::BorshSchema)]
            pub enum Op {
                Claim { node: Vec<u8> },
            }
        }
    }

    use shaped::{app, appended, changed, inserted, missing};

    #[test]
    fn a_pack_that_only_appends_variants_speaks_as_the_app_and_any_other_change_does_not() {
        let ours = BorshSchemaContainer::for_type::<app::Op>();
        assert!(extends(&ours, &BorshSchemaContainer::for_type::<app::Op>()));
        assert!(extends(
            &ours,
            &BorshSchemaContainer::for_type::<appended::Op>()
        ));
        assert!(!extends(
            &ours,
            &BorshSchemaContainer::for_type::<changed::Op>()
        ));
        assert!(!extends(
            &ours,
            &BorshSchemaContainer::for_type::<inserted::Op>()
        ));
        assert!(!extends(
            &ours,
            &BorshSchemaContainer::for_type::<missing::Op>()
        ));
        let strings = BorshSchemaContainer::for_type::<Vec<String>>();
        assert!(!extends(&ours, &strings));
        assert!(extends(
            &strings,
            &BorshSchemaContainer::for_type::<Vec<String>>()
        ));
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
