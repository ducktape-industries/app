//! One tree-sitter grammar as an import-free wasm module the app runs to colour code: `GRAMMAR`
//! names its language at build, and `highlight` answers a text's captures with their names.
use arborium::{GrammarStore, Highlighter};
use std::cell::RefCell;
use std::sync::Arc;

mod c;
#[cfg(any(feature = "lang-nginx", feature = "lang-wgsl"))]
mod own;

const LANGUAGE: &str = env!("GRAMMAR");

thread_local! {
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::with_store(Arc::new(grammars())));
    static ANSWER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn grammars() -> GrammarStore {
    let store = GrammarStore::new();
    #[cfg(any(feature = "lang-nginx", feature = "lang-wgsl"))]
    store.insert(LANGUAGE, Arc::new(own::grammar()));
    store
}

/// What a network's module is entered by before its first text (`grammars/README.md`); the app's own are not.
#[unsafe(no_mangle)]
pub extern "C" fn init() {}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: u32) -> *mut u8 {
    let mut bytes = Vec::<u8>::with_capacity(len as usize);
    let at = bytes.as_mut_ptr();
    std::mem::forget(bytes);
    at
}

/// Answers `[names][spans]`: a count and each capture name (length, bytes), then a count and each
/// span (start, end, name index), every number a little-endian u32, packed as `ptr << 32 | len`.
///
/// # Safety
/// `ptr` is what `alloc(len)` answered, holding `len` bytes the caller wrote.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn highlight(ptr: *mut u8, len: u32) -> u64 {
    let bytes = unsafe { Vec::from_raw_parts(ptr, len as usize, len as usize) };
    let spans = match String::from_utf8(bytes) {
        Ok(text) => HIGHLIGHTER
            .with_borrow_mut(|highlighter| highlighter.highlight_spans(LANGUAGE, &text))
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let mut names: Vec<&str> = Vec::new();
    let mut body = Vec::with_capacity(spans.len() * 12);
    for span in &spans {
        let at = match names.iter().position(|name| *name == span.capture) {
            Some(at) => at,
            None => {
                names.push(&span.capture);
                names.len() - 1
            }
        };
        body.extend(span.start.to_le_bytes());
        body.extend(span.end.to_le_bytes());
        body.extend((at as u32).to_le_bytes());
    }
    ANSWER.with_borrow_mut(|answer| {
        answer.clear();
        answer.extend((names.len() as u32).to_le_bytes());
        for name in &names {
            answer.extend((name.len() as u32).to_le_bytes());
            answer.extend(name.as_bytes());
        }
        answer.extend((spans.len() as u32).to_le_bytes());
        answer.extend(body);
        ((answer.as_ptr() as u64) << 32) | answer.len() as u64
    })
}
