//! nginx's grammar from its own MIT crate, since the one arborium packs is GPL-3.0 and the app carries every module
//! it names. The crate exports no query, so `nginx.scm` is the one of its repository.
use arborium::advanced::{CompiledGrammar, GrammarConfig};

pub fn grammar() -> CompiledGrammar {
    CompiledGrammar::new(GrammarConfig {
        language: tree_sitter_nginx::LANGUAGE.into(),
        highlights_query: include_str!("nginx.scm"),
        injections_query: "",
        locals_query: "",
    })
    .expect("nginx.scm names the grammar's own nodes")
}
