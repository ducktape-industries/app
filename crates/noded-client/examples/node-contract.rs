//! Prints the node contract this build speaks, for ops/release-linux.sh to write in a release's plan.json.
fn main() {
    println!("{}", noded_client::wire::NODE_CONTRACT);
}
