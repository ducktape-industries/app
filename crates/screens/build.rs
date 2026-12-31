//! An empty stand-in for the library that knows a keyboard's keys on Linux. gpui-kit always brings the
//! platform a window of the app stands on there, and with it that library's name for the linker. No
//! window is opened here, so nothing of either is left in the program: the stand-in lets it be built
//! where the library is not, as a release does for the other kind of processor.
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo names OUT_DIR"));
    let nothing = out.join("nothing.c");
    std::fs::write(&nothing, "").expect("OUT_DIR takes a file");
    let made = cc::Build::new()
        .get_compiler()
        .to_command()
        .args(["-shared", "-nostdlib", "-o"])
        .arg(out.join("libxkbcommon.so"))
        .arg(&nothing)
        .status()
        .expect("a C compiler runs");
    assert!(made.success(), "the C compiler ended with {made}");
    println!("cargo:rustc-link-search=native={}", out.display());
}
