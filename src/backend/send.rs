//! `ducktape-app send <network> <program> <op>`: one transaction from the
//! terminal to a network this app has connected to, signed with this
//! device's key for it. `main.rs` dispatches it; the README says how to use it.

use std::fmt;
use std::sync::Arc;

use ducktape_host::contract::NetworkKeys;
use ducktape_host::runtime::Sent as Landing;
use noded_client::hex::{hex_decode, hex_encode};
use noded_client::wire::Status;
use serde_json::Value;

use super::convert::{self, Unconverted};
use super::{NetworkRecord, RpcClient};

pub(crate) const USAGE: &str =
    "usage: ducktape-app send <network> <program> <op as JSON, hex or base64>";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Ask {
    pub(crate) network: String,
    pub(crate) program: String,
    pub(crate) call: Call,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Call {
    Json(Value),
    Bytes(Vec<u8>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Wrong {
    Count,
    Json(String),
    Unread,
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Wrong::Count => f.write_str("it takes three arguments"),
            Wrong::Json(error) => write!(f, "the op starts as JSON and does not parse ({error})"),
            Wrong::Unread => f.write_str("the op is neither JSON, hex nor base64"),
        }
    }
}

impl Ask {
    pub(crate) fn parse(args: &[String]) -> Result<Ask, Wrong> {
        let [network, program, op] = args else {
            return Err(Wrong::Count);
        };
        Ok(Ask {
            network: network.clone(),
            program: program.clone(),
            call: Call::read(op)?,
        })
    }
}

impl Call {
    pub(crate) fn read(given: &str) -> Result<Call, Wrong> {
        let given = given.trim();
        if given.starts_with(['{', '"']) {
            let parsed = serde_json::from_str(given);
            return parsed
                .map(Call::Json)
                .map_err(|error| Wrong::Json(error.to_string()));
        }
        let digits = given.strip_prefix("0x").unwrap_or(given);
        if let Ok(bytes) = hex_decode(digits) {
            return Ok(Call::Bytes(bytes));
        }
        base64_read(given).map(Call::Bytes).ok_or(Wrong::Unread)
    }
}

fn base64_read(given: &str) -> Option<Vec<u8>> {
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
    let bare = given.trim_end_matches('=');
    let standard = STANDARD_NO_PAD.decode(bare);
    standard.or_else(|_| URL_SAFE_NO_PAD.decode(bare)).ok()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bound {
    pub(crate) network: String,
    pub(crate) founded: u64,
    pub(crate) url: String,
}

impl Bound {
    pub(crate) fn full(&self) -> String {
        chain_name(&self.network, self.founded)
    }
}

pub(crate) fn chain_name(network: &str, founded: u64) -> String {
    format!("{network}+{founded}")
}

pub(crate) fn bound(networks: &[NetworkRecord]) -> Vec<Bound> {
    ducktape_host::session::known_networks(networks)
        .into_iter()
        .map(|network| Bound {
            url: network.node().to_owned(),
            network: network.name,
            founded: network.founded,
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) network: String,
    pub(crate) founded: Option<u64>,
    pub(crate) url: String,
}

pub(crate) fn runs(network: &str, founded: Option<u64>, status: &Status) -> bool {
    let named = status.network == network;
    let founded = founded.is_none_or(|founded| founded == status.time);
    named && founded
}

pub(crate) fn named<'a>(bound: &'a [Bound], asked: &str) -> Option<&'a Bound> {
    (bound.iter().find(|chain| chain.full() == asked))
        .or_else(|| bound.iter().find(|chain| chain.network == asked))
}

pub(crate) fn target(bound: &[Bound], asked: &str) -> Option<Target> {
    let chain = named(bound, asked)?;
    Some(Target {
        network: chain.network.clone(),
        founded: (chain.full() == asked).then_some(chain.founded),
        url: chain.url.clone(),
    })
}

#[derive(Debug)]
pub(crate) enum Failure {
    Runtime(std::io::Error),
    Unbound(String),
    Unreached {
        url: String,
        error: noded_client::Error,
    },
    Elsewhere {
        url: String,
        runs: String,
    },
    Keyring(String),
    NoKey {
        url: String,
        chain: String,
    },
    Key(String),
    Password(std::io::Error),
    Unconverted(Unconverted),
    Unsent(view_wire::Error),
    InDoubt {
        frame: [u8; 32],
        until: u64,
    },
}

impl Failure {
    pub(crate) fn exit_code(&self) -> i32 {
        match self {
            Failure::Unbound(_) => 2,
            _ => 1,
        }
    }

    fn names_the_bound(&self) -> bool {
        matches!(
            self,
            Failure::Unbound(_)
                | Failure::Unreached { .. }
                | Failure::Elsewhere { .. }
                | Failure::NoKey { .. }
        )
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Runtime(error) => write!(f, "no async runtime could start: {error}"),
            Failure::Unbound(asked) => {
                write!(f, "no network called {asked} is bound on this device")
            }
            Failure::Unreached { url, error } => {
                write!(f, "tried {url}, which did not answer: {error}")
            }
            Failure::Elsewhere { url, runs } => write!(f, "tried {url}, which now runs {runs}"),
            Failure::Keyring(sentence) | Failure::Key(sentence) => f.write_str(sentence),
            Failure::NoKey { url, chain } => write!(
                f,
                "tried {url}, which runs {chain}; this device holds no key for that chain"
            ),
            Failure::Password(error) => write!(f, "the password could not be read: {error}"),
            Failure::Unconverted(unconverted @ Unconverted::Schemaless(_)) => {
                write!(f, "{unconverted}; send its bytes as hex or base64")
            }
            Failure::Unconverted(unconverted) => write!(f, "{unconverted}"),
            Failure::Unsent(error) => write!(f, "{}: {}", error.code, error.message),
            Failure::InDoubt { frame, until } => write!(
                f,
                "how frame {} ended is not known; a block may carry it, or have carried it, up to {until}",
                hex_encode(frame)
            ),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Sent {
    pub(crate) frame: [u8; 32],
    pub(crate) height: Option<u64>,
    pub(crate) outcome: abi::Outcome,
}

impl Sent {
    pub(crate) fn exit_code(&self) -> i32 {
        match self.outcome {
            abi::Outcome::Applied { .. } => 0,
            abi::Outcome::Rejected(_) => 1,
        }
    }
}

impl fmt::Display for Sent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "frame {}", hex_encode(&self.frame))?;
        if let Some(height) = self.height {
            writeln!(f, "height {height}")?;
        }
        match &self.outcome {
            abi::Outcome::Applied { output } if output.is_empty() => writeln!(f, "applied"),
            abi::Outcome::Applied { output } => {
                writeln!(f, "applied")?;
                writeln!(f, "output {}", hex_encode(output))
            }
            abi::Outcome::Rejected(refusal) => {
                writeln!(f, "refused {}: {}", refusal.reason, refusal.sentence)
            }
        }
    }
}

pub(crate) fn cli(args: &[String], install: impl FnOnce()) -> i32 {
    let ask = match Ask::parse(args) {
        Ok(ask) => ask,
        Err(wrong) => {
            eprintln!("ducktape-app send: {wrong}");
            eprintln!("{USAGE}");
            return 2;
        }
    };
    install();
    match send(&ask) {
        Ok(sent) => {
            print!("{sent}");
            sent.exit_code()
        }
        Err(failure) => {
            eprintln!("ducktape-app send: {failure}");
            if failure.names_the_bound() {
                eprint!("{}", BoundList(bound(&super::networks())));
            }
            failure.exit_code()
        }
    }
}

struct BoundList(Vec<Bound>);

impl fmt::Display for BoundList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return writeln!(
                f,
                "no network is bound on this device: connect to one in the app first"
            );
        }
        writeln!(
            f,
            "bound networks (a bare name reaches the node the app last used for it):"
        )?;
        for chain in &self.0 {
            writeln!(f, "  {}  {}", chain.full(), chain.url)?;
        }
        Ok(())
    }
}

pub(crate) fn send(ask: &Ask) -> Result<Sent, Failure> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(Failure::Runtime)?;
    let target = target(&bound(&super::networks()), &ask.network)
        .ok_or_else(|| Failure::Unbound(ask.network.clone()))?;
    let client = super::rpc_client(target.url.clone());
    let status = runtime.block_on(reach(&client, &target))?;
    let network = status.network.clone();
    let keyring = runtime
        .block_on(ducktape_host::backend::keyring_of(
            network,
            status.time,
            status.genesis,
        ))
        .map_err(|said| Failure::Keyring(printed(said)))?;
    let reader = ducktape_host::contract::os().reader();
    let kept = super::device_key::open_all(&keyring, &super::device_key::Prompt::standing())
        .map_err(|said| Failure::Key(printed(said)))?;
    let moved = runtime
        .block_on(ducktape_host::backend::upgrade::moved_key(
            &client,
            &status.network,
            kept.moved.clone(),
            &*reader,
        ))
        .map_err(|missed| Failure::Key(printed(missed.into())))?;
    let key = match moved {
        Some(key) => key,
        None => open_key(kept, &keyring, &target.url, &status)?,
    };
    runtime.block_on(submit(&client, &status, key, &ask.program, &ask.call))
}

async fn reach(client: &RpcClient, target: &Target) -> Result<Status, Failure> {
    let url = target.url.clone();
    let status = match client.status().await {
        Ok(status) => status,
        Err(error) => return Err(Failure::Unreached { url, error }),
    };
    if !runs(&target.network, target.founded, &status) {
        let runs = chain_name(&status.network, status.time);
        return Err(Failure::Elsewhere { url, runs });
    }
    Ok(status)
}

fn open_key(
    kept: NetworkKeys,
    keyring: &str,
    url: &str,
    status: &Status,
) -> Result<Arc<dyn noded_client::Signer>, Failure> {
    if let Some(classical) = kept.classical {
        return Ok(classical);
    }
    if kept.password_locked {
        return unlock(keyring);
    }
    kept.moved.ok_or_else(|| Failure::NoKey {
        url: url.to_owned(),
        chain: format!("{}+{}", status.network, status.time),
    })
}

fn printed(said: ducktape_host::locale::Phrase) -> String {
    said.of(ducktape_host::locale::Tongue::English).to_string()
}

fn unlock(keyring: &str) -> Result<Arc<dyn noded_client::Signer>, Failure> {
    let password = zeroize::Zeroizing::new(
        rpassword::prompt_password("This device's key is locked with a password. Password: ")
            .map_err(Failure::Password)?,
    );
    super::open_password_locked(keyring, &password).map_err(|said| Failure::Key(printed(said)))
}

async fn encoded(
    client: &RpcClient,
    status: &Status,
    signer: &dyn noded_client::Signer,
    program: &str,
    op: &Value,
) -> Result<Vec<u8>, Unconverted> {
    let code = convert::code_of(client, &status.network, signer, program).await?;
    let interface = convert::interface_of(program, &code)?;
    convert::op_bytes(program, &interface, op)
}

pub(crate) async fn submit(
    client: &RpcClient,
    status: &Status,
    key: Arc<dyn noded_client::Signer>,
    program: &str,
    call: &Call,
) -> Result<Sent, Failure> {
    let chain = ducktape_host::runtime::chain_named(&status.network, &status.genesis);
    let seat = super::KeySeats::default().of(&chain, &status.network);
    seat.seat_key(key.clone()).await;
    let payload = match call {
        Call::Bytes(bytes) => bytes.clone(),
        Call::Json(op) => encoded(client, status, &*key, program, op)
            .await
            .map_err(Failure::Unconverted)?,
    };
    let landing =
        ducktape_host::runtime::send_landed(client.clone(), seat, program.to_owned(), payload)
            .await
            .map_err(Failure::Unsent)?;
    match landing {
        Landing::Landed {
            frame,
            height,
            outcome,
        } => Ok(Sent {
            frame,
            height: Some(height),
            outcome,
        }),
        Landing::Refused { frame, refusal, .. } => Ok(Sent {
            frame,
            height: None,
            outcome: abi::Outcome::Rejected(abi::Refusal::new(
                refusal.code.as_str(),
                refusal.message.as_str(),
            )),
        }),
        Landing::InDoubt { frame, until } => Err(Failure::InDoubt { frame, until }),
    }
}

#[cfg(test)]
pub(crate) mod tests;
