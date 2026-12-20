//! Prints the page's index.html: `www/index.html` with the design tokens and the page's words filled in, as
//! `ops/web/build.sh` packs it.

fn main() {
    print!(
        "{}",
        ducktape_web_shell::document::index(include_str!("../../www/index.html"))
    );
}
