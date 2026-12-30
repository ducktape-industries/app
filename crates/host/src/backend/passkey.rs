//! Passkeys onto an account, the auth page's host their RP ID: each flow chains touches the shell runs
//! (`contract::Passkeys`), asked and answered in the auth page's own fields (ducktape-industries/auth README).
//! A passkey creates an account or admits a device's key into it; this device's key still signs every write.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use ducktape_locale::Phrase;
#[cfg(feature = "passkey")]
use identity::{CONSENT_NAMESPACE, Consent, Op};
#[cfg(feature = "passkey")]
use keyscheme::KeyScheme;
#[cfg(feature = "passkey")]
use sha2::{Digest as _, Sha256};

use noded_client::form::url_encode;
#[cfg(feature = "passkey")]
use noded_client::identity::{admission, number_of_key, submit};
#[cfg(feature = "passkey")]
use noded_client::wire::{Body, FRAME_NAMESPACE, Frame, Tip, salt};

#[cfg(feature = "passkey")]
use super::NetworkSeat;
use super::RpcClient;
#[cfg(feature = "passkey")]
use super::identity::{create_seated, named, submit_seated};

const NO_PASSKEYS: Phrase = crate::sentences::this_device_cant_use_passkeys;

/// One touch of a passkey: a WebAuthn ceremony on the auth page's RP ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touch {
    /// Make a discoverable passkey for the account `user` names, shown as `name`.
    Create { user: [u8; 40], name: String },
    /// Have a passkey sign `challenge`, `step` naming where the touch sits in its flow as `<n>/<of>`. One that
    /// `checks` signs only once whoever holds it was checked, by a face, a finger or a PIN of its own.
    Get {
        challenge: [u8; 32],
        step: &'static str,
        checks: bool,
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
            Touch::Get {
                challenge,
                step,
                checks,
            } => {
                let verify = match checks {
                    true => "&verify=required",
                    false => "",
                };
                let challenge = B64.encode(challenge);
                format!("op=get&challenge={challenge}&step={step}{verify}")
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
        let value: serde_json::Value = serde_json::from_str(json)
            .map_err(|_| phrase!(browser_sent_back_something_unreadable))?;
        if let Some(error) = value["error"].as_str() {
            return Err(refusal(error));
        }
        let binary = |field: &str| {
            value[field]
                .as_str()
                .and_then(|text| B64.decode(text).ok())
                .ok_or_else(|| phrase!(browsers_answer_is_missing_field, field))
        };
        match value["op"].as_str() {
            Some("create") => Answer::created(binary("publicKey")?),
            Some("get") => Ok(Answer::Asserted(Assertion {
                authenticator_data: binary("authenticatorData")?,
                client_data_json: binary("clientDataJSON")?,
                signature: binary("signature")?,
                user_handle: binary("userHandle").ok(),
            })),
            _ => Err(phrase!(browsers_answer_names_no_step)),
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
        let signature = raw_signature(der_signature)
            .ok_or(phrase!(browser_returned_signature_ducktape_cant))?;
        Ok(Answer::Asserted(Assertion {
            authenticator_data,
            client_data_json,
            signature,
            user_handle,
        }))
    }

    #[cfg(not(feature = "passkey"))]
    fn created(_: Vec<u8>) -> Result<Answer, Phrase> {
        Err(NO_PASSKEYS)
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
    phrase!(browser_returned_key_ducktape_cant)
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
        "NotAllowedError" | "AbortError" => phrase!(passkey_step_was_cancelled_or),
        "InvalidStateError" => phrase!(that_authenticator_already_holds_passkey),
        "SecurityError" => phrase!(browser_refused_passkey_on_this),
        "NotSupportedError" => phrase!(this_browser_or_authenticator_doesnt),
        other => phrase!(passkey_step_failed_other_try, other),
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
    crate::contract::os().passkeys().ok_or(NO_PASSKEYS)
}

#[cfg(feature = "passkey")]
async fn touched(touch: Touch) -> Result<Answer, Phrase> {
    passkeys()?.touch(touch).await
}

#[cfg(feature = "passkey")]
fn another_step() -> Phrase {
    phrase!(browser_answered_different_step_try)
}

#[cfg(feature = "passkey")]
async fn created(touch: Touch) -> Result<Vec<u8>, Phrase> {
    match touched(touch).await? {
        Answer::Created(key) => Ok(key),
        Answer::Asserted(_) => Err(another_step()),
    }
}

#[cfg(feature = "passkey")]
async fn assertion(touch: Touch) -> Result<Assertion, Phrase> {
    match touched(touch).await? {
        Answer::Asserted(assertion) => Ok(assertion),
        Answer::Created(_) => Err(another_step()),
    }
}

/// Whether a passkey may sign what counts for its account here.
pub fn signs_here() -> bool {
    cfg!(feature = "passkey") && crate::contract::os().passkeys().is_some()
}

#[cfg(not(feature = "passkey"))]
pub async fn signer(_: &[Vec<u8>]) -> Result<Arc<dyn noded_client::Signer>, Phrase> {
    Err(NO_PASSKEYS)
}

/// Signs with one of `keys`, checking its person each time. Of several the person picks one by a touch first.
#[cfg(feature = "passkey")]
pub async fn signer(keys: &[Vec<u8>]) -> Result<Arc<dyn noded_client::Signer>, Phrase> {
    passkeys()?.here().await?;
    let key = match keys {
        [only] => only.clone(),
        _ => {
            let picked = Touch::Get {
                challenge: rand::random(),
                step: "1/2",
                checks: false,
            };
            let candidates =
                keyscheme::webauthn_signer_candidates(&assertion(picked).await?.proof());
            (candidates.into_iter())
                .find(|key| keys.contains(key))
                .ok_or(phrase!(that_passkey_doesnt_approve))?
        }
    };
    Ok(Arc::new(Checked {
        key,
        turn: tokio::sync::Mutex::new(()),
    }))
}

/// A passkey that checks its person for every signature, one after another.
#[cfg(feature = "passkey")]
struct Checked {
    key: Vec<u8>,
    turn: tokio::sync::Mutex<()>,
}

#[cfg(feature = "passkey")]
impl noded_client::Signer for Checked {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Secp256r1
    }

    fn public_key(&self) -> Vec<u8> {
        self.key.clone()
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
        Box::pin(async move {
            let _turn = self.turn.lock().await;
            let touch = Touch::Get {
                challenge: keyscheme::webauthn_challenge(namespace, message),
                step: "1/1",
                checks: true,
            };
            let proof = assertion(touch)
                .await
                .map_err(noded_client::SignError)?
                .proof();
            match KeyScheme::Secp256r1.verify(&self.key, namespace, message, &proof) {
                true => Ok(proof),
                false => Err(noded_client::SignError(phrase!(
                    that_passkey_doesnt_approve
                ))),
            }
        })
    }
}

#[cfg(not(feature = "passkey"))]
pub async fn create_account(
    _: &RpcClient,
    _: &super::NetworkSeat,
    _: &str,
) -> Result<Option<(u64, String)>, Phrase> {
    Err(NO_PASSKEYS)
}

#[cfg(not(feature = "passkey"))]
pub async fn sign_in(
    _: &RpcClient,
    _: &super::NetworkSeat,
) -> Result<Option<(u64, String)>, Phrase> {
    Err(NO_PASSKEYS)
}

#[cfg(feature = "passkey")]
pub async fn create_account(
    client: &RpcClient,
    seat: &NetworkSeat,
    name: &str,
) -> Result<Option<(u64, String)>, Phrase> {
    passkeys()?.here().await?;
    let network = seat.network();
    let genesis = genesis_of(client, seat).await?;
    let device = seat.seated_key().await.map_err(|refusal| refusal.0)?;
    let reader = seat.query_signer();
    let number = match number_of_key(client, network, device.clone(), &*reader).await? {
        Some(number) => number,
        None => create_seated(client, seat, name).await?,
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
        &*reader,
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
    let newest = client
        .status()
        .await
        .map_err(|error| error.said())?
        .anchor();
    let anchor = client
        .anchor_near(newest)
        .await
        .map_err(|error| error.said())?;
    let target = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| error.said())?;
    let body = passkey_body(&passkey, network, anchor, &target, abi::encode(&add));
    let assertion = assertion(Touch::Get {
        challenge: keyscheme::webauthn_challenge(FRAME_NAMESPACE, &body.preimage()),
        step: "2/2",
        checks: false,
    })
    .await?;
    let frame = passkey_frame(body, &assertion).ok_or(phrase!(that_was_different_passkey_than))?;
    submit(client, frame.encode()).await?;
    Ok(Some((number, name.to_owned())))
}

#[cfg(feature = "passkey")]
pub async fn sign_in(
    client: &RpcClient,
    seat: &NetworkSeat,
) -> Result<Option<(u64, String)>, Phrase> {
    passkeys()?.here().await?;
    let network = seat.network();
    let genesis = genesis_of(client, seat).await?;
    let hint = assertion(Touch::Get {
        challenge: rand::random(),
        step: "1/2",
        checks: false,
    })
    .await?;
    let number = account_of_handle(network, &genesis, hint.user_handle.as_deref())?;
    let key = passkey_on(client, seat, number, &hint.proof()).await?;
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
    let has_guards = !super::guard::of(client, seat, number).await?.is_empty();
    let consent = assertion(Touch::Get {
        challenge: keyscheme::webauthn_challenge(CONSENT_NAMESPACE, &preimage),
        step: "2/2",
        checks: has_guards,
    })
    .await?;
    let proof = consent.proof();
    if !KeyScheme::Secp256r1.verify(&key, CONSENT_NAMESPACE, &preimage, &proof) {
        return Err(phrase!(that_was_different_passkey_than_first));
    }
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
    submit_seated(client, seat, &add).await?;
    Ok(named(client, seat, number).await)
}

#[cfg(feature = "passkey")]
async fn passkey_on(
    client: &RpcClient,
    seat: &NetworkSeat,
    number: u64,
    proof: &[u8],
) -> Result<Vec<u8>, Phrase> {
    let (network, signer) = (seat.network(), seat.query_signer());
    for key in keyscheme::webauthn_signer_candidates(proof) {
        let on = number_of_key(client, network, key.clone(), &*signer).await?;
        if on == Some(number) {
            return Ok(key);
        }
    }
    Err(phrase!(that_passkey_isnt_on_its, network))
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
        false => Err(phrase!(this_node_now_runs_another)),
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
        .ok_or(phrase!(that_passkey_wasnt_made_by))?;
    let (tag, number) = handle.split_at(32);
    let ours = [chain_tag(genesis), name_tag(network)];
    if !ours.iter().any(|ours| tag == ours) {
        return Err(phrase!(that_passkey_belongs_to_another, network));
    }
    Ok(u64::from_le_bytes(number.try_into().expect("8 bytes")))
}

#[cfg(all(test, feature = "passkey"))]
mod tests {
    use super::*;
    use identity::Admission;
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
    fn a_first_touch_leaves_the_passkeys_key_among_a_few_and_the_second_consents_under_it() {
        let sk = testkit::passkey(5);
        let key = testkit::passkey_pubkey(&sk);
        let handle = user_handle(&[1; 32], 12);
        let hint = page_answer(&sk, b"any", b"challenge", &handle);
        assert_eq!(
            account_of_handle("testkit", &[1; 32], hint.user_handle.as_deref()),
            Ok(12)
        );
        assert!(keyscheme::webauthn_signer_candidates(&hint.proof()).contains(&key));

        let admission = Admission {
            network: b"testkit".to_vec(),
            scheme: abi::Scheme::Ed25519,
            key: vec![7; 32],
            generation: 0,
            account: 12,
            expires_at: 99,
        };
        let consents = |sk, admission: &Admission| {
            let preimage = admission.preimage();
            let proof = page_answer(sk, CONSENT_NAMESPACE, &preimage, &handle).proof();
            KeyScheme::Secp256r1.verify(&key, CONSENT_NAMESPACE, &admission.preimage(), &proof)
        };
        assert!(consents(&sk, &admission));
        assert!(!consents(&testkit::passkey(6), &admission));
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
            checks: false,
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
            checks: true,
        };
        assert!(!first.is_last());
        assert!(first.fragment().ends_with("&step=1/2&verify=required"));
    }

    #[test]
    fn where_passkeys_do_not_work_a_flow_ends_before_it_asks_or_makes_anything() {
        use crate::contract::testing::passkeys_for_test;
        let not_here = Phrase::as_is("Not at this address.");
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
            identity_contract::PROGRAM,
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
