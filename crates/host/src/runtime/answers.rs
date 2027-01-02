//! What in a listed program's view module answers the code of other programs on this device (`device.ask`,
//! `device.wait`): a [`View`] with no tree, run alone as its notifier is, from the first ask until its code or the
//! connection moves. The app reads no ask and no answer; it says who asks, and puts the card up (`device.confirm`).
use super::notifier::{Part, Running, until_stopped, wanted};
use super::view::Press;
use super::*;
use crate::backend::views::Program;
use crate::contract::{Entries, Preparation};
use roster::{Network, On, ProgramListing};
use std::collections::BTreeMap;
use tokio::sync::{mpsc, oneshot, watch};
use wire::methods::{self, DeviceAsked, Method as _};

pub(crate) const INSTANCE: u64 = notifier::INSTANCE - 1;

pub(super) const ANSWERS: &Part = &Part {
    entries: Entries::Answers,
    instance: INSTANCE,
    manifest: view_wire::manifest::ANSWERS_MANIFEST_SECTION,
    memory: crate::memory::Group::Answers,
    called: "answers",
};

type Answer = Result<Vec<u8>, wire::Error>;

/// Whose code asks: its program, the pane its view stands in if it has one, the press the ask came with, and the queue
/// a card of it waits in.
#[derive(Clone)]
struct Asker {
    program: &'static str,
    view: Option<u64>,
    press: Option<Press>,
    waiting: &'static consent::Queue,
}

struct Open {
    asker: Asker,
    body: Vec<u8>,
    is_told: bool,
    answer: oneshot::Sender<Answer>,
}

/// One program that is asked: its part's run, whom that run hears its asks by, and the asks nobody answered yet.
#[derive(Default)]
struct Answerer {
    run: Option<Running>,
    hears: Option<mpsc::UnboundedSender<DeviceAsked>>,
    open: BTreeMap<u64, Open>,
}

impl Answerer {
    fn tells(&mut self) {
        let Some(hears) = &self.hears else {
            return;
        };
        for (ask, open) in &mut self.open {
            if !open.is_told {
                let asked = DeviceAsked::Open {
                    ask: *ask,
                    from: open.asker.program.to_owned(),
                    body: open.body.clone(),
                };
                open.is_told = hears.send(asked).is_ok();
            }
        }
    }

    fn stops(&mut self) {
        self.run = None;
        self.hears = None;
        for open in self.open.values_mut() {
            open.is_told = false;
        }
    }

    fn refuses(self, why: &wire::Error) {
        for open in self.open.into_values() {
            let _ = open.answer.send(Err(why.clone()));
        }
    }

    fn starts(
        &mut self,
        program: &'static str,
        (code, bare): (abi::BlobId, bool),
        asked_of: &Connection,
    ) {
        let (run, stopped) = Running::started(code, asked_of.rev);
        self.run = Some(run);
        let runs = runs(program, code, bare, asked_of.clone(), stopped);
        #[cfg(any(test, feature = "test-support"))]
        let runs = notifier::with_this_threads_prefs(runs);
        if let Err(error) = rt::task::worker(&format!("answers {program}"), runs) {
            ANSWERS.refused(program, &error.to_string());
        }
    }
}

/// The programs of one network whose code is asked here.
#[derive(Default)]
pub(super) struct Answerers {
    by_program: Mutex<BTreeMap<&'static str, Answerer>>,
    asks: std::sync::atomic::AtomicU64,
}

impl Answerers {
    fn opens(
        &self,
        program: &'static str,
        asker: Asker,
        body: Vec<u8>,
        asked_of: &Connection,
    ) -> Asking {
        let ask = self.asks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (answer, answered) = oneshot::channel();
        let mut by_program = lock(&self.by_program);
        let answerer = by_program.entry(program).or_default();
        let open = Open {
            asker,
            body,
            is_told: false,
            answer,
        };
        answerer.open.insert(ask, open);
        answerer.tells();
        if answerer.run.is_none() {
            let unheard_for = match asked_of.on.roster().program_listing(program) {
                ProgramListing::Code(code, bare) => {
                    answerer.starts(program, (code, bare), asked_of);
                    None
                }
                ProgramListing::NotRead => None,
                ProgramListing::Unread(failure) => Some(unread(program, &failure)),
                ProgramListing::Absent => Some(unheard(program)),
            };
            if let Some(why) = unheard_for {
                let_go(&mut by_program, program, &why);
            }
        }
        drop(by_program);
        Asking {
            on: asked_of.on.clone(),
            program,
            ask,
            answered,
        }
    }

    fn closes(&self, program: &'static str, ask: u64) {
        let mut by_program = lock(&self.by_program);
        let Some(answerer) = by_program.get_mut(program) else {
            return;
        };
        let was_told = answerer.open.remove(&ask).is_some_and(|open| open.is_told);
        if let (true, Some(hears)) = (was_told, &answerer.hears) {
            let _ = hears.send(DeviceAsked::Closed { ask });
        }
    }

    fn hears(&self, program: &'static str, hears: mpsc::UnboundedSender<DeviceAsked>) {
        let mut by_program = lock(&self.by_program);
        let Some(answerer) = by_program.get_mut(program) else {
            return;
        };
        for (_, open) in answerer.open.extract_if(.., |_, open| open.is_told) {
            let _ = open.answer.send(Err(stopped_answering(program)));
        }
        answerer.hears = Some(hears);
        answerer.tells();
    }

    fn answers(&self, program: &'static str, ask: u64, answer: Answer) {
        let mut by_program = lock(&self.by_program);
        let open = (by_program.get_mut(program)).and_then(|answerer| answerer.open.remove(&ask));
        if let Some(open) = open {
            let _ = open.answer.send(answer);
        }
    }

    fn asker(&self, program: &'static str, ask: u64) -> Option<Asker> {
        let by_program = lock(&self.by_program);
        let open = by_program.get(program)?.open.get(&ask)?;
        Some(open.asker.clone())
    }

    fn ended(&self, program: &'static str, stopped: &watch::Receiver<bool>, why: &wire::Error) {
        let mut by_program = lock(&self.by_program);
        let was_stopped = *stopped.borrow();
        if !was_stopped {
            let_go(&mut by_program, program, why);
        }
    }

    pub(super) fn reconcile(&self, asked_of: &Connection, programs: &[Program]) {
        let wanted = wanted(programs);
        let mut by_program = lock(&self.by_program);
        let asked: Vec<_> = by_program.keys().copied().collect();
        for program in asked {
            let listed = wanted.get(program);
            let Some(answerer) = by_program.get_mut(program) else {
                continue;
            };
            let run = answerer.run.as_ref();
            if run.is_some_and(|run| run.goes_on(listed, asked_of.rev)) {
                continue;
            }
            answerer.stops();
            match listed {
                Some(code) if !answerer.open.is_empty() => {
                    answerer.starts(program, *code, asked_of)
                }
                _ => let_go(&mut by_program, program, &unheard(program)),
            }
        }
    }

    pub(super) fn unlisted(&self, failure: &Failure) {
        let mut by_program = lock(&self.by_program);
        for (program, answerer) in by_program.extract_if(.., |_, answerer| answerer.run.is_none()) {
            answerer.refuses(&unread(program, failure));
        }
    }

    pub(super) fn stop_all(&self) {
        let mut by_program = lock(&self.by_program);
        for answerer in by_program.values_mut() {
            answerer.stops();
        }
        by_program.retain(|_, answerer| !answerer.open.is_empty());
    }

    pub(super) fn leave(&self) {
        for answerer in std::mem::take(&mut *lock(&self.by_program)).into_values() {
            answerer.refuses(&wire::Error::new(
                refusal::NOT_CONNECTED,
                "not connected to a computer",
            ));
        }
    }

    #[cfg(test)]
    fn running(&self) -> Vec<&'static str> {
        let by_program = lock(&self.by_program);
        (by_program.iter())
            .filter(|(_, answerer)| answerer.run.is_some())
            .map(|(program, _)| *program)
            .collect()
    }
}

fn let_go(by_program: &mut BTreeMap<&'static str, Answerer>, program: &str, why: &wire::Error) {
    if let Some(answerer) = by_program.remove(program) {
        answerer.refuses(why);
    }
}

/// An ask on its way, whose drop closes it.
struct Asking {
    on: On,
    program: &'static str,
    ask: u64,
    answered: oneshot::Receiver<Answer>,
}

impl Asking {
    async fn answer(mut self) -> Answer {
        let answered = (&mut self.answered).await;
        let answer = answered.unwrap_or_else(|_| Err(stopped_answering(self.program)))?;
        Ok(methods::AskDevice::encode_reply(&answer))
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        if let Some(network) = self.on.get() {
            network.answerers.closes(self.program, self.ask);
        }
    }
}

fn unheard(program: &str) -> wire::Error {
    wire::Error::new(
        refusal::UNHEARD,
        format!("{program} has no code that answers another program on a device"),
    )
}

fn stopped_answering(program: &str) -> wire::Error {
    wire::Error::new(
        refusal::REQUEST_CLOSED,
        format!("{program} stopped before it answered: ask it again"),
    )
}

fn unread(program: &str, failure: &Failure) -> wire::Error {
    crate::backend::unreached(format!("the code of {program} did not read: {failure}"))
}

async fn runs(
    program: &'static str,
    code: abi::BlobId,
    bare: bool,
    asked_of: Connection,
    stopped: watch::Receiver<bool>,
) {
    let ended = until_stopped(stopped.clone(), run(program, &code, bare, &asked_of)).await;
    if let (Some(why), Some(network)) = (ended, asked_of.on.get()) {
        network.answerers.ended(program, &stopped, &why);
    }
}

async fn run(
    program: &'static str,
    code: &abi::BlobId,
    bare: bool,
    asked_of: &Connection,
) -> wire::Error {
    let part = match ANSWERS
        .load(program, code, bare, None, asked_of, Preparation::Needed)
        .await
    {
        Ok(Some(Ok(part))) => part,
        Ok(Some(Err(reason))) => {
            ANSWERS.refused(program, &reason);
            return stopped_answering(program);
        }
        Ok(None) => return unheard(program),
        Err(error) => return unread(program, &Failure::of(error)),
    };
    let held = asked_of.on.get();
    let held = held.map(|network| (network.props.subscribe(), network.key.subscribe()));
    if let Some((session, key)) = held {
        ANSWERS.drive(part, session, key, None).await;
    }
    stopped_answering(program)
}

pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
) -> bool {
    let Some(network) = view.connection.on.get() else {
        return false;
    };
    let answers = view.entries == Entries::Answers;
    match (capability, operation) {
        (Capability::Device, "ask") => ask(view, id, payload, &network),
        (Capability::Device, "wait") => wait(view, id, payload, &network),
        (Capability::Device, "asks") if answers => follow_asks(view, id, payload, &network),
        (Capability::Device, "answer") if answers => answered(view, id, payload, &network),
        (Capability::Device, "confirm") if answers => confirm(view, id, payload, &network),
        _ => return false,
    }
    true
}

fn ask(view: &mut View, id: u64, payload: &[u8], network: &Network) {
    if let Some(asking) = asks(view, id, payload, network) {
        kernel::spawn_reply(view, id, asking.answer());
    }
}

fn wait(view: &mut View, id: u64, payload: &[u8], network: &Network) {
    if let Some(asking) = asks(view, id, payload, network) {
        kernel::spawn_host_subscription(view, id, move |items| async move {
            items.end(asking.answer().await);
        });
    }
}

fn asks(view: &mut View, id: u64, payload: &[u8], network: &Network) -> Option<Asking> {
    let asked = match methods::AskDevice::decode_request(payload) {
        Ok(asked) => asked,
        Err(error) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, error);
            return None;
        }
    };
    if !kernel::is_connected(view, id) {
        return None;
    }
    let roles = network.roster.roles();
    let filled = roles.and_then(|roles| roles.bound(&asked.to).ok().cloned());
    let program = intern(&filled.unwrap_or_else(|| view.program_named(&asked.to)));
    let asker = Asker {
        program: view.program,
        view: notifier::is_a_panes(view.instance).then_some(view.instance),
        press: view.activation.clone().filter(Press::fresh),
        waiting: consent::waiting(),
    };
    let asking = (network.answerers).opens(program, asker, asked.body, &view.connection);
    Some(asking)
}

fn follow_asks(view: &mut View, id: u64, payload: &[u8], network: &Network) {
    if let Err(error) = methods::WatchDeviceAsks::decode_request(payload) {
        return view.refuse(id, refusal::MALFORMED_REQUEST, error);
    }
    let (hears, mut asked) = mpsc::unbounded_channel();
    network.answerers.hears(view.program, hears);
    kernel::spawn_host_subscription(view, id, move |mut items| async move {
        while let Some(asked) = asked.recv().await {
            let asked = methods::WatchDeviceAsks::encode_reply(&asked);
            if !items.send(Ok(asked)).await {
                return;
            }
        }
    });
}

fn answered(view: &mut View, id: u64, payload: &[u8], network: &Network) {
    match methods::AnswerDevice::decode_request(payload) {
        Ok(methods::DeviceAnswer { ask, answer }) => {
            network.answerers.answers(view.program, ask, answer);
            view.done(id);
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn confirm(view: &mut View, id: u64, payload: &[u8], network: &Network) {
    let methods::DeviceConfirm { ask, what } = match methods::ConfirmDevice::decode_request(payload)
    {
        Ok(confirm) => confirm,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let pressed = (network.answerers.asker(view.program, ask))
        .filter(|asker| asker.view.is_some() && asker.press.as_ref().is_some_and(Press::spend));
    let told = pressed.and_then(|asker| {
        let words = consent::opening(asker.program, view.program, &what);
        let told = consent::queue_device_in(asker.waiting, asker.program, asker.view?, words);
        consent::moved();
        Some(told)
    });
    kernel::spawn_reply(view, id, async move {
        let yes = match told {
            Some(mut told) => told.answer().await == Some(true),
            None => false,
        };
        Ok(methods::ConfirmDevice::encode_reply(&yes))
    });
}

#[cfg(test)]
mod tests;
