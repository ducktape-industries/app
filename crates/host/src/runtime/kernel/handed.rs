//! Asks the shell hands the view of a pane it opened for them: each owed once to its asker, sent to
//! that pane's subscription whenever it hears, answered once, and cancelled when its asker lets go,
//! its pane goes or its view stops hearing.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) type Pane = (String, u64);

pub(super) fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

struct Hearer<Ask> {
    token: u64,
    asks: tokio::sync::mpsc::UnboundedSender<Ask>,
}

struct Owed<Body, Answer> {
    chain: String,
    body: Body,
    pane: Option<Pane>,
    answer: tokio::sync::oneshot::Sender<Answer>,
}

pub(super) struct Handed<Body, Ask, Answer> {
    hearers: BTreeMap<Pane, Hearer<Ask>>,
    owed: BTreeMap<u64, Owed<Body, Answer>>,
    handed: BTreeMap<Pane, BTreeSet<u64>>,
    asked: fn(u64, &Body) -> Ask,
    cancelled: fn() -> Answer,
}

impl<Body, Ask, Answer> Handed<Body, Ask, Answer> {
    pub(super) fn new(asked: fn(u64, &Body) -> Ask, cancelled: fn() -> Answer) -> Self {
        Self {
            hearers: BTreeMap::new(),
            owed: BTreeMap::new(),
            handed: BTreeMap::new(),
            asked,
            cancelled,
        }
    }

    pub(super) fn owe(
        &mut self,
        ask: u64,
        chain: &str,
        body: Body,
    ) -> tokio::sync::oneshot::Receiver<Answer> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        let owed = Owed {
            chain: chain.to_owned(),
            body,
            pane: None,
            answer,
        };
        self.owed.insert(ask, owed);
        answered
    }

    pub(super) fn let_go(&mut self, ask: u64) -> Option<tokio::sync::oneshot::Sender<Answer>> {
        let owed = self.owed.remove(&ask)?;
        if let Some(pane) = &owed.pane {
            let emptied = (self.handed.get_mut(pane)).is_some_and(|asks| {
                asks.remove(&ask);
                asks.is_empty()
            });
            if emptied {
                self.handed.remove(pane);
            }
        }
        Some(owed.answer)
    }

    pub(super) fn hand(&mut self, chain: &str, ask: u64, instance: u64) {
        let pane = (chain.to_owned(), instance);
        let Some(owed) = (self.owed.get_mut(&ask)).filter(|owed| owed.chain == chain) else {
            return;
        };
        let unhanded = owed.pane.is_none();
        if !unhanded {
            return;
        }
        owed.pane = Some(pane.clone());
        self.handed.entry(pane.clone()).or_default().insert(ask);
        if let Some(hearer) = self.hearers.get(&pane) {
            let _ = hearer.asks.send((self.asked)(ask, &owed.body));
        }
    }

    pub(super) fn end(&mut self, ask: u64) {
        if let Some(answer) = self.let_go(ask) {
            let _ = answer.send((self.cancelled)());
        }
    }

    pub(super) fn gone(&mut self, pane: &Pane) {
        self.hearers.remove(pane);
        self.cancel_handed(pane);
    }

    pub(super) fn cancel_handed(&mut self, pane: &Pane) {
        for ask in self.handed.remove(pane).unwrap_or_default() {
            if let Some(owed) = self.owed.remove(&ask) {
                let _ = owed.answer.send((self.cancelled)());
            }
        }
    }

    pub(super) fn settle(&mut self, pane: &Pane, ask: u64, answer: Answer) {
        let handed_here = (self.handed.get(pane)).is_some_and(|asks| asks.contains(&ask));
        if !handed_here {
            return;
        }
        if let Some(owed) = self.let_go(ask) {
            let _ = owed.send(answer);
        }
    }

    pub(super) fn hear(
        &mut self,
        pane: Pane,
        token: u64,
    ) -> tokio::sync::mpsc::UnboundedReceiver<Ask> {
        let (asks, asked) = tokio::sync::mpsc::unbounded_channel();
        for ask in self.handed.get(&pane).into_iter().flatten() {
            if let Some(owed) = self.owed.get(ask) {
                let _ = asks.send((self.asked)(*ask, &owed.body));
            }
        }
        self.hearers.insert(pane, Hearer { token, asks });
        asked
    }

    pub(super) fn unheard(&mut self, pane: &Pane, token: u64) {
        let ours = (self.hearers.get(pane)).is_some_and(|hearer| hearer.token == token);
        if ours {
            self.hearers.remove(pane);
            self.cancel_handed(pane);
        }
    }

    pub(super) fn hears(&self, pane: &Pane) -> bool {
        self.hearers.contains_key(pane)
    }

    #[cfg(test)]
    pub(super) fn holds(&self, pane: &Pane) -> bool {
        self.handed.contains_key(pane)
    }
}
