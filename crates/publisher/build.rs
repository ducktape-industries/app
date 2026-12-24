//! Hands each name of `publisher.env` to the crate as `PUBLISHER_<NAME>`.

fn main() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../publisher.env");
    println!("cargo:rerun-if-changed={path}");
    let publisher = std::fs::read_to_string(path).expect("publisher.env cannot be read");
    for named in publisher.lines().filter(|line| !line.starts_with('#')) {
        println!("cargo:rustc-env=PUBLISHER_{named}");
    }
}
