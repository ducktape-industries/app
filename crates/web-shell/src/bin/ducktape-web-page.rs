//! Prints one written file of the page, named by its path in it (`ducktape_web_shell::document::packed`), as
//! `ops/web/build.sh` packs it.

fn main() {
    let path = std::env::args().nth(1).unwrap_or_default();
    match ducktape_web_shell::document::packed(&path) {
        Some(file) => print!("{file}"),
        None => {
            eprintln!("the page holds no written file at {path:?}");
            std::process::exit(2);
        }
    }
}
