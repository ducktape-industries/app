//! The guide: a person's own agent on this device, which opens Ducktape's windows, looks at what
//! they show and points at it while the person tries them. This is its conversation; the shell
//! performs its calls, and `backend::guide` asks its model through a sealed gateway.
use model_wire::{Block, Message, Reply, Request, Shown, Tool, UserBlock};
use serde_json::{Value, json};

pub const OPEN: &str = "open_window";
pub const LOOK: &str = "look";
pub const POINT: &str = "point";
pub const WAIT: &str = "wait_for";
pub const REPLIES: &str = "offer_replies";
pub const SHOW_ME_AROUND: &str = "Show me around";
pub const ON_MY_OWN: &str = "I'll look around myself";
const MAX_TOKENS: u32 = 16000;
const UNSEEN: &str = "The person has not let you see their windows: ask them to turn on the switch at the top of your window.";

/// One line of the guide's window, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// The guide's words.
    Said(String),
    /// The person's words.
    You(String),
    /// What the guide did, with its icon.
    Did(Done, String),
}

/// What the guide did, as its icon shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    /// A window opened.
    Opened,
    /// A window read.
    Looked,
    /// A thing ringed.
    Pointed,
    /// Waiting for the person in a window.
    Waiting,
    /// What a wait saw.
    Saw,
    /// The person let it see their windows.
    Seeing,
    /// The person took that back.
    Unseeing,
    /// A call or a turn that failed.
    Failed,
}

/// A call the shell performs.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// A view's window at a duck link.
    Open { link: String },
    /// What a view's window shows.
    Look { view: String },
    /// A ring, numbered, on one thing of a view's window.
    Point { view: String, id: String, mark: u64 },
    /// Until a view's window shows a thing whose name holds `name`.
    Wait { view: String, name: String },
}

impl Call {
    fn sees(&self) -> bool {
        !matches!(self, Call::Open { .. })
    }
}

/// Where the conversation stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// The person's turn.
    Listening,
    /// A model turn is asked.
    Asking,
    /// The shell performs its calls.
    Doing,
    /// The last turn failed, saying why.
    Failed(String),
}

/// What the person's words started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A turn is to be asked.
    Ask,
    /// Kept for the turn after the one asked.
    Kept,
    /// The calls under way are to end now.
    Interrupt,
}

/// What the shell does once a reply is taken in.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// Perform these calls.
    Perform(Vec<(String, Call)>),
    /// Ask the next turn: words or a refusal are due to the model.
    Ask,
    /// Wait for the person.
    Listen,
}

/// How a call ended: the line it adds and what the model is told.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub line: Option<(Done, String)>,
    pub told: Result<String, String>,
}

pub struct Guide {
    person: String,
    network: String,
    views: Vec<(String, String)>,
    lines: Vec<Line>,
    replies: Vec<String>,
    seeing: bool,
    stage: Stage,
    messages: Vec<Message>,
    calls: Vec<(String, Call)>,
    results: Vec<UserBlock>,
    heard: Vec<String>,
}

impl Guide {
    pub fn new(person: &str, network: &str, views: Vec<(String, String)>) -> Guide {
        let greeting = greeting(person, network);
        Guide {
            person: person.to_owned(),
            network: network.to_owned(),
            views,
            lines: vec![Line::Said(greeting)],
            replies: vec![SHOW_ME_AROUND.to_owned(), ON_MY_OWN.to_owned()],
            seeing: false,
            stage: Stage::Listening,
            messages: Vec::new(),
            calls: Vec::new(),
            results: Vec::new(),
            heard: Vec::new(),
        }
    }

    pub fn person(&self) -> &str {
        &self.person
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub fn replies(&self) -> &[String] {
        &self.replies
    }

    pub fn seeing(&self) -> bool {
        self.seeing
    }

    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    pub fn calls(&self) -> &[(String, Call)] {
        &self.calls
    }

    pub fn let_see(&mut self, seeing: bool) {
        if seeing == self.seeing {
            return;
        }
        self.seeing = seeing;
        let flipped = matches!(
            self.lines.last(),
            Some(Line::Did(Done::Seeing | Done::Unseeing, _))
        );
        if flipped {
            self.lines.pop();
        }
        self.lines.push(match seeing {
            true => Line::Did(Done::Seeing, "Can see your windows".to_owned()),
            false => Line::Did(Done::Unseeing, "Stopped seeing your windows".to_owned()),
        });
    }

    pub fn say(&mut self, words: &str) -> Heard {
        let words = words.trim().to_owned();
        self.lines.push(Line::You(words.clone()));
        self.replies.clear();
        self.heard.push(words);
        match self.stage {
            Stage::Asking => Heard::Kept,
            Stage::Doing => Heard::Interrupt,
            Stage::Listening | Stage::Failed(_) => {
                self.speak();
                Heard::Ask
            }
        }
    }

    pub fn retry(&mut self) -> bool {
        let failed = matches!(self.stage, Stage::Failed(_));
        if failed {
            self.stage = Stage::Asking;
        }
        failed
    }

    pub fn turn(&self, model: &str) -> Request {
        Request {
            model: model.to_owned(),
            max_tokens: MAX_TOKENS,
            system: vec![self.system()],
            tools: tools(),
            messages: self.messages.clone(),
            ..Request::default()
        }
    }

    pub fn answered(&mut self, reply: Reply) -> Then {
        self.messages.push(Message::Assistant {
            lane: reply.lane,
            blocks: reply.said.clone(),
        });
        let mut calls = Vec::new();
        for block in reply.said {
            match block {
                Block::Text { text, .. } => {
                    let text = text.trim();
                    if !text.is_empty() {
                        self.lines.push(Line::Said(text.to_owned()));
                    }
                }
                Block::ToolUse { id, name, input } => match self.called(&name, &input) {
                    Ok(Some(call)) => calls.push((id, call)),
                    Ok(None) => self.results.push(told(id, Ok("Shown.".to_owned()))),
                    Err(why) => self.results.push(told(id, Err(why))),
                },
                _ => {}
            }
        }
        self.calls = calls.clone();
        if calls.is_empty() {
            return self.listen();
        }
        self.stage = Stage::Doing;
        Then::Perform(calls)
    }

    pub fn done(&mut self, id: &str, outcome: Outcome) -> bool {
        let Some(at) = self.calls.iter().position(|(called, _)| called == id) else {
            return false;
        };
        self.calls.remove(at);
        if let Some((done, words)) = outcome.line {
            self.lines.push(Line::Did(done, words));
        }
        self.results.push(told(id.to_owned(), outcome.told));
        if !self.calls.is_empty() {
            return false;
        }
        self.speak();
        true
    }

    pub fn failed(&mut self, why: String) {
        self.stage = Stage::Failed(why);
    }

    pub fn note(&mut self, done: Done, words: String) {
        self.lines.push(Line::Did(done, words));
    }

    fn listen(&mut self) -> Then {
        let told_a_refusal = self
            .results
            .iter()
            .any(|told| matches!(told, UserBlock::Result { failed: true, .. }));
        let due = told_a_refusal || !self.heard.is_empty();
        if due {
            self.speak();
            return Then::Ask;
        }
        self.stage = Stage::Listening;
        Then::Listen
    }

    fn speak(&mut self) {
        let mut blocks = std::mem::take(&mut self.results);
        let words = std::mem::take(&mut self.heard);
        blocks.extend(words.into_iter().map(|text| UserBlock::Text { text }));
        match self.messages.last_mut() {
            Some(Message::User { blocks: last }) => last.extend(blocks),
            _ => self.messages.push(Message::User { blocks }),
        }
        self.stage = Stage::Asking;
    }

    fn called(&mut self, name: &str, input: &str) -> Result<Option<Call>, String> {
        let input: Value = serde_json::from_str(input).map_err(|error| error.to_string())?;
        let text = |field: &str| {
            let value = input.get(field).and_then(Value::as_str);
            value
                .map(str::to_owned)
                .ok_or_else(|| format!("{name} takes {field}, a string"))
        };
        let call = match name {
            OPEN => Call::Open {
                link: text("link")?,
            },
            LOOK => Call::Look {
                view: text("window")?,
            },
            POINT => Call::Point {
                view: text("window")?,
                id: text("id")?,
                mark: input.get("mark").and_then(Value::as_u64).unwrap_or(1),
            },
            WAIT => Call::Wait {
                view: text("window")?,
                name: text("name")?,
            },
            REPLIES => {
                let replies = input.get("replies").and_then(Value::as_array);
                let replies = replies.into_iter().flatten().filter_map(Value::as_str);
                self.replies = replies.map(str::to_owned).collect();
                return Ok(None);
            }
            other => return Err(format!("there is no tool {other}")),
        };
        let unseen = call.sees() && !self.seeing;
        if unseen {
            return Err(UNSEEN.to_owned());
        }
        Ok(Some(call))
    }

    fn system(&self) -> String {
        let views: Vec<String> = self
            .views
            .iter()
            .map(|(program, label)| format!("- {label}: duck://{program}"))
            .collect();
        format!(
            "You are {person}'s guide in Ducktape, the app they use on the network {network}. \
             You walk them through Ducktape's views live: open a view in a window of its own, look \
             at what its window shows, ring the part you talk about, and let them try it. You never \
             press or type for them. Keep each message to a sentence or two, and name a ringed \
             thing by its number, like ①. When they are to try something, say what, then wait_for \
             what it will show once they have. Offer short replies when a next step is clear. You \
             see a window only while they let you, with the switch at the top of your window. You \
             greeted them: \"{greeting}\"\n\nThe views on this network:\n{views}",
            person = self.person,
            network = self.network,
            greeting = greeting(&self.person, &self.network),
            views = views.join("\n"),
        )
    }
}

fn greeting(person: &str, network: &str) -> String {
    format!(
        "Hi {person}, welcome to {network}. I'm your guide: I can open Ducktape's windows and \
         point at things while you try them."
    )
}

fn told(call: String, told: Result<String, String>) -> UserBlock {
    let failed = told.is_err();
    let text = told.unwrap_or_else(|why| why);
    UserBlock::Result {
        call,
        failed,
        content: vec![Shown::Text { text }],
    }
}

fn tool(name: &str, description: &str, schema: Value) -> Tool {
    Tool {
        name: name.to_owned(),
        description: description.to_owned(),
        schema,
    }
}

fn tools() -> Vec<Tool> {
    let window = json!({"type": "string", "description": "the view in the window, like chat"});
    vec![
        tool(
            OPEN,
            "Open a Ducktape view in a window of its own at a duck link, duck://<view> or \
             duck://<view>/<route>. Its window is then named by its view.",
            json!({"type": "object", "properties": {"link": {"type": "string"}}, "required": ["link"]}),
        ),
        tool(
            LOOK,
            "Read what a view's window shows now: one line for each thing on it, its id, its \
             role, its name, then its value and states.",
            json!({"type": "object", "properties": {"window": window}, "required": ["window"]}),
        ),
        tool(
            POINT,
            "Ring one thing of a view's window, by the id look gave it, with the number the person \
             sees beside the ring. One ring shows at a time.",
            json!({"type": "object", "properties": {
                "window": window,
                "id": {"type": "string"},
                "mark": {"type": "integer", "description": "the ring's number, from 1"},
            }, "required": ["window", "id", "mark"]}),
        ),
        tool(
            WAIT,
            "Wait until a view's window shows a thing whose name holds name, like the words the \
             person was asked to send, and answer what it shows then. The person writing to you \
             ends the wait.",
            json!({"type": "object", "properties": {
                "window": window,
                "name": {"type": "string"},
            }, "required": ["window", "name"]}),
        ),
        tool(
            REPLIES,
            "Show short replies under your words that the person can pick instead of typing.",
            json!({"type": "object", "properties": {
                "replies": {"type": "array", "items": {"type": "string"}},
            }, "required": ["replies"]}),
        ),
    ]
}

#[cfg(test)]
mod tests;
