//! Reads each setup ask the app sends, one `<name> <hex>` line apiece, as this core's node setup channel decodes it, and fails on any it does not read whole.
use std::process::ExitCode;

use node_client::wire::SetupAsk;

fn main() -> ExitCode {
    let path = std::env::args().nth(1).expect("the app's setup asks");
    let asks = std::fs::read_to_string(&path).expect("the app's setup asks");
    let mut unread = 0;
    for line in asks.lines().filter(|line| !line.trim().is_empty()) {
        let (name, hex) = line.rsplit_once(' ').expect("a name and its hex");
        let bytes = decoded(hex);
        let read = borsh::from_slice::<SetupAsk>(&bytes);
        let whole =
            (read.as_ref()).is_ok_and(|ask| borsh::to_vec(ask).is_ok_and(|again| again == bytes));
        match whole {
            true => println!("{name}: this node reads it"),
            false => {
                unread += 1;
                println!("{name}: this node does not read it: {read:?}");
            }
        }
    }
    match unread {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

fn decoded(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("hex"))
        .collect()
}
