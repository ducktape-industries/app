//! `op.model_seal`: a model account's browser sign-in begun, or its pasted code or key made into the
//! account and sealed for the node and the program the view names (`ducktape_founding::sign_in`), once
//! the network runs that program and, for a sign-in, the person confirmed both (`node::spawn_model_seal`).
use super::*;
use ducktape_founding::sign_in::{self, Failed, Keyed, Made, Wire};
use view_wire::methods::{ModelSealAnswer, ModelSealAsk};

pub(in crate::runtime::kernel) fn model_seal(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::OpModelSeal::decode_request(&ask).map_err(malformed)?;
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
                sign_in::finish(&node.client, &login, &pasted, to).await
            }
            ModelSealAsk::Key { key, to } => {
                let wire = Wire::of(&to.provider).ok_or_else(|| {
                    malformed("a key is for an anthropic, openai or google provider")
                })?;
                let key = key.trim().to_owned();
                if key.is_empty() {
                    return Err(malformed("the key is empty"));
                }
                let keyed = Keyed {
                    wire,
                    base: wire.base().to_owned(),
                    key,
                };
                sign_in::key(keyed, to)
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
