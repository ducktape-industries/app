//! What a client says to its node over `/v1`: node-wire's messages as the node itself links them, the
//! frame every write and query is signed as, and the name this build signs under.
pub use abi::Receipt;
pub use abi::chain::{
    ANCHOR_WINDOW, Body, FRAME_NAMESPACE, Frame, Layer, Preconfirm, QUERY_NAMESPACE,
    READ_NAMESPACE, RECENT, Tip,
};
pub use ahead::*;
pub use node_wire::*;

use crate::{SignError, Signer};

pub mod route {
    pub use super::ahead::route::*;
    pub use node_wire::route::*;
}

pub mod capabilities {
    pub use super::ahead::capabilities::*;
    pub use node_wire::capabilities::*;
}

/// What a node says and the pinned `node-wire` does not yet. A pin that says it too makes these
/// names ambiguous and stops the build: this module and its words in `ARCHITECTURE.md` go then.
mod ahead {
    use borsh::{BorshDeserialize, BorshSerialize};
    use node_wire::Located;

    pub mod route {
        pub const TX_FIND: &str = "/v1/tx/find";
    }

    pub mod capabilities {
        pub const TX_FIND: &str = "tx_find";
    }

    #[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub struct TxFind {
        pub hash: [u8; 32],
        pub most: u32,
    }

    #[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub struct TxFound {
        pub located: Option<Located>,
        pub covers: Option<Covers>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
    pub struct Covers {
        pub from: u64,
        pub through: u64,
    }
}

pub fn salt() -> u64 {
    rand::random()
}

static CLIENT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn name_client(client: String) {
    let _ = CLIENT.set(client);
}

pub fn client() -> Option<String> {
    CLIENT.get().cloned()
}

pub async fn sign(
    signer: &dyn Signer,
    network: &[u8],
    anchor: Tip,
    salt: Option<u64>,
    target: &str,
    payload: Vec<u8>,
) -> Result<Frame, SignError> {
    let body = body(signer, network, anchor, salt, target, payload);
    signed(FRAME_NAMESPACE, signer, body).await
}

pub async fn sign_query(
    signer: &dyn Signer,
    network: &[u8],
    anchor: Tip,
    target: &str,
    payload: Vec<u8>,
) -> Result<Frame, SignError> {
    let body = body(signer, network, anchor, None, target, payload);
    signed(QUERY_NAMESPACE, signer, body).await
}

pub async fn sign_read(
    signer: &dyn Signer,
    network: &[u8],
    anchor: Tip,
) -> Result<Frame, SignError> {
    let body = body(signer, network, anchor, None, "", Vec::new());
    signed(READ_NAMESPACE, signer, body).await
}

fn body(
    signer: &dyn Signer,
    network: &[u8],
    anchor: Tip,
    salt: Option<u64>,
    target: &str,
    payload: Vec<u8>,
) -> Body {
    Body {
        scheme: signer.scheme(),
        signer: signer.public_key(),
        network: network.to_vec(),
        anchor,
        salt,
        target: target.to_owned(),
        payload,
        client: client(),
    }
}

async fn signed(namespace: &[u8], signer: &dyn Signer, body: Body) -> Result<Frame, SignError> {
    let proof = signer.sign(namespace, &body.preimage()).await?;
    Ok(Frame { body, proof })
}

pub fn unframe(framed: &[u8]) -> Option<&[u8]> {
    let nul = framed.iter().position(|byte| *byte == 0)?;
    Some(&framed[nul + 1..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The signature the node verifies a proof against is commonware's
    /// ed25519 over the namespaced preimage (core's `KeyScheme::Ed25519`
    /// verifies exactly that); ed25519 is deterministic, so the frame's
    /// proof is that signature byte for byte.
    #[cfg(feature = "commonware")]
    #[test]
    fn frame_signs_its_body_and_names_the_signer() {
        use commonware_cryptography::{Signer as Commonware, ed25519};
        let key = ed25519::PrivateKey::from_seed(7);
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame =
            futures::executor::block_on(sign(&key, b"net", anchor, Some(5), "demo", vec![1, 2]))
                .unwrap();
        assert_eq!(frame.body.signer, Commonware::public_key(&key).as_ref());
        assert_eq!(frame.body.scheme, abi::Scheme::Ed25519);
        let decoded: Frame = abi::decode(&frame.encode()).unwrap();
        assert_eq!(decoded, frame);
        assert_eq!(frame.proof.len(), 64);
        let reference = Commonware::sign(&key, FRAME_NAMESPACE, &frame.body.preimage());
        assert_eq!(frame.proof, reference.as_ref());
    }

    #[cfg(feature = "mldsa")]
    #[test]
    fn an_mldsa_frame_names_tag_5_and_its_proof_verifies() {
        let key = mldsa::SigningKey::from_seed(&[7; mldsa::SEED_LEN]);
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame =
            futures::executor::block_on(sign(&key, b"net", anchor, Some(5), "demo", vec![1, 2]))
                .unwrap();
        assert_eq!(frame.body.scheme, abi::Scheme::MlDsa65);
        assert_eq!(frame.body.signer.len(), mldsa::PUBLIC_KEY_LEN);
        assert_eq!(frame.proof.len(), mldsa::PROOF_LEN);
        let decoded: Frame = abi::decode(&frame.encode()).unwrap();
        assert_eq!(decoded, frame);
        assert!(mldsa::verify(
            &frame.body.signer,
            FRAME_NAMESPACE,
            &frame.body.preimage(),
            &frame.proof,
        ));
    }

    #[test]
    fn a_query_frame_names_its_anchor_and_carries_no_salt() {
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame = futures::executor::block_on(sign_query(
            &crate::FixedSigner,
            b"net",
            anchor,
            "demo",
            vec![1],
        ))
        .unwrap()
        .encode();
        let decoded: Frame = abi::decode(&frame).unwrap();
        assert_eq!(decoded.body.target, "demo");
        assert_eq!(decoded.body.network, b"net");
        assert_eq!(decoded.body.anchor, anchor);
        assert_eq!(decoded.body.salt, None);
        let asked = Query {
            layer: Layer::Preconfirmed,
            ask: Ask::Signed(vec![7]),
        };
        assert_eq!(abi::encode(&asked), [1, 0, 1, 0, 0, 0, 7]);
    }

    #[cfg(feature = "commonware")]
    #[test]
    fn a_query_signs_under_its_own_namespace() {
        use commonware_cryptography::{Signer as Commonware, ed25519};
        let key = ed25519::PrivateKey::from_seed(7);
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame =
            futures::executor::block_on(sign_query(&key, b"net", anchor, "demo", vec![1])).unwrap();
        let reference = Commonware::sign(&key, QUERY_NAMESPACE, &frame.body.preimage());
        assert_eq!(frame.proof, reference.as_ref());
    }

    #[cfg(feature = "commonware")]
    #[test]
    fn a_read_pass_signs_under_its_own_namespace_and_names_nothing_it_reads() {
        use commonware_cryptography::{Signer as Commonware, ed25519};
        let key = ed25519::PrivateKey::from_seed(7);
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame = futures::executor::block_on(sign_read(&key, b"net", anchor)).unwrap();
        assert_eq!(frame.body.target, "");
        assert!(frame.body.payload.is_empty());
        let reference = Commonware::sign(&key, READ_NAMESPACE, &frame.body.preimage());
        assert_eq!(frame.proof, reference.as_ref());
    }

    #[test]
    fn unframe_drops_the_git_header() {
        assert_eq!(unframe(b"blob 3\0abc"), Some(&b"abc"[..]));
        assert_eq!(unframe(b"no header"), None);
    }
}
