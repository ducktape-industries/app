// The page's icons: gpui-kit-assets' catalog (its `links` metadata names the folder), one table of names and
// embedded files, as the desktop's binary embeds the same catalog.

use std::fmt::Write as _;

fn main() {
    sentences::build();
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo's OUT_DIR"));
    let mut table = String::from("pub(crate) const ICONS: &[(&str, &[u8])] = &[\n");
    if let Some(dir) = std::env::var_os("DEP_GPUI_KIT_DEFAULT_ICONS_ICONS_DIR") {
        let dir = std::path::PathBuf::from(dir);
        println!("cargo:rerun-if-changed={}", dir.display());
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .expect("gpui-kit's icon folder")
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.ends_with(".svg"))
            .collect();
        names.sort();
        for name in names {
            let path = dir.join(&name);
            let _ = writeln!(
                table,
                "    ({:?}, include_bytes!({:?})),",
                format!("icons/{name}"),
                path
            );
        }
    }
    table.push_str("];\n");
    std::fs::write(out.join("icons.rs"), table).expect("the icon table written");
}
