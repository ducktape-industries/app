//! A view's code texts (`code.open`, `code.close`), each kept under the handle its rows name (`CodeLine`) until the view
//! closes it or goes, and the reader its tree colours them and its other code through (`crate::code`).
use super::View;
use super::wire::{
    self,
    methods::{self, Capability, refusal},
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The texts one view opened, by handle.
#[derive(Clone, Default)]
pub struct Sources(Arc<Mutex<Opened>>);

#[derive(Default)]
struct Opened {
    next: u32,
    texts: HashMap<u32, CodeText>,
}

/// One opened text: its language, the text, and where each of its lines starts.
#[derive(Clone)]
pub struct CodeText {
    pub language: Arc<str>,
    pub text: Arc<str>,
    pub lines: Arc<[usize]>,
}

impl Sources {
    fn opened(&self) -> MutexGuard<'_, Opened> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn open(&self, source: methods::CodeSource) -> u32 {
        let lines = std::iter::once(0)
            .chain(source.text.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        let text = CodeText {
            language: source.language.into(),
            text: source.text.into(),
            lines,
        };
        let mut opened = self.opened();
        let handle = opened.next;
        opened.next = handle.wrapping_add(1);
        opened.texts.insert(handle, text);
        handle
    }

    fn close(&self, handle: u32) {
        self.opened().texts.remove(&handle);
    }

    pub fn text(&self, handle: u32) -> Option<CodeText> {
        self.opened().texts.get(&handle).cloned()
    }
}

pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
) -> bool {
    match (capability, operation) {
        (Capability::Code, "open") => match wire::decode_asked::<methods::CodeSource>(payload) {
            Ok(source) => {
                let handle = view.code_texts.open(source);
                view.reply(id, Ok(wire::encode(&handle)));
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        (Capability::Code, "close") => match wire::decode_asked::<u32>(payload) {
            Ok(handle) => {
                view.code_texts.close(handle);
                view.done(id);
            }
            Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
        },
        _ => return false,
    }
    true
}

type Spans = futures::future::BoxFuture<'static, crate::code::Read>;

/// What a view's tree colours its code through: the texts the view opened, and a text's spans read on the network.
#[derive(Clone)]
pub struct CodeReader {
    sources: Sources,
    spans: Arc<dyn Fn(Arc<str>, Arc<str>) -> Spans + Send + Sync>,
}

impl CodeReader {
    pub fn on(network: &Arc<super::Network>, sources: Sources) -> Self {
        let on = super::roster::On::of(network);
        Self {
            sources,
            spans: Arc::new(move |language, text| {
                let on = on.clone();
                let read = super::pictures::answered(async move {
                    on.asked(|client| crate::code::spans(client, &language, &text))
                        .await
                        .map_err(|fetch| fetch.said())
                });
                Box::pin(async move { read.await.unwrap_or(crate::code::Read::Unread) })
            }),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn of(
        sources: Sources,
        spans: impl Fn(Arc<str>, Arc<str>) -> Spans + Send + Sync + 'static,
    ) -> Self {
        Self {
            sources,
            spans: Arc::new(spans),
        }
    }

    pub fn text(&self, handle: u32) -> Option<CodeText> {
        self.sources.text(handle)
    }

    pub fn spans(&self, language: Arc<str>, text: Arc<str>) -> Spans {
        (self.spans)(language, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grammar_no_node_answered_for_is_read_off_the_next_node_the_app_is_on() {
        use crate::runtime::roster::{asked, hanging_up};
        let network = super::super::Network::new();
        let seat = crate::backend::KeySeats::default().of("code#1", "code");
        let (gone, gone_asked) = hanging_up();
        rt::task::handle().block_on(async { network.take(&gone, &seat, false) });
        let reading =
            CodeReader::on(&network, Sources::default()).spans("rust".into(), "fn".into());
        asked(&gone_asked, "the node it is on");
        let (next, next_asked) = hanging_up();
        rt::task::handle().block_on(async { network.take(&next, &seat, false) });
        asked(&next_asked, "the node it moved to");
        drop(reading);
    }

    #[test]
    fn an_opened_text_is_kept_by_its_handle_until_it_closes() {
        let sources = Sources::default();
        let rust = sources.open(methods::CodeSource {
            text: "fn a() {}\nfn b() {}\n".into(),
            language: "rust".into(),
        });
        let toml = sources.open(methods::CodeSource {
            text: "a = 1".into(),
            language: "Cargo.toml".into(),
        });
        assert_ne!(rust, toml);
        let opened = sources.text(rust).expect("opened");
        assert_eq!(&*opened.language, "rust");
        assert_eq!(&*opened.lines, &[0, 10, 20]);
        sources.close(rust);
        assert!(sources.text(rust).is_none());
        assert_eq!(&*sources.text(toml).expect("still open").text, "a = 1");
    }
}
