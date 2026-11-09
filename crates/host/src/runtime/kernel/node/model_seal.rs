//! `op.model_seal`: a model account's browser sign-in begun, or its pasted code or key made into
//! the account and sealed for the node that will hold it (`backend::sign_in`).
use super::*;
use backend::sign_in::{self, Failed, Keyed, Made, Wire};
use view_wire::methods::{ModelSealAnswer, ModelSealAsk};

pub(in crate::runtime::kernel) fn model_seal(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::OpModelSeal::decode_request(&ask).map_err(malformed)?;
        let signer = node.signer();
        let made = match ask {
            ModelSealAsk::Begin { plan } => {
                let begun = sign_in::begin(plan).map_err(failed)?;
                let answer = ModelSealAnswer::Begun {
                    login: begun.login,
                    url: begun.url,
                };
                return Ok(methods::OpModelSeal::encode_reply(&answer));
            }
            ModelSealAsk::Finish { login, pasted, to } => {
                sign_in::finish(&node.client, &node.network, &*signer, &login, &pasted, to).await
            }
            ModelSealAsk::Key { key, to } => {
                let wire = Wire::of(&to.provider)
                    .ok_or_else(|| malformed("a key is for an anthropic or openai provider"))?;
                let key = key.trim().to_owned();
                if key.is_empty() {
                    return Err(malformed("the key is empty"));
                }
                let keyed = Keyed {
                    wire,
                    base: wire.base().to_owned(),
                    key,
                };
                sign_in::key(&node.client, &node.network, &*signer, keyed, to).await
            }
        };
        let Made {
            node, base, sealed, ..
        } = made.map_err(failed)?;
        let answer = ModelSealAnswer::Sealed { node, base, sealed };
        Ok(methods::OpModelSeal::encode_reply(&answer))
    })
}

fn failed(failed: Failed) -> wire::Error {
    match failed {
        Failed::Asked(sentence) => wire::Error::new(refusal::MALFORMED_REQUEST, sentence),
        Failed::Unreached(sentence) => wire::Error::new(refusal::RPC_CLIENT, sentence),
    }
}
