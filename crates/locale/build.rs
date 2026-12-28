//! The languages the app brings are the files of its own pack, English first; every other crate's pack holds the same
//! ones (`src/bare.rs`).
use std::path::Path;

const PACK: &str = "../../pack";

fn main() {
    println!("cargo::rerun-if-changed={PACK}");
    let files = std::fs::read_dir(PACK).expect("the app's own pack");
    let tag = |file: std::io::Result<std::fs::DirEntry>| {
        let path = file.expect("a file of the app's own pack").path();
        let tag = path.file_stem().and_then(|tag| tag.to_str());
        tag.expect("a language's tag").to_owned()
    };
    let mut brings: Vec<String> = files.map(tag).collect();
    brings.sort_by_key(|tag| (tag != "en", tag.clone()));
    let brings = format!(
        "/// The languages every pack of the app is written in, English first.\npub const BRINGS: [&str; {}] = {brings:?};\n",
        brings.len()
    );
    let out = std::env::var("OUT_DIR").expect("a build script has OUT_DIR");
    std::fs::write(Path::new(&out).join("brings.rs"), brings).expect("OUT_DIR takes a file");
}
