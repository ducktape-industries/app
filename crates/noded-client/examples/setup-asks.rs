//! Prints every setup ask this app sends, one `<name> <hex>` line apiece, for ops/setup-wire-check.sh to decode as its channel's node does.
use abi::founding::{Details, LEVEL, ModelAccount, Reply};
use noded_client::hex::hex_encode;
use noded_client::wire::{Join, SetupAsk, Signed, Watching};

fn named(ask: &SetupAsk) -> &'static str {
    match ask {
        SetupAsk::Begin(_) => "Begin",
        SetupAsk::AddModel(_) => "AddModel",
        SetupAsk::OpenDesk => "OpenDesk",
        SetupAsk::Join(_) => "Join",
        SetupAsk::Catalog => "Catalog",
        SetupAsk::Onboarding(_) => "Onboarding",
        SetupAsk::Shapes(_) => "Shapes",
        SetupAsk::Watch(_) => "Watch",
        SetupAsk::WatchAt { .. } => "WatchAt",
        SetupAsk::Answer(Reply::Text(_)) => "Answer text",
        SetupAsk::Answer(Reply::Chosen(_)) => "Answer chosen",
        SetupAsk::Answer(Reply::ModelAccount(_)) => "Answer model account",
        SetupAsk::Keyed(_) => "Keyed",
        SetupAsk::Signed(_) => "Signed",
        SetupAsk::Restart => "Restart",
    }
}

fn main() {
    let join = Join {
        node: "http://127.0.0.1:8545".to_owned(),
        owner: 1,
    };
    let account = ModelAccount {
        provider: "anthropic".to_owned(),
        name: "home".to_owned(),
        base: "https://api.anthropic.com".to_owned(),
        kind: "grant".to_owned(),
        sealed: vec![3; 40],
    };
    let asks = [
        SetupAsk::Join(join),
        SetupAsk::Watch(Watching {
            founding: 7,
            seen: 2,
        }),
        SetupAsk::WatchAt {
            level: LEVEL,
            watching: Watching {
                founding: 7,
                seen: 2,
            },
        },
        SetupAsk::Begin(Details {
            level: LEVEL,
            network: "pond".into(),
            name: "Ada".into(),
            model: "chosen".into(),
            account: account.clone(),
            others: Vec::new(),
        }),
        SetupAsk::AddModel(account.clone()),
        SetupAsk::OpenDesk,
        SetupAsk::Answer(Reply::Text("pond".to_owned())),
        SetupAsk::Answer(Reply::Chosen(vec!["chat".to_owned()])),
        SetupAsk::Answer(Reply::ModelAccount(account)),
        SetupAsk::Keyed(vec![1; 32]),
        SetupAsk::Signed(Signed {
            body: vec![2; 64],
            proof: vec![4; 64],
        }),
        SetupAsk::Restart,
    ];
    for ask in &asks {
        println!("{} {}", named(ask), hex_encode(&abi::encode(ask)));
    }
}
