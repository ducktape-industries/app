//! The languages whose grammar is not arborium's, each from a crate of its own with a highlight query: nginx's, since the
//! one arborium packs is GPL-3.0 and the app carries every module it names, from a crate that exports no query, so
//! `nginx.scm` is the one of its repository; and WGSL's, which arborium packs none of.
use arborium::advanced::{CompiledGrammar, GrammarConfig};
#[cfg(feature = "lang-nginx")]
use tree_sitter_nginx::LANGUAGE;
#[cfg(feature = "lang-wgsl")]
use tree_sitter_wesl::{HIGHLIGHTS_QUERY, LANGUAGE};

#[cfg(feature = "lang-nginx")]
const HIGHLIGHTS_QUERY: &str = include_str!("nginx.scm");

pub fn grammar() -> CompiledGrammar {
    CompiledGrammar::new(GrammarConfig {
        language: LANGUAGE.into(),
        highlights_query: HIGHLIGHTS_QUERY,
        injections_query: "",
        locals_query: "",
    })
    .expect("the query names the grammar's own nodes")
}
