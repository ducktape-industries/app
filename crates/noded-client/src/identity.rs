//! The identity program's client, as every flow onto an account uses it:
//! read an account, ask which account a key holds, build the admission a
//! consent signs, submit an op. [`join`](crate::join) builds on it.

use futures::StreamExt as _;
use identity::{Admission, Op, Query, Reply};

use crate::wire::{Layer, salt};
use crate::{Asked, Client, Error, Signer};

/// How long a consent stays good, in the chain's milliseconds.
pub const CONSENT_TTL_MS: u64 = 15 * 60 * 1000;

/// `query` asked of identity, in a query frame `signer` signs.
pub async fn ask(
    client: &Client,
    network: &str,
    query: Query,
    signer: &dyn Signer,
) -> Result<Reply, String> {
    let reply = client
        .role_query(
            Layer::Preconfirmed,
            signer,
            network.as_bytes(),
            abi::role::IDENTITY,
            abi::encode(&query),
        )
        .await
        .map_err(|asked| match asked {
            Asked::Unsigned(refused) => refused.to_string(),
            Asked::Node(error) => node_error(error.to_string()),
        })?;
    abi::decode(&reply).map_err(|refusal| refusal.sentence)
}

/// The account `number` on `network`.
pub async fn account_by_number(
    client: &Client,
    network: &str,
    number: u64,
    signer: &dyn Signer,
) -> Result<identity::Account, String> {
    match ask(client, network, Query::Get { number }, signer).await? {
        Reply::Account(Some(account)) => Ok(account),
        _ => Err(format!("This names an account {network} does not have.")),
    }
}

/// The account `key` belongs to on `network` — its number and name — or
/// `None` while the key acts as no account there: it holds none, or identity
/// refuses it as `unauthorized` (a suspended account, the one way `OfKey`
/// refuses a key). Any other refusal (a body cut short, a trap) says nothing
/// of the key: it is an `Err`, as a node that did not answer is.
pub async fn account_of_key(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    signer: &dyn Signer,
) -> Result<Option<(u64, String)>, String> {
    let asked = client
        .role_query(
            Layer::Preconfirmed,
            signer,
            network.as_bytes(),
            abi::role::IDENTITY,
            abi::encode(&Query::OfKey { key }),
        )
        .await;
    let reply = match asked {
        Err(Asked::Node(Error::Refused(refusal)))
            if refusal.reason == abi::reason::UNAUTHORIZED =>
        {
            return Ok(None);
        }
        Err(Asked::Unsigned(refused)) => return Err(refused.to_string()),
        reply => reply.map_err(|error| node_error(error.to_string()))?,
    };
    let number = match abi::decode(&reply).map_err(|refusal| refusal.sentence)? {
        Reply::Number(Some(number)) => number,
        _ => return Ok(None),
    };
    match ask(client, network, Query::Get { number }, signer).await? {
        Reply::Account(Some(account)) => Ok(Some((number, account.card.name))),
        _ => Ok(None),
    }
}

pub async fn reads_as(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    signer: &dyn Signer,
) -> Result<Option<u64>, String> {
    let asked = client
        .role_query(
            Layer::Preconfirmed,
            signer,
            network.as_bytes(),
            abi::role::IDENTITY,
            abi::encode(&Query::ReadsAs { key }),
        )
        .await;
    let reply = match asked {
        Err(Asked::Node(Error::Refused(refusal)))
            if refusal.reason == abi::reason::UNAUTHORIZED =>
        {
            return Ok(None);
        }
        Err(Asked::Unsigned(refused)) => return Err(refused.to_string()),
        reply => reply.map_err(|error| node_error(error.to_string()))?,
    };
    match abi::decode(&reply).map_err(|refusal| refusal.sentence)? {
        Reply::Number(number) => Ok(number),
        _ => Err("identity answered something other than an account number".into()),
    }
}

pub async fn add_reader_key(
    client: &Client,
    network: &str,
    account: u64,
    key: Vec<u8>,
    label: &str,
    signer: &dyn Signer,
) -> Result<(), String> {
    let op = Op::AddReaderKey {
        account,
        scheme: abi::Scheme::Ed25519,
        key,
        label: Some(label.to_owned()),
    };
    submit_signed(client, network, &op, signer).await.map(drop)
}

pub async fn generation(
    client: &Client,
    network: &str,
    key: &[u8],
    signer: &dyn Signer,
) -> Result<u64, String> {
    let query = Query::Generation { key: key.to_vec() };
    match ask(client, network, query, signer).await? {
        Reply::Generation(generation) => Ok(generation),
        _ => Err("identity answered something other than a generation".into()),
    }
}

/// An admission of `key` (of `scheme`) onto `account`, at the generation
/// identity holds for that key, good for [`CONSENT_TTL_MS`]: the preimage a
/// key already on the account signs to consent.
pub async fn admission(
    client: &Client,
    network: &str,
    scheme: abi::Scheme,
    key: Vec<u8>,
    account: u64,
    signer: &dyn Signer,
) -> Result<Admission, String> {
    Ok(Admission {
        network: network.as_bytes().to_vec(),
        scheme,
        generation: generation(client, network, &key, signer).await?,
        key,
        account,
        expires_at: chain_time(client).await? + CONSENT_TTL_MS,
    })
}

/// The chain's time (unix ms): the newest block's, by which identity judges a
/// consent's end, so this device's clock has no say in it. A key on no account
/// yet may read it too.
async fn chain_time(client: &Client) -> Result<u64, String> {
    let mut heads = (client.heads_kept().await).map_err(|error| error.to_string())?;
    match heads.next().await {
        Some(head) => head
            .map(|head| head.time)
            .map_err(|error| error.to_string()),
        None => Err("the node closed the connection before it named a block".into()),
    }
}

/// `op` in a frame `signer` signs, anchored at the node's tip, submitted.
pub async fn submit_signed(
    client: &Client,
    network: &str,
    op: &Op,
    signer: &dyn Signer,
) -> Result<Vec<u8>, String> {
    let anchor = client
        .status()
        .await
        .map_err(|error| node_error(error.to_string()))?
        .anchor();
    let target = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| node_error(error.to_string()))?;
    let frame = crate::wire::sign(
        signer,
        network.as_bytes(),
        anchor,
        Some(salt()),
        &target,
        abi::encode(op),
    )
    .await
    .map_err(|refused| refused.to_string())?;
    submit(client, frame.encode()).await
}

/// An invite a device came to the node by: its 32-byte public key, and its secret's signature over
/// this use of it (identity's `InviteUse`, under `INVITE_NAMESPACE`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invited {
    pub key: Vec<u8>,
    pub proof: Vec<u8>,
}

/// `op` as a device that came to the node by `invite` signs it: a `Create` or `AddKey` in its
/// invited form, which uses the invite up; any other op as it is.
pub fn invited(op: Op, invite: Option<Invited>) -> Op {
    let Some(Invited { key: invite, proof }) = invite else {
        return op;
    };
    match op {
        Op::Create { name, scheme } => Op::CreateInvited {
            name,
            scheme,
            invite,
            proof,
        },
        Op::AddKey {
            scheme,
            label,
            consent,
        } => Op::AddKeyInvited {
            scheme,
            label,
            consent,
            invite,
            proof,
        },
        op => op,
    }
}

pub async fn submit(client: &Client, frame: Vec<u8>) -> Result<Vec<u8>, String> {
    let receipt = client
        .preconfirm(frame)
        .await
        .map_err(|error| node_error(error.to_string()))?;
    match receipt.outcome {
        abi::Outcome::Applied { output } => Ok(output),
        abi::Outcome::Rejected(refusal) => Err(rejected(refusal)),
    }
}

pub fn rejected(refusal: abi::Refusal) -> String {
    if refusal.reason == abi::reason::ALREADY_EXISTS {
        return "This device's key already belongs to an account. Unlock it instead.".into();
    }
    node_error(refusal.sentence)
}

pub fn node_error(sentence: String) -> String {
    if sentence.contains("expired") {
        return "That took too long and the consent expired. Try again.".into();
    }
    if sentence.contains("timed out") {
        return "The node did not answer in time. Retry in a moment.".into();
    }
    sentence
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::{FixedSigner, SignError};

    async fn node_answering_with_status_and_content_type(
        status: &'static str,
        kind: &'static str,
        body: Vec<u8>,
    ) -> Client {
        node_at(0, status, kind, body).await
    }

    async fn node_at(
        chain_time: u64,
        status: &'static str,
        kind: &'static str,
        body: Vec<u8>,
    ) -> Client {
        use futures::SinkExt as _;
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut asked = [0; 14];
                let read = stream.peek(&mut asked).await.unwrap_or(0);
                if &asked[..read] == b"GET /v1/heads " {
                    let mut heads = tokio_tungstenite::accept_async(stream).await.unwrap();
                    let head = crate::wire::Head {
                        height: 1,
                        id: [1; 32],
                        time: chain_time,
                    };
                    let head = tokio_tungstenite::tungstenite::Message::Binary(abi::encode(&head));
                    heads.send(head).await.unwrap();
                    continue;
                }
                let mut reader = tokio::io::BufReader::new(&mut stream);
                let (mut line, mut length) = (String::new(), 0);
                while reader.read_line(&mut line).await.unwrap_or(0) > 2 {
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let _ = reader.read_exact(&mut vec![0; length]).await;
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            }
        });
        let client = Client::new(url);
        client.heard(crate::wire::Tip {
            height: 1,
            id: [1; 32],
        });
        client.heard_roles(&abi::Roles::from_iter([(
            abi::role::IDENTITY,
            identity::PROGRAM,
        )]));
        client
    }

    fn status_binding(identity: &str) -> crate::wire::Status {
        crate::wire::Status {
            network: "testkit".into(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 4,
            tip: [5; 32],
            root: abi::Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: crate::wire::NODE_CONTRACT,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([(abi::role::IDENTITY, identity)]),
        }
    }

    async fn node_binding_identity(
        binds: &'static str,
        serves: &'static str,
    ) -> (Client, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = asked.clone();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut reader = tokio::io::BufReader::new(&mut stream);
                let (mut request, mut line, mut length) = (String::new(), String::new(), 0);
                reader.read_line(&mut request).await.unwrap();
                while reader.read_line(&mut line).await.unwrap_or(0) > 2 {
                    let sized = line
                        .split_once(':')
                        .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
                    if let Some((_, value)) = sized {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body).await;
                let (status, answer) = match request.starts_with("GET /v1/status ") {
                    true => ("200 OK", abi::encode(&status_binding(binds))),
                    false => {
                        let query: crate::wire::Query = abi::decode(&body).unwrap();
                        let crate::wire::Ask::Signed(frame) = query.ask else {
                            panic!("an unsigned query");
                        };
                        let frame: crate::wire::Frame = abi::decode(&frame).unwrap();
                        let target = frame.body.target.clone();
                        seen.lock().unwrap().push(target.clone());
                        match target == serves {
                            true => ("200 OK", abi::encode(&abi::encode(&Reply::Generation(3)))),
                            false => (
                                "400 Bad Request",
                                abi::encode(&abi::Refusal::new(
                                    abi::reason::UNKNOWN_PROGRAM,
                                    target,
                                )),
                            ),
                        }
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {BYTES}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&answer).await;
            }
        });
        let client = Client::new(url);
        client.heard(crate::wire::Tip {
            height: 1,
            id: [1; 32],
        });
        client.heard_roles(&abi::Roles::from_iter([(
            abi::role::IDENTITY,
            identity::PROGRAM,
        )]));
        (client, asked)
    }

    #[tokio::test]
    async fn a_moved_identity_role_is_asked_where_the_status_now_binds_it() {
        let (client, asked) = node_binding_identity("owner/identity", "owner/identity").await;
        let answered = generation(&client, "testkit", &[1], &FixedSigner).await;
        assert_eq!(answered, Ok(3));
        assert_eq!(
            *asked.lock().unwrap(),
            [identity::PROGRAM, "owner/identity"]
        );
        let again = generation(&client, "testkit", &[1], &FixedSigner).await;
        assert_eq!(again, Ok(3));
        assert_eq!(
            *asked.lock().unwrap(),
            [identity::PROGRAM, "owner/identity", "owner/identity"],
            "the moved binding is kept"
        );
    }

    #[tokio::test]
    async fn an_unknown_identity_the_status_still_binds_is_refused_as_it_came() {
        let (client, asked) = node_binding_identity(identity::PROGRAM, "nobody").await;
        let answered = generation(&client, "testkit", &[1], &FixedSigner).await;
        let refused = answered.unwrap_err();
        assert!(
            refused.starts_with(abi::reason::UNKNOWN_PROGRAM),
            "{refused}"
        );
        assert_eq!(*asked.lock().unwrap(), [identity::PROGRAM]);
    }

    const BYTES: &str = "application/octet-stream";
    const PLAIN: &str = "text/plain; charset=utf-8";

    #[tokio::test]
    async fn only_a_node_s_own_sentence_reaches_a_failure() {
        let client = node_answering_with_status_and_content_type(
            "503 Service Unavailable",
            PLAIN,
            b"the node is catching up".to_vec(),
        )
        .await;
        let error = client.status().await.unwrap_err().to_string();
        assert_eq!(error, "node answered 503: the node is catching up");
        let page = b"<html><head><title>301 Moved Permanently</title></head></html>".to_vec();
        let client =
            node_answering_with_status_and_content_type("301 Moved Permanently", "text/html", page)
                .await;
        let error = client.status().await.unwrap_err().to_string();
        assert_eq!(error, format!("node answered 301: {}", crate::NOT_A_NODE));
    }

    #[tokio::test]
    async fn a_refused_key_holds_no_account_and_a_failed_node_is_no_answer() {
        let refused = abi::Refusal::new(abi::reason::UNAUTHORIZED, "account 7 is suspended");
        let client = node_answering_with_status_and_content_type(
            "400 Bad Request",
            BYTES,
            abi::encode(&refused),
        )
        .await;
        let lookup = account_of_key(&client, "testkit", vec![1], &FixedSigner).await;
        assert_eq!(lookup, Ok(None));
        let trapped = abi::Refusal::new(abi::reason::TRAP, "out of fuel");
        let client = node_answering_with_status_and_content_type(
            "400 Bad Request",
            BYTES,
            abi::encode(&trapped),
        )
        .await;
        let lookup = account_of_key(&client, "testkit", vec![1], &FixedSigner).await;
        assert_eq!(lookup, Err("trap: out of fuel".into()));
        let client = node_answering_with_status_and_content_type(
            "503 Service Unavailable",
            PLAIN,
            b"down".to_vec(),
        )
        .await;
        let lookup = account_of_key(&client, "testkit", vec![1], &FixedSigner).await;
        assert!(lookup.is_err());
    }

    #[tokio::test]
    async fn an_admission_ends_by_the_chains_clock_on_a_device_twenty_minutes_slow() {
        let reply = abi::encode(&abi::encode(&Reply::Generation(3)));
        let device = rt::time::SystemTime::now()
            .duration_since(rt::time::UNIX_EPOCH)
            .unwrap();
        let chain = device.as_millis() as u64 + 20 * 60 * 1000;
        let client = node_at(chain, "200 OK", BYTES, reply).await;
        let built = admission(
            &client,
            "testkit",
            abi::Scheme::Secp256r1,
            vec![7; 32],
            12,
            &FixedSigner,
        )
        .await
        .unwrap();
        assert_eq!(
            built,
            Admission {
                network: b"testkit".to_vec(),
                scheme: abi::Scheme::Secp256r1,
                key: vec![7; 32],
                generation: 3,
                account: 12,
                expires_at: chain + CONSENT_TTL_MS,
            }
        );
    }

    #[tokio::test]
    async fn a_refused_signature_is_the_flows_answer() {
        struct Refusing;
        impl Signer for Refusing {
            fn scheme(&self) -> abi::Scheme {
                abi::Scheme::Ed25519
            }
            fn public_key(&self) -> Vec<u8> {
                vec![1; 32]
            }
            fn sign<'a>(
                &'a self,
                _: &'a [u8],
                _: &'a [u8],
            ) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
                Box::pin(std::future::ready(Err(SignError(
                    "the key store refused".into(),
                ))))
            }
        }
        let status = crate::wire::Status {
            network: "testkit".into(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 4,
            tip: [5; 32],
            root: abi::Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: crate::wire::NODE_CONTRACT,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([
                (abi::role::PROGRAMS, "r"),
                (abi::role::VALIDATORS, "v"),
                (abi::role::IDENTITY, "i"),
                (abi::role::BLOBS, "b"),
                (abi::role::AWAITS, "a"),
            ]),
        };
        let client =
            node_answering_with_status_and_content_type("200 OK", BYTES, abi::encode(&status))
                .await;
        let create = Op::Create {
            name: "a".into(),
            scheme: abi::Scheme::Ed25519,
        };
        let submitted = submit_signed(&client, "testkit", &create, &Refusing).await;
        assert_eq!(submitted, Err("the key store refused".into()));
        let asked = ask(&client, "testkit", Query::Get { number: 1 }, &Refusing).await;
        assert!(matches!(asked, Err(sentence) if sentence == "the key store refused"));
    }

    #[test]
    fn an_identity_refusal_reads_by_its_token() {
        let taken = abi::Refusal::new(abi::reason::ALREADY_EXISTS, "reworded upstream");
        assert!(rejected(taken).starts_with("This device's key already belongs"));
        let expired = abi::Refusal::new("unauthorized", "the consent has expired");
        assert!(rejected(expired).contains("consent expired"));
    }
}
