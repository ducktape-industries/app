//! The seat keeps what an embed hands its view and how to lay it out (`host.framing`
//! from level 74 and `host.framed` for older views). It carries asks, notices, answers and a stop
//! between the two seats.
use super::*;
use std::sync::atomic::AtomicU64;

fn next_ask() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

const UNHEARD: &str = "no view that embeds this one hears its asks";

impl View {
    pub(crate) fn sync_framed(&mut self, framed: &methods::Framing) {
        if self.framed == *framed {
            return;
        }
        self.framed = framed.clone();
        if !framed.hears {
            for (_, id) in std::mem::take(&mut self.frame_asks) {
                self.refuse(id, refusal::UNHEARD, UNHEARD);
            }
        }
        let given = methods::FrameGiven::encode_reply(&methods::Framed::from(&self.framed));
        self.publish(Topic::Framed, given);
        let framing = methods::FramingGiven::encode_reply(&self.framed);
        self.publish(Topic::Framing, framing);
    }

    pub(crate) fn frame_answered(&mut self, ask: u64, answer: Option<Vec<u8>>) {
        let Some(id) = self.frame_asks.remove(&ask) else {
            return;
        };
        match answer {
            Some(body) => self.reply(id, Ok(methods::FrameAsk::encode_reply(&body))),
            None => self.refuse(id, refusal::UNHEARD, UNHEARD),
        }
    }

    pub(crate) fn frame_asked(
        &mut self,
        handler: u32,
        ask: Option<u64>,
        kind: String,
        body: Vec<u8>,
    ) {
        if let Some(ask) = ask {
            self.heard_asks.insert(ask);
        }
        (self.pending).push(wire::Event::FrameAsked {
            handler,
            ask,
            kind,
            body,
        });
    }

    pub(crate) fn frame_stopped(&mut self, handler: u32, fault: String) {
        (self.pending).push(wire::Event::FrameStopped { handler, fault });
    }

    pub(crate) fn heard_frame_asks(&self) -> &std::collections::BTreeSet<u64> {
        &self.heard_asks
    }
}

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    if wire::decode_asked::<()>(payload).is_err() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "framed subscription takes no payload",
        );
        return;
    }
    let given = methods::FrameGiven::encode_reply(&methods::Framed::from(&view.framed));
    view.subscribe(Topic::Framed, id, Some(given));
}

pub(super) fn follow_framing(view: &mut View, id: u64, payload: &[u8]) {
    if wire::decode_asked::<()>(payload).is_err() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "framing subscription takes no payload",
        );
        return;
    }
    let framing = methods::FramingGiven::encode_reply(&view.framed);
    view.subscribe(Topic::Framing, id, Some(framing));
}

pub(super) fn ask(view: &mut View, id: u64, payload: &[u8]) {
    match methods::FrameAsk::decode_request(payload) {
        Ok(_) if !view.framed.hears => view.refuse(id, refusal::UNHEARD, UNHEARD),
        Ok(asking) => {
            let ask = next_ask();
            view.frame_asks.insert(ask, id);
            (view.intents).push(Intent::FrameAsk(Some(ask), asking.kind, asking.body));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

pub(super) fn tell(view: &mut View, id: u64, payload: &[u8]) {
    match methods::FrameTell::decode_request(payload) {
        Ok(_) if !view.framed.hears => view.refuse(id, refusal::UNHEARD, UNHEARD),
        Ok(told) => {
            (view.intents).push(Intent::FrameAsk(None, told.kind, told.body));
            view.reply(id, Ok(methods::FrameTell::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

pub(super) fn answered(view: &mut View, id: u64, payload: &[u8]) {
    match methods::FrameAnswer::decode_request(payload) {
        Ok(answer) => {
            if view.heard_asks.remove(&answer.ask) {
                (view.intents).push(Intent::FrameAnswer(answer.ask, answer.body));
            }
            view.reply(id, Ok(methods::FrameAnswer::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn streamed(view: &View, stream: u64) -> Vec<methods::Framed> {
        (view.pending.iter())
            .filter_map(|event| match event {
                wire::Event::Response {
                    id,
                    result: Ok(item),
                    ..
                } if *id == stream => methods::FrameGiven::decode_reply(item).ok(),
                _ => None,
            })
            .collect()
    }

    fn refused(view: &View, request: u64) -> Option<String> {
        view.pending.iter().find_map(|event| match event {
            wire::Event::Response {
                id,
                result: Err(refusal),
                ..
            } if *id == request => Some(refusal.code.to_string()),
            _ => None,
        })
    }

    fn replied(view: &View, request: u64) -> bool {
        (view.pending.iter()).any(|event| {
            matches!(event, wire::Event::Response { id, result: Ok(_), .. } if *id == request)
        })
    }

    fn heard(given: &[u8]) -> methods::Framing {
        methods::Framing {
            given: given.to_vec(),
            hears: true,
            layout: methods::FrameLayout::Fill,
        }
    }

    fn streamed_framing(view: &View, stream: u64) -> Vec<methods::Framing> {
        (view.pending.iter())
            .filter_map(|event| match event {
                wire::Event::Response {
                    id,
                    result: Ok(item),
                    ..
                } if *id == stream => methods::FramingGiven::decode_reply(item).ok(),
                _ => None,
            })
            .collect()
    }

    fn asking(kind: &str) -> Vec<u8> {
        methods::FrameAsk::encode_request(&methods::FrameAsking {
            kind: kind.into(),
            body: b"body".to_vec(),
        })
    }

    fn telling(kind: &str) -> Vec<u8> {
        methods::FrameTell::encode_request(&methods::FrameAsking {
            kind: kind.into(),
            body: b"body".to_vec(),
        })
    }

    fn answering(ask: u64) -> Vec<u8> {
        methods::FrameAnswer::encode_request(&methods::FrameAnswering {
            ask,
            body: b"answer".to_vec(),
        })
    }

    #[test]
    fn a_framed_view_reads_its_given_and_hears_each_change() {
        let mut view = crate::runtime::kernel::tests::view();
        follow(&mut view, 7, &[]);
        view.sync_framed(&heard(b"room"));
        view.sync_framed(&heard(b"room"));
        assert_eq!(
            streamed(&view, 7),
            [
                methods::Framed::default(),
                methods::Framed::from(&heard(b"room"))
            ]
        );
    }

    #[test]
    fn a_view_following_framing_hears_how_its_frame_is_laid_out_and_framed_keeps_its_shape() {
        let mut view = crate::runtime::kernel::tests::view();
        follow(&mut view, 7, &[]);
        follow_framing(&mut view, 8, &[]);
        let fits = methods::Framing {
            given: b"room".to_vec(),
            hears: true,
            layout: methods::FrameLayout::Fit,
        };
        view.sync_framed(&fits);
        let flows = methods::Framing {
            layout: methods::FrameLayout::Flow,
            ..fits.clone()
        };
        view.sync_framed(&flows);
        assert_eq!(
            streamed_framing(&view, 8),
            [methods::Framing::default(), fits, flows]
        );
        let as_before = |flows| methods::Framed {
            given: b"room".to_vec(),
            hears: true,
            flows,
        };
        assert_eq!(
            streamed(&view, 7),
            [
                methods::Framed::default(),
                as_before(false),
                as_before(true)
            ],
            "a view built before host.framing reads a fitting frame as one that fills"
        );
    }

    #[test]
    fn an_ask_or_a_notice_no_embedder_hears_is_refused_unheard() {
        let mut view = crate::runtime::kernel::tests::view();
        ask(&mut view, 9, &asking("thread"));
        tell(&mut view, 10, &telling("shown"));
        assert_eq!(refused(&view, 9).as_deref(), Some(refusal::UNHEARD));
        assert_eq!(refused(&view, 10).as_deref(), Some(refusal::UNHEARD));
        assert!(view.intents.is_empty());
    }

    #[test]
    fn a_heard_ask_leaves_as_an_intent_and_its_answer_replies_once() {
        let mut view = crate::runtime::kernel::tests::view();
        view.sync_framed(&heard(b""));
        ask(&mut view, 9, &asking("thread"));
        let [Intent::FrameAsk(Some(asked), kind, body)] = view.intents.as_slice() else {
            panic!("one numbered ask leaves: {:?}", view.intents);
        };
        assert_eq!((kind.as_str(), body.as_slice()), ("thread", &b"body"[..]));
        let asked = *asked;
        view.frame_answered(asked, Some(b"answer".to_vec()));
        view.frame_answered(asked, Some(b"again".to_vec()));
        let answers: Vec<Vec<u8>> = (view.pending.iter())
            .filter_map(|event| match event {
                wire::Event::Response {
                    id: 9,
                    result: Ok(reply),
                    ..
                } => methods::FrameAsk::decode_reply(reply).ok(),
                _ => None,
            })
            .collect();
        assert_eq!(answers, [b"answer".to_vec()]);
    }

    #[test]
    fn a_heard_notice_leaves_unnumbered_and_holds_nothing_open() {
        let mut view = crate::runtime::kernel::tests::view();
        view.sync_framed(&heard(b""));
        tell(&mut view, 10, &telling("shown"));
        assert_eq!(
            view.intents,
            [Intent::FrameAsk(None, "shown".into(), b"body".to_vec())]
        );
        assert!(replied(&view, 10), "the host answers a notice at once");
        assert!(view.frame_asks.is_empty());
    }

    #[test]
    fn an_embedder_that_stops_hearing_refuses_the_open_asks() {
        let mut view = crate::runtime::kernel::tests::view();
        view.sync_framed(&heard(b""));
        ask(&mut view, 9, &asking("thread"));
        view.sync_framed(&methods::Framing::default());
        assert_eq!(refused(&view, 9).as_deref(), Some(refusal::UNHEARD));
    }

    #[test]
    fn only_an_ask_the_embedder_heard_is_answered() {
        let mut view = crate::runtime::kernel::tests::view();
        view.frame_asked(3, Some(4), "thread".into(), b"body".to_vec());
        answered(&mut view, 8, &answering(4));
        answered(&mut view, 9, &answering(4));
        answered(&mut view, 10, &answering(5));
        assert_eq!(view.intents, [Intent::FrameAnswer(4, b"answer".to_vec())]);
        assert!(replied(&view, 8) && replied(&view, 9) && replied(&view, 10));
        assert!(view.heard_frame_asks().is_empty());
    }

    #[test]
    fn an_asked_frame_reaches_the_embedder_as_its_event_and_a_notice_has_no_number() {
        let mut view = crate::runtime::kernel::tests::view();
        view.frame_asked(3, Some(11), "thread".into(), b"body".to_vec());
        view.frame_asked(3, None, "shown".into(), b"seen".to_vec());
        assert!(view.pending.contains(&wire::Event::FrameAsked {
            handler: 3,
            ask: Some(11),
            kind: "thread".into(),
            body: b"body".to_vec(),
        }));
        assert!(view.pending.contains(&wire::Event::FrameAsked {
            handler: 3,
            ask: None,
            kind: "shown".into(),
            body: b"seen".to_vec(),
        }));
        assert_eq!(
            view.heard_frame_asks().iter().copied().collect::<Vec<_>>(),
            [11]
        );
    }
}
