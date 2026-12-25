//! Passkeys onto an account, the auth page's host their RP ID: each flow chains touches the shell runs
//! (`contract::Passkeys`), asked and answered in the auth page's own fields (ducktape-industries/auth README).
//! A passkey creates an account or admits a device's key into it; this device's key still signs every write.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use ducktape_locale::{Both, Phrase, phrase};
#[cfg(feature = "passkey")]
use identity::{CONSENT_NAMESPACE, Consent, Op, Query, Reply};
#[cfg(feature = "passkey")]
use keyscheme::KeyScheme;
#[cfg(feature = "passkey")]
use sha2::{Digest as _, Sha256};

use noded_client::form::url_encode;
#[cfg(feature = "passkey")]
use noded_client::identity::{account_by_number, admission, ask, submit};
#[cfg(feature = "passkey")]
use noded_client::wire::{Body, FRAME_NAMESPACE, Frame, Tip, salt};

#[cfg(feature = "passkey")]
use super::NetworkSeat;
use super::RpcClient;
#[cfg(feature = "passkey")]
use super::identity::{create_seated, submit_seated};

const NO_PASSKEYS: Both<&str> = Both::new(
    "This device can't use passkeys.",
    "이 기기에서는 패스키를 쓸 수 없습니다.",
);

/// One touch of a passkey: a WebAuthn ceremony on the auth page's RP ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touch {
    /// Make a discoverable passkey for the account `user` names, shown as `name`.
    Create { user: [u8; 40], name: String },
    /// Have a passkey sign `challenge`, `step` naming where the touch sits in its flow as `<n>/<of>`.
    Get {
        challenge: [u8; 32],
        step: &'static str,
    },
}

impl Touch {
    pub fn op(&self) -> &'static str {
        match self {
            Touch::Create { .. } => "create",
            Touch::Get { .. } => "get",
        }
    }

    pub fn is_last(&self) -> bool {
        let step = match self {
            Touch::Create { .. } => "1/2",
            Touch::Get { step, .. } => step,
        };
        step.split_once('/').is_some_and(|(n, of)| n == of)
    }

    pub fn fragment(&self) -> String {
        match self {
            Touch::Create { user, name } => format!(
                "op=create&challenge={}&user={}&name={}&step=1/2",
                B64.encode(rand::random::<[u8; 32]>()),
                B64.encode(user),
                url_encode(name)
            ),
            Touch::Get { challenge, step } => {
                format!("op=get&challenge={}&step={step}", B64.encode(challenge))
            }
        }
    }
}

/// What a touch answered.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// The new passkey's public key, a compressed SEC1 point.
    Created(Vec<u8>),
    /// A passkey's signature over the touch's challenge.
    Asserted(Assertion),
}

impl Answer {
    pub fn of_page(json: &str) -> Result<Answer, Phrase> {
        let value: serde_json::Value = serde_json::from_str(json).map_err(|_| {
            phrase(
                "The browser sent back something unreadable. Try again.",
                "브라우저가 읽을 수 없는 응답을 보냈습니다. 다시 시도하세요.",
            )
        })?;
        if let Some(error) = value["error"].as_str() {
            return Err(refusal(error));
        }
        let binary = |field: &str| {
            value[field]
                .as_str()
                .and_then(|text| B64.decode(text).ok())
                .ok_or_else(|| {
                    phrase(
                        format!("The browser's answer is missing {field}. Try again."),
                        format!("브라우저의 응답에 {field} 값이 없습니다. 다시 시도하세요."),
                    )
                })
        };
        match value["op"].as_str() {
            Some("create") => Answer::created(binary("publicKey")?),
            Some("get") => Ok(Answer::Asserted(Assertion {
                authenticator_data: binary("authenticatorData")?,
                client_data_json: binary("clientDataJSON")?,
                signature: binary("signature")?,
                user_handle: binary("userHandle").ok(),
            })),
            _ => Err(phrase(
                "The browser's answer names no step. Try again.",
                "브라우저의 응답에 단계가 없습니다. 다시 시도하세요.",
            )),
        }
    }

    pub fn of_public_key_info(spki: &[u8]) -> Result<Answer, Phrase> {
        Answer::created(compressed_point(spki).unwrap_or_default())
    }

    pub fn of_assertion(
        authenticator_data: Vec<u8>,
        client_data_json: Vec<u8>,
        der_signature: &[u8],
        user_handle: Option<Vec<u8>>,
    ) -> Result<Answer, Phrase> {
        let signature = raw_signature(der_signature).ok_or_else(|| {
            phrase(
                "The browser returned a signature Ducktape can't read.",
                "브라우저가 Ducktape이 읽을 수 없는 서명을 보냈습니다.",
            )
        })?;
        Ok(Answer::Asserted(Assertion {
            authenticator_data,
            client_data_json,
            signature,
            user_handle,
        }))
    }

    #[cfg(not(feature = "passkey"))]
    fn created(_: Vec<u8>) -> Result<Answer, Phrase> {
        Err(NO_PASSKEYS.into())
    }

    #[cfg(feature = "passkey")]
    fn created(key: Vec<u8>) -> Result<Answer, Phrase> {
        match KeyScheme::Secp256r1.pubkey_wellformed(&key) {
            true => Ok(Answer::Created(key)),
            false => Err(unusable_key()),
        }
    }
}

#[cfg(feature = "passkey")]
fn unusable_key() -> Phrase {
    phrase(
        "The browser returned a key Ducktape can't use.",
        "브라우저가 Ducktape이 쓸 수 없는 키를 보냈습니다.",
    )
}

/// A passkey's signature as keyscheme's envelope takes it, the signature raw `R ‖ S`.
#[derive(Debug, PartialEq, Eq)]
pub struct Assertion {
    pub authenticator_data: Vec<u8>,
    pub client_data_json: Vec<u8>,
    pub signature: Vec<u8>,
    pub user_handle: Option<Vec<u8>>,
}

#[cfg(feature = "passkey")]
impl Assertion {
    pub fn proof(&self) -> Vec<u8> {
        keyscheme::webauthn_proof(
            &self.authenticator_data,
            &self.client_data_json,
            &self.signature,
        )
    }
}

pub fn refusal(error: &str) -> Phrase {
    match error {
        "NotAllowedError" | "AbortError" => phrase(
            "The passkey step was cancelled or timed out. Try again.",
            "패스키 단계가 취소됐거나 시간이 지났습니다. 다시 시도하세요.",
        ),
        "InvalidStateError" => phrase(
            "That authenticator already holds a passkey for this account.",
            "그 인증기에는 이미 이 계정의 패스키가 있습니다.",
        ),
        "SecurityError" => phrase(
            "The browser refused a passkey on this page.",
            "브라우저가 이 페이지에서 패스키를 거절했습니다.",
        ),
        "NotSupportedError" => phrase(
            "This browser or authenticator doesn't support passkeys.",
            "이 브라우저나 인증기는 패스키를 지원하지 않습니다.",
        ),
        other => phrase(
            format!("The passkey step failed ({other}). Try again."),
            format!("패스키 단계가 실패했습니다 ({other}). 다시 시도하세요."),
        ),
    }
}

fn compressed_point(spki: &[u8]) -> Option<Vec<u8>> {
    let point = spki.get(spki.len().checked_sub(65)?..)?;
    let (&tag, xy) = point.split_first()?;
    let (x, y) = xy.split_at(32);
    (tag == 0x04).then(|| [&[0x02 | (y[31] & 1)][..], x].concat())
}

fn raw_signature(der: &[u8]) -> Option<Vec<u8>> {
    let [0x30, _, integers @ ..] = der else {
        return None;
    };
    let (r, rest) = der_integer(integers)?;
    let (s, _) = der_integer(rest)?;
    Some([r, s].concat())
}

fn der_integer(der: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let [0x02, len, rest @ ..] = der else {
        return None;
    };
    let (integer, rest) = rest.split_at_checked(usize::from(*len))?;
    let significant = &integer[integer.iter().take_while(|&&byte| byte == 0).count()..];
    let padding = 32usize.checked_sub(significant.len())?;
    Some(([vec![0; padding], significant.to_vec()].concat(), rest))
}

#[cfg(feature = "passkey")]
fn passkeys() -> Result<&'static dyn crate::contract::Passkeys, Phrase> {
    crate::contract::os()
        .passkeys()
        .ok_or_else(|| NO_PASSKEYS.into())
}

#[cfg(feature = "passkey")]
async fn touched(touch: Touch) -> Result<Answer, Phrase> {
    passkeys()?.touch(touch).await
}

#[cfg(feature = "passkey")]
fn another_step() -> Phrase {
    phrase(
        "The browser answered a different step. Try again.",
        "브라우저가 다른 단계에 응답했습니다. 다시 시도하세요.",
    )
}

#[cfg(feature = "passkey")]
async fn created(touch: Touch) -> Result<Vec<u8>, Phrase> {
    match touched(touch).await? {
        Answer::Created(key) => Ok(key),
        Answer::Asserted(_) => Err(another_step()),
    }
}

#[cfg(feature = "passkey")]
async fn asserted(challenge: [u8; 32], step: &'static str) -> Result<Assertion, Phrase> {
    match touched(Touch::Get { challenge, step }).await? {
        Answer::Asserted(assertion) => Ok(assertion),
        Answer::Created(_) => Err(another_step()),
    }
}

#[cfg(not(feature = "passkey"))]
pub async fn create_account(_: &RpcClient, _: &super::NetworkSeat, _: &str) -> Result<(), Phrase> {
    Err(NO_PASSKEYS.into())
}

#[cfg(not(feature = "passkey"))]
pub async fn sign_in(_: &RpcClient, _: &super::NetworkSeat) -> Result<(), Phrase> {
    Err(NO_PASSKEYS.into())
}

#[cfg(feature = "passkey")]
pub async fn create_account(
    client: &RpcClient,
    seat: &NetworkSeat,
    name: &str,
) -> Result<(), Phrase> {
    passkeys()?.here().await?;
    let network = seat.network();
    let genesis = genesis_of(client, seat).await?;
    let device = seat.seated_key().await.map_err(|refusal| refusal.0)?;
    let number = match ask(
        client,
        network,
        Query::OfKey {
            key: device.clone(),
        },
        &*seat.query_signer(),
    )
    .await?
    {
        Reply::Number(Some(number)) => number,
        _ => create_seated(client, seat, name).await?,
    };
    let passkey = created(Touch::Create {
        user: user_handle(&genesis, number),
        name: format!("{name} · {network}"),
    })
    .await?;
    let admission = admission(
        client,
        network,
        abi::Scheme::Secp256r1,
        passkey.clone(),
        number,
        &*seat.query_signer(),
    )
    .await?;
    let proof = (seat.seats())
        .seated_sign(&device, CONSENT_NAMESPACE, &admission.preimage())
        .await
        .map_err(|refusal| refusal.0)?;
    let add = Op::AddKey {
        scheme: abi::Scheme::Secp256r1,
        label: Some("Passkey".into()),
        consent: Consent {
            key: device,
            account: number,
            expires_at: admission.expires_at,
            proof,
        },
    };
    let anchor = client
        .status()
        .await
        .map_err(|error| error.said())?
        .anchor();
    let target = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| error.said())?;
    let body = passkey_body(&passkey, network, anchor, &target, abi::encode(&add));
    let assertion = asserted(
        keyscheme::webauthn_challenge(FRAME_NAMESPACE, &body.preimage()),
        "2/2",
    )
    .await?;
    let frame = passkey_frame(body, &assertion).ok_or_else(|| {
        phrase(
            "That was a different passkey than the one just made. Choose the new one.",
            "방금 만든 패스키가 아닙니다. 새로 만든 것을 고르세요.",
        )
    })?;
    submit(client, frame.encode()).await?;
    Ok(())
}

#[cfg(feature = "passkey")]
pub async fn sign_in(client: &RpcClient, seat: &NetworkSeat) -> Result<(), Phrase> {
    passkeys()?.here().await?;
    let network = seat.network();
    let genesis = genesis_of(client, seat).await?;
    let hint = asserted(rand::random(), "1/2").await?;
    let number = account_of_handle(network, &genesis, hint.user_handle.as_deref())?;
    let account = account_by_number(client, network, number, &*seat.query_signer()).await?;
    let device = seat.seated_key().await.map_err(|refusal| refusal.0)?;
    let scheme = seat.seated_scheme().map_err(|refusal| refusal.0)?;
    let admission = admission(
        client,
        network,
        scheme,
        device.clone(),
        number,
        &*seat.query_signer(),
    )
    .await?;
    let preimage = admission.preimage();
    let consent = asserted(
        keyscheme::webauthn_challenge(CONSENT_NAMESPACE, &preimage),
        "2/2",
    )
    .await?;
    let proof = consent.proof();
    let key = consenting_key(&account, &preimage, &proof).ok_or_else(|| {
        phrase(
            "That passkey isn't on this account. Use the same passkey both times.",
            "이 계정의 패스키가 아닙니다. 두 번 모두 같은 패스키를 쓰세요.",
        )
    })?;
    let add = Op::AddKey {
        scheme,
        label: Some(crate::contract::os().facts().device_label.into()),
        consent: Consent {
            key,
            account: number,
            expires_at: admission.expires_at,
            proof,
        },
    };
    submit_seated(client, seat, &add).await.map(drop)
}

#[cfg(feature = "passkey")]
fn consenting_key(account: &identity::Account, preimage: &[u8], proof: &[u8]) -> Option<Vec<u8>> {
    account
        .keys()
        .iter()
        .filter(|held| held.scheme == abi::Scheme::Secp256r1)
        .find(|held| KeyScheme::Secp256r1.verify(&held.key, CONSENT_NAMESPACE, preimage, proof))
        .map(|held| held.key.clone())
}

#[cfg(feature = "passkey")]
fn passkey_body(pubkey: &[u8], network: &str, anchor: Tip, target: &str, payload: Vec<u8>) -> Body {
    Body {
        scheme: abi::Scheme::Secp256r1,
        signer: pubkey.to_vec(),
        network: network.as_bytes().to_vec(),
        anchor,
        salt: Some(salt()),
        target: target.to_owned(),
        payload,
        client: noded_client::wire::client(),
    }
}

#[cfg(feature = "passkey")]
fn passkey_frame(body: Body, assertion: &Assertion) -> Option<Frame> {
    let proof = assertion.proof();
    KeyScheme::Secp256r1
        .verify(&body.signer, FRAME_NAMESPACE, &body.preimage(), &proof)
        .then_some(Frame { body, proof })
}

#[cfg(feature = "passkey")]
async fn genesis_of(client: &RpcClient, seat: &NetworkSeat) -> Result<[u8; 32], Phrase> {
    let status = (client.status().await).map_err(|error| error.said())?;
    super::networks::told_apart(&status.network, &status.genesis)?;
    match crate::runtime::chain_of(&status) == seat.chain() {
        true => Ok(status.genesis),
        false => Err(phrase(
            "This node now runs another network. Connect to it again.",
            "이 노드는 이제 다른 네트워크의 노드입니다. 다시 연결하세요.",
        )),
    }
}

/// An authenticator holds one passkey per handle, so the handle names the network by its whole
/// genesis block, which no other network shares.
#[cfg(feature = "passkey")]
fn user_handle(genesis: &[u8; 32], number: u64) -> [u8; 40] {
    let mut handle = [0; 40];
    handle[..32].copy_from_slice(&chain_tag(genesis));
    handle[32..].copy_from_slice(&number.to_le_bytes());
    handle
}

#[cfg(feature = "passkey")]
fn chain_tag(genesis: &[u8; 32]) -> [u8; 32] {
    tag(b"ducktape:passkey-account:v2\0", genesis)
}

/// The tag of a passkey made before handles named a genesis; its account's keys still judge it.
#[cfg(feature = "passkey")]
fn name_tag(network: &str) -> [u8; 32] {
    tag(b"ducktape:passkey-account:v1\0", network.as_bytes())
}

#[cfg(feature = "passkey")]
fn tag(domain: &[u8], of: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(domain);
    hash.update(of);
    hash.finalize().into()
}

#[cfg(feature = "passkey")]
fn account_of_handle(
    network: &str,
    genesis: &[u8; 32],
    handle: Option<&[u8]>,
) -> Result<u64, Phrase> {
    let handle = handle
        .and_then(|bytes| <&[u8; 40]>::try_from(bytes).ok())
        .ok_or_else(|| {
            phrase(
                "That passkey wasn't made by Ducktape. Choose a Ducktape passkey.",
                "Ducktape에서 만든 패스키가 아닙니다. Ducktape 패스키를 고르세요.",
            )
        })?;
    let (tag, number) = handle.split_at(32);
    let ours = [chain_tag(genesis), name_tag(network)];
    if !ours.iter().any(|ours| tag == ours) {
        return Err(phrase(
            format!("That passkey belongs to another network. Choose one for {network}."),
            format!("다른 네트워크의 패스키입니다. {network}의 패스키를 고르세요."),
        ));
    }
    Ok(u64::from_le_bytes(number.try_into().expect("8 bytes")))
}

#[cfg(all(test, feature = "passkey"))]
mod tests {
    use super::*;
    use identity::Admission;
    use identity::Control;
    use keyscheme::testkit;

    const RP: &str = "auth.ducktape.industries";

    fn page_answer(
        sk: &p256::ecdsa::SigningKey,
        ns: &[u8],
        preimage: &[u8],
        handle: &[u8],
    ) -> Assertion {
        let (authenticator_data, client_data_json, signature) =
            testkit::passkey_assertion_parts(sk, RP, ns, preimage);
        let json = serde_json::json!({
            "op": "get",
            "credentialId": B64.encode([9; 16]),
            "authenticatorData": B64.encode(authenticator_data),
            "clientDataJSON": B64.encode(client_data_json),
            "signature": B64.encode(signature),
            "userHandle": B64.encode(handle),
        });
        match Answer::of_page(&json.to_string()).unwrap() {
            Answer::Asserted(assertion) => assertion,
            Answer::Created(_) => unreachable!(),
        }
    }

    #[test]
    fn a_passkey_signed_frame_verifies_as_the_node_verifies_it() {
        let sk = testkit::passkey(3);
        let pubkey = testkit::passkey_pubkey(&sk);
        let anchor = Tip {
            height: 9,
            id: [1; 32],
        };
        let body = passkey_body(&pubkey, "testkit", anchor, "owner/identity", vec![1, 2, 3]);
        assert_eq!(
            body.target, "owner/identity",
            "the frame goes where it was told"
        );
        assert!(body.salt.is_some(), "a passkey's write carries a salt");
        let assertion = page_answer(&sk, FRAME_NAMESPACE, &body.preimage(), &[]);
        let frame = passkey_frame(body, &assertion).expect("its own signer");
        let decoded: Frame = abi::decode(&frame.encode()).unwrap();
        let scheme: KeyScheme = abi::decode(&abi::encode(&decoded.body.scheme)).unwrap();
        assert_eq!(scheme, KeyScheme::Secp256r1);
        assert!(scheme.verify(
            &decoded.body.signer,
            FRAME_NAMESPACE,
            &decoded.body.preimage(),
            &decoded.proof
        ));

        let other = page_answer(
            &testkit::passkey(4),
            FRAME_NAMESPACE,
            &decoded.body.preimage(),
            &[],
        );
        assert!(passkey_frame(decoded.body, &other).is_none());
    }

    #[test]
    fn a_passkey_consent_verifies_and_names_the_key_that_gave_it() {
        let sk = testkit::passkey(5);
        let admission = Admission {
            network: b"testkit".to_vec(),
            scheme: abi::Scheme::Ed25519,
            key: vec![7; 32],
            generation: 0,
            account: 12,
            expires_at: 99,
        };
        let preimage = admission.preimage();
        let assertion = page_answer(
            &sk,
            CONSENT_NAMESPACE,
            &preimage,
            &user_handle(&[1; 32], 12),
        );
        assert_eq!(
            account_of_handle("testkit", &[1; 32], assertion.user_handle.as_deref()),
            Ok(12)
        );
        let key = |sk| identity::Key {
            scheme: abi::Scheme::Secp256r1,
            key: testkit::passkey_pubkey(sk),
            label: None,
            added_at: 0,
        };
        let account = identity::Account {
            number: 12,
            card: identity::Card {
                name: "ada".into(),
                avatar: None,
                bio: None,
                updated_at: 0,
            },
            control: Control::User {
                keys: vec![key(&testkit::passkey(6)), key(&sk)],
            },
        };
        let proof = assertion.proof();
        let signer = consenting_key(&account, &preimage, &proof).unwrap();
        assert_eq!(signer, testkit::passkey_pubkey(&sk));
        assert!(KeyScheme::Secp256r1.verify(&signer, CONSENT_NAMESPACE, &preimage, &proof));
        let elsewhere = Admission {
            account: 13,
            ..admission
        }
        .preimage();
        assert!(consenting_key(&account, &elsewhere, &proof).is_none());
    }

    #[test]
    fn a_device_consent_admits_a_passkey() {
        use commonware_cryptography::Signer as _;
        let device = commonware_cryptography::ed25519::PrivateKey::from_seed(1);
        let preimage = b"admission".to_vec();
        let proof = device.sign(CONSENT_NAMESPACE, &preimage);
        assert!(KeyScheme::Ed25519.verify(
            device.public_key().as_ref(),
            CONSENT_NAMESPACE,
            &preimage,
            proof.as_ref()
        ));
    }

    #[test]
    fn a_user_handle_names_its_network_and_account() {
        let handle = user_handle(&[1; 32], 258);
        assert_eq!(
            account_of_handle("testkit", &[1; 32], Some(&handle)),
            Ok(258)
        );
        assert!(account_of_handle("testkit", &[2; 32], Some(&handle)).is_err());
        assert!(account_of_handle("testkit", &[1; 32], None).is_err());
        assert!(account_of_handle("testkit", &[1; 32], Some(&[1; 39])).is_err());
    }

    #[test]
    fn a_touch_asks_in_the_pages_fields() {
        let get = Touch::Get {
            challenge: [0xff; 32],
            step: "2/2",
        };
        assert_eq!(
            get.fragment(),
            format!("op=get&challenge={}&step=2/2", B64.encode([0xff; 32]))
        );
        assert!(get.is_last());
        let create = Touch::Create {
            user: [1; 40],
            name: "ada · testkit".into(),
        };
        assert!(create.fragment().ends_with(&format!(
            "&user={}&name=ada%20%C2%B7%20testkit&step=1/2",
            B64.encode([1; 40])
        )));
        assert!(!create.is_last());
        let first = Touch::Get {
            challenge: [0; 32],
            step: "1/2",
        };
        assert!(!first.is_last());
    }

    #[test]
    fn where_passkeys_do_not_work_a_flow_ends_before_it_asks_or_makes_anything() {
        use crate::contract::testing::passkeys_for_test;
        let not_here = phrase("Not at this address.", "이 주소에서는 안 됩니다.");
        passkeys_for_test(Some(Err(not_here.clone())));
        let client = RpcClient::new("http://127.0.0.1:9");
        let seat = crate::backend::test_seat("testkit");
        let made = futures::executor::block_on(create_account(&client, &seat, "ada"));
        assert_eq!(made, Err(not_here.clone()));
        let signed_in = futures::executor::block_on(sign_in(&client, &seat));
        assert_eq!(signed_in, Err(not_here));
        passkeys_for_test(None);
    }

    #[test]
    fn a_page_error_reads_as_a_sentence() {
        let error = Answer::of_page(r#"{"op":"get","error":"NotAllowedError","message":"x"}"#);
        assert_eq!(error, Err(refusal("NotAllowedError")));
        let short_key = format!(r#"{{"op":"create","publicKey":"{}"}}"#, B64.encode([2; 32]));
        assert_eq!(Answer::of_page(&short_key), Err(unusable_key()));
    }

    #[test]
    fn a_strangers_assertion_signs_no_frame() {
        let body = passkey_body(
            &testkit::passkey_pubkey(&testkit::passkey(3)),
            "testkit",
            Tip {
                height: 0,
                id: [0; 32],
            },
            identity::PROGRAM,
            vec![1],
        );
        let stranger = page_answer(&testkit::passkey(4), FRAME_NAMESPACE, &body.preimage(), &[]);
        assert!(passkey_frame(body, &stranger).is_none());
    }

    #[test]
    fn the_browsers_own_answer_reads_as_the_pages() {
        let sk = testkit::passkey(7);
        let spki_prefix = [
            0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06,
            0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
        ];
        let point = sk.verifying_key().to_encoded_point(false);
        let spki = [&spki_prefix[..], point.as_bytes()].concat();
        assert_eq!(
            Answer::of_public_key_info(&spki),
            Ok(Answer::Created(testkit::passkey_pubkey(&sk)))
        );
        assert!(Answer::of_public_key_info(&spki[..64]).is_err());
        let (authenticator_data, client_data_json, raw) =
            testkit::passkey_assertion_parts(&sk, RP, CONSENT_NAMESPACE, b"admission");
        let der = p256::ecdsa::Signature::from_slice(&raw).unwrap().to_der();
        let answer = Answer::of_assertion(
            authenticator_data.clone(),
            client_data_json.clone(),
            der.as_bytes(),
            None,
        );
        let assertion = Assertion {
            authenticator_data,
            client_data_json,
            signature: raw,
            user_handle: None,
        };
        assert!(KeyScheme::Secp256r1.verify(
            &testkit::passkey_pubkey(&sk),
            CONSENT_NAMESPACE,
            b"admission",
            &assertion.proof()
        ));
        assert_eq!(answer, Ok(Answer::Asserted(assertion)));
        assert!(Answer::of_assertion(vec![], vec![], &[0x31], None).is_err());
    }

    #[test]
    fn two_networks_of_one_name_make_two_passkeys_for_the_same_account_number() {
        let (home, other) = ([1; 32], [2; 32]);
        let handle = user_handle(&home, 1);
        assert_ne!(handle, user_handle(&other, 1));
        assert_eq!(account_of_handle("home", &home, Some(&handle)), Ok(1));
        assert!(account_of_handle("home", &other, Some(&handle)).is_err());
    }

    #[test]
    fn a_passkey_made_before_handles_named_a_genesis_still_names_its_account() {
        let made = [&name_tag("home")[..], &7u64.to_le_bytes()].concat();
        assert_eq!(account_of_handle("home", &[1; 32], Some(&made)), Ok(7));
        assert!(account_of_handle("elsewhere", &[1; 32], Some(&made)).is_err());
    }
}
