//! Prints every setup ask this app sends, one `<name> <hex>` line apiece, for ops/setup-wire-check.sh to decode as its channel's node does.
use noded_client::hex::hex_encode;
use noded_client::wire::{Found, Join, OnboardingAsk, SetupAsk};

fn named(ask: &SetupAsk) -> &'static str {
    match ask {
        SetupAsk::Facts => "Facts",
        SetupAsk::Found(_) => "Found",
        SetupAsk::Join(_) => "Join",
        SetupAsk::Catalog => "Catalog",
        SetupAsk::Onboarding(_) => "Onboarding",
    }
}

fn main() {
    let found = Found {
        network: "network".to_owned(),
        time: 1,
        founder: vec![1; 32],
        halo: "127.0.0.1:4101".to_owned(),
        picked: vec!["chat".to_owned()],
    };
    let join = Join {
        node: "http://127.0.0.1:8545".to_owned(),
        owner: 1,
    };
    let onboarding = OnboardingAsk {
        after: Some("onboarding.toml".to_owned()),
        limit: 1,
    };
    let asks = [
        SetupAsk::Facts,
        SetupAsk::Found(found),
        SetupAsk::Join(join),
        SetupAsk::Catalog,
        SetupAsk::Onboarding(onboarding),
    ];
    for ask in &asks {
        println!("{} {}", named(ask), hex_encode(&abi::encode(ask)));
    }
}
