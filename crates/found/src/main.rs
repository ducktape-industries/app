//! ducktape-found: the founding a node runs, answered from a terminal or by an agent through the
//! library the app answers it with, from its first question to the team's greeting.

use ducktape_locale::{Phrase, Tongue};
use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ducktape_founding::{self as founding, Consent, FOUNDED_ALREADY, Heard, Said};
use node_seal::channel::Asking;
use noded_client::Client;
use noded_client::wire::setup::{InputKind, Progress};
use noded_client::wire::{Setup, Watching};

use ducktape_found::consent::{self, Kept};
use ducktape_found::decide::{self, Answer, At, Given, Shown, Step};

const WAITS_ON_AN_ANSWER: u8 = 3;
const ANOTHER_WAY: &str =
    "Or choose another way, by its id where --choose takes it, or by none to see them again:";

const WORDS_COME: &str = "The founder key's 24 recovery words print once, on stderr, when it is made: they are for the founder's eyes only.";
const ENGLISH: &[String] = &[];
const CLOSE_TAB: &str = "<!doctype html><meta charset=\"utf-8\"><title>ducktape</title><p>Back in ducktape. You can close this tab.</p>";

/// The founding procedure a node runs, answered as the app answers it.
#[derive(clap::Parser)]
#[command(
    name = "ducktape-found",
    about = "Found a network from the node `ducktape run` set up: answer each step of its founding, \
             as the app does, in a terminal or one answer per run"
)]
struct Args {
    #[arg(long, help = "the node's address, as `ducktape run` printed it")]
    node: String,
    #[arg(
        long,
        help = "the workspace whose wallet keeps the founder's key [default: $DUCKTAPE_HOME]"
    )]
    workspace: Option<PathBuf>,
    #[arg(
        long,
        help = "a file holding the node's setup code, such as its workspace's setup-code \
                [default: $DUCKTAPE_SETUP_CODE]"
    )]
    code_file: Option<PathBuf>,
    #[arg(long, help = "the state an answer is for, as the question printed it")]
    at: Option<String>,
    #[arg(long, help = "the text a question asks for")]
    answer: Option<String>,
    #[arg(
        long,
        conflicts_with = "answer",
        help = "the environment variable holding the text a question asks for, such as an API key"
    )]
    answer_env: Option<String>,
    #[arg(
        long,
        value_delimiter = ',',
        help = "the ids a question offers, comma-separated"
    )]
    choose: Vec<String>,
    #[arg(
        long,
        help = "the network's name, and the founder's consent to make its key for it"
    )]
    found: Option<String>,
    #[arg(long, help = "the founder's account name")]
    user: Option<String>,
    #[arg(
        long,
        requires = "at",
        conflicts_with = "restart",
        help = "open the desk without waiting for the greeting"
    )]
    open_desk: bool,
    #[arg(long, help = "run a stopped founding again from where it stopped")]
    restart: bool,
}

/// How a run ends: the founding done, waiting on an answer, or stopped, saying why.
enum Ended {
    Done,
    WaitsOnAnAnswer,
    Stopped(String),
}

/// What a run founds through: the node, its setup code, the workspace keeping the founder's key.
struct Run {
    client: Client,
    asking: Asking,
    workspace: PathBuf,
    node: String,
    again: String,
    terminal: bool,
}

/// What finished a terminal page first: the browser coming back, or the person's typed line.
enum Pasted {
    CameBack(std::io::Result<String>),
    Typed(Result<Result<String, String>, rt::task::Lost>),
}

/// What a step came to: the node's next state, an answer or consent to go on with, or the end.
enum Then {
    Named { network: String, user: String },
    Opening,
    Heard(Heard),
    Answered(At, Answer),
    Consented(String),
    Restarting,
    StartingOver,
    Ended(Ended),
}

fn main() -> ExitCode {
    let args = <Args as clap::Parser>::parse();
    let ended = rt::task::handle().block_on(found(args));
    match ended {
        Ok(Ended::Done) => ExitCode::SUCCESS,
        Ok(Ended::WaitsOnAnAnswer) => ExitCode::from(WAITS_ON_AN_ANSWER),
        Ok(Ended::Stopped(why)) | Err(why) => {
            eprintln!("ducktape-found: {why}");
            ExitCode::FAILURE
        }
    }
}

async fn found(args: Args) -> Result<Ended, String> {
    let terminal = std::io::stdin().is_terminal();
    let workspace = match &args.workspace {
        Some(dir) => dir.clone(),
        None => ducktape_home::root()?,
    };
    let asking =
        founding::asking(&setup_code(args.code_file.as_deref(), terminal)?).map_err(english)?;
    let mut given = given(&args)?;
    let run = Run {
        client: Client::new(args.node.clone()),
        asking,
        workspace,
        node: args.node.clone(),
        again: again(&args),
        terminal,
    };
    let mut password = None;
    let mut printed = Vec::new();
    let mut shown: Option<Watching> = None;
    let first = Watching {
        founding: 0,
        seen: 0,
    };
    let mut heard = founding::watch(&run.client, &run.asking, ENGLISH, first)
        .await
        .map_err(english)?;
    loop {
        let setup = match heard {
            Heard::Over => return run.founded().await,
            Heard::State(setup) => setup,
        };
        if founding::moved(shown, &setup) {
            print_progress(&setup, &mut printed);
        }
        let at = At {
            founding: setup.founding,
            seen: setup.seen,
        };
        let standing = setup.standing();
        shown = Some(standing);
        let kept = consent::kept(&run.workspace)?;
        let held: Vec<Consent> = kept.iter().map(Kept::consent).collect();
        let then = match decide::step(&setup.waiting, at, &held, &given) {
            Step::Watch => Then::Heard(
                founding::watch(&run.client, &run.asking, ENGLISH, standing)
                    .await
                    .map_err(english)?,
            ),
            Step::Reply(reply) => Then::Heard(run.tell(standing, Said::Reply(reply)).await?),
            Step::OpenDesk => Then::Opening,
            Step::Name(named) => Then::Heard(run.tell(standing, Said::Name(named)).await?),
            Step::Key { network, founded } => {
                let password = opened(&mut password, run.terminal)?;
                let kept = consent::made(&run.workspace, network, founded, password, show_words)?;
                let key = consent::signer(&run.workspace, &kept, password)?;
                Then::Heard(run.tell(standing, founding::keyed(key.as_ref())).await?)
            }
            Step::Sign { body, consent } => {
                let password = opened(&mut password, run.terminal)?;
                let signing = kept.iter().find(|kept| kept.consent() == *consent);
                let signing = signing.ok_or("the founder key's record went away")?;
                let key = consent::signer(&run.workspace, signing, password)?;
                let said = founding::signed(key.as_ref(), body)
                    .await
                    .map_err(english)?;
                Then::Heard(run.tell(standing, said).await?)
            }
            Step::Restart => Then::Restarting,
            Step::Show(waits) => match run.terminal {
                true => asked(&waits, at).await?,
                false => {
                    run.print_waiting(&waits, at);
                    Then::Ended(Ended::WaitsOnAnAnswer)
                }
            },
            Step::Done => Then::Ended(run.founded().await?),
            Step::Stop(why) => Then::Ended(Ended::Stopped(why)),
        };
        heard = match then {
            Then::Named { network, user } => {
                given.found = Some(network);
                given.user = Some(user);
                Heard::State(setup)
            }
            Then::Opening => {
                given.open_desk = None;
                run.tell(standing, Said::OpenDesk).await?
            }
            Then::Heard(heard) => heard,
            Then::Answered(at, answer) => {
                given.answer = Some((at, answer));
                Heard::State(setup)
            }
            Then::Consented(network) => {
                given.found = Some(network);
                Heard::State(setup)
            }
            Then::StartingOver => {
                given = Given::default();
                run.tell(standing, Said::Restart).await?
            }
            Then::Restarting => {
                given.restart = false;
                run.tell(standing, Said::Restart).await?
            }
            Then::Ended(ended) => return Ok(ended),
        };
    }
}

impl Run {
    async fn tell(&self, at: Watching, said: Said) -> Result<Heard, String> {
        founding::tell(&self.client, &self.asking, ENGLISH, at, said)
            .await
            .map_err(english)
    }

    async fn founded(&self) -> Result<Ended, String> {
        let status = self.client.status().await;
        let status = status.map_err(|error| error.to_string())?;
        let kept = consent::kept(&self.workspace)?;
        match consent::founder(&kept, &status.network, status.time) {
            Some(kept) => {
                println!("{}", consent::closing(&self.workspace, kept, &self.node));
                Ok(Ended::Done)
            }
            None => Ok(Ended::Stopped(english(FOUNDED_ALREADY.into()))),
        }
    }

    fn print_waiting(&self, waits: &Shown<'_>, at: At) {
        let again = &self.again;
        match waits {
            Shown::Details(refused) => {
                if let Some(why) = refused {
                    println!("{}", english(why.said()));
                }
                println!(
                    "Name the network and yourself, with DUCKTAPE_PASSWORD set to the founder's wallet's password:\n  {again} --found <network> --user <your-name>"
                );
                println!("{WORDS_COME}");
            }
            Shown::Stopped(why) => {
                println!(
                    "The founding stopped: {why}\n  {again} --restart\n  {again} --at {at} --open-desk"
                );
            }
            Shown::Input(input) => {
                println!("The founding asks: {}", input.title);
                if !input.caption.is_empty() {
                    println!("  {}", input.caption);
                }
                match &input.kind {
                    InputKind::Text { default } => {
                        if !default.is_empty() {
                            println!("  Default: {default}");
                        }
                        println!("Answer with:\n  {again} --at {at} --answer '<text>'");
                    }
                    InputKind::Choose { choices, many } => {
                        for choice in choices {
                            let mark = if choice.chosen { " (chosen)" } else { "" };
                            println!("  {}  {} {}{mark}", choice.id, choice.title, choice.caption);
                        }
                        let more = if *many { "[,<id>...]" } else { "" };
                        println!("Answer with:\n  {again} --at {at} --choose <id>{more}");
                    }
                    InputKind::Open { url, back } => {
                        println!("  Open: {url}");
                        if !back.is_empty() {
                            println!(
                                "  The page comes back to {back}; run this in a terminal on the browser's computer to catch it."
                            );
                        }
                        println!(
                            "Answer with the address the browser ended on, or the code the page shows:\n  {again} --at {at} --answer '<address or code>'"
                        );
                        println!("{ANOTHER_WAY}\n  {again} --at {at} --choose ''");
                    }
                    InputKind::Secret => {
                        println!(
                            "Answer with the environment variable holding it:\n  {again} --at {at} --answer-env <VARIABLE>"
                        );
                        println!("{ANOTHER_WAY}\n  {again} --at {at} --choose ''");
                    }
                    InputKind::ModelAccount { .. } => println!("{}", decide::OLDER_NODE),
                }
            }
            Shown::Key { network, .. } => {
                println!(
                    "The founding makes the founder's key for {network} next, kept in the wallet of {}.",
                    self.workspace.display()
                );
                println!(
                    "To found {network}, with DUCKTAPE_PASSWORD set to the wallet's password:\n  {again} --found '{network}'"
                );
                println!("{WORDS_COME}");
            }
            Shown::Failed(why) => {
                println!("The founding stopped: {why}");
                println!("To run it again from where it stopped:\n  {again} --restart");
            }
        }
    }
}

async fn asked(waits: &Shown<'_>, at: At) -> Result<Then, String> {
    match waits {
        Shown::Details(refused) => {
            if let Some(why) = refused {
                println!("{}", english(why.said()));
            }
            let network = prompt("Network name: ")?;
            let user = prompt("Your name: ")?;
            let yes = prompt(&format!(
                "Found {network} as {user}, with its founder's key kept in this machine's wallet? [y/N] "
            ))?;
            match yes.eq_ignore_ascii_case("y") {
                true => Ok(Then::Named { network, user }),
                false => Ok(Then::Ended(Ended::Stopped("Not founded.".to_owned()))),
            }
        }
        Shown::Stopped(why) => {
            println!("The founding stopped: {why}");
            match prompt("Try again, or open the desk without the greeting? [retry/open/leave] ")?
                .as_str()
            {
                "retry" => Ok(Then::Restarting),
                "open" => Ok(Then::Opening),
                _ => Ok(Then::Ended(Ended::Stopped((*why).to_owned()))),
            }
        }
        Shown::Input(input) => {
            println!("{}", input.title);
            if !input.caption.is_empty() {
                println!("  {}", input.caption);
            }
            let answer = match &input.kind {
                InputKind::Text { default } => {
                    let typed = prompt(&format!("[{default}] "))?;
                    let text = if typed.is_empty() {
                        default.clone()
                    } else {
                        typed
                    };
                    Answer::Text(text)
                }
                InputKind::Choose { choices, .. } => {
                    for (nth, choice) in choices.iter().enumerate() {
                        let mark = if choice.chosen { "*" } else { " " };
                        println!(" {mark}{}. {} {}", nth + 1, choice.title, choice.caption);
                    }
                    let typed = prompt("numbers, comma-separated (Enter keeps the starred): ")?;
                    let chosen = match typed.is_empty() {
                        true => choices
                            .iter()
                            .filter(|choice| choice.chosen)
                            .map(|choice| choice.id.clone())
                            .collect(),
                        false => numbered(&typed, choices)?,
                    };
                    Answer::Chosen(chosen)
                }
                InputKind::Open { url, back } => pasted(returned(url, back).await?),
                InputKind::Secret => pasted(
                    rpassword::prompt_password(
                        "answer (nothing and Enter, to choose another way): ",
                    )
                    .map_err(|error| error.to_string())?,
                ),
                InputKind::ModelAccount { .. } => return Err(decide::OLDER_NODE.to_owned()),
            };
            Ok(Then::Answered(at, answer))
        }
        Shown::Key { network, .. } => {
            let typed = prompt(&format!(
                "Found {network}, with its founder's key kept in this machine's wallet? [y/N] "
            ))?;
            match typed.eq_ignore_ascii_case("y") {
                true => Ok(Then::Consented((*network).to_owned())),
                false => Ok(Then::Ended(Ended::Stopped("Not founded.".to_owned()))),
            }
        }
        Shown::Failed(why) => {
            println!("The founding stopped: {why}");
            let typed = prompt("Run it again from where it stopped? [y/N] ")?;
            match typed.eq_ignore_ascii_case("y") {
                true => Ok(Then::StartingOver),
                false => Ok(Then::Ended(Ended::Stopped((*why).to_owned()))),
            }
        }
    }
}

fn pasted(text: String) -> Answer {
    match text.trim().is_empty() {
        true => Answer::Chosen(Vec::new()),
        false => Answer::Text(text),
    }
}

fn numbered(
    typed: &str,
    choices: &[noded_client::wire::setup::Choice],
) -> Result<Vec<String>, String> {
    typed
        .split(',')
        .map(|number| {
            let picked = number.trim().parse::<usize>().ok();
            let choice = picked.and_then(|nth| choices.get(nth.wrapping_sub(1)));
            choice
                .map(|choice| choice.id.clone())
                .ok_or_else(|| format!("{} is not one of the numbers shown.", number.trim()))
        })
        .collect()
}

async fn returned(url: &str, back: &str) -> Result<String, String> {
    let loopback = rt::net::Loopback::parse(back);
    let bound = loopback.as_ref().map(rt::net::Loopback::bind);
    if let Some(Err(error)) = &bound {
        println!(
            "This computer did not let ducktape-found listen at {back} ({error}): paste instead."
        );
    }
    println!("Open this page: {url}");
    println!(
        "Then paste the address the browser ended on, or the code the page shows. Nothing and Enter chooses another way."
    );
    let typed = rt::task::blocking(read_line);
    let (Some(loopback), Some(Ok(listener))) = (loopback, bound) else {
        return joined(typed.await);
    };
    let back = loopback.returned(listener, CLOSE_TAB);
    tokio::pin!(back, typed);
    let first = tokio::select! {
        came = &mut back => Pasted::CameBack(came),
        entered = &mut typed => Pasted::Typed(entered),
    };
    match first {
        Pasted::CameBack(came) => {
            let address = came.map_err(|error| error.to_string())?;
            println!("The page came back. Press Enter to go on.");
            joined((&mut typed).await)?;
            Ok(address)
        }
        Pasted::Typed(entered) => joined(entered),
    }
}

fn print_progress(setup: &Setup, printed: &mut Vec<(String, String, Progress)>) {
    for (nth, step) in setup.progress.iter().enumerate() {
        let now = (step.title.clone(), step.caption.clone(), step.progress);
        if printed.get(nth) == Some(&now) {
            continue;
        }
        let mark = match step.progress {
            Progress::Waiting => continue,
            Progress::Running => "...",
            Progress::Done => "done",
            Progress::Failed => "failed",
        };
        println!("{mark:>6}  {}  {}", step.title, step.caption);
    }
    *printed = setup
        .progress
        .iter()
        .map(|step| (step.title.clone(), step.caption.clone(), step.progress))
        .collect();
}

fn english(why: Phrase) -> String {
    why.of(Tongue::English).to_string()
}

fn show_words(words: &str) -> Result<(), String> {
    writeln!(
        std::io::stderr(),
        "The founder key's 24 recovery words, shown this once:\n\n  {words}\n\n\
         Write them down and keep them private. Whoever has them has the account, and nothing else brings it back."
    )
    .map_err(|error| error.to_string())
}

fn given(args: &Args) -> Result<Given, String> {
    let at = args.at.as_deref().map(At::parse).transpose()?;
    let answer = match (at, answer_of(args)?) {
        (Some(at), Some(answer)) => Some((at, answer)),
        (None, Some(_)) => {
            return Err(
                "An answer names the state it answers with --at, as the question printed it."
                    .to_owned(),
            );
        }
        (_, None) => None,
    };
    Ok(Given {
        answer,
        found: args.found.clone(),
        user: args.user.clone(),
        restart: args.restart,
        open_desk: at.filter(|_| args.open_desk),
    })
}

fn answer_of(args: &Args) -> Result<Option<Answer>, String> {
    if let Some(text) = &args.answer {
        return Ok(Some(Answer::Text(text.clone())));
    }
    if let Some(variable) = &args.answer_env {
        let text =
            std::env::var(variable).map_err(|_| format!("The environment holds no {variable}."))?;
        return Ok(Some(Answer::Text(text)));
    }
    if !args.choose.is_empty() {
        let ids = args.choose.iter().filter(|id| !id.is_empty());
        return Ok(Some(Answer::Chosen(ids.cloned().collect())));
    }
    Ok(None)
}

fn again(args: &Args) -> String {
    let mut again = format!("ducktape-found --node {}", args.node);
    if let Some(workspace) = &args.workspace {
        again.push_str(&format!(" --workspace {}", workspace.display()));
    }
    if let Some(file) = &args.code_file {
        again.push_str(&format!(" --code-file {}", file.display()));
    }
    again
}

fn setup_code(file: Option<&Path>, terminal: bool) -> Result<String, String> {
    if let Some(file) = file {
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        return Ok(text.trim().to_owned());
    }
    if let Ok(code) = std::env::var("DUCKTAPE_SETUP_CODE") {
        return Ok(code);
    }
    match terminal {
        true => rpassword::prompt_password("setup code: ").map_err(|error| error.to_string()),
        false => {
            Err("Give the node's setup code in DUCKTAPE_SETUP_CODE or with --code-file.".to_owned())
        }
    }
}

fn opened(password: &mut Option<String>, terminal: bool) -> Result<&str, String> {
    if password.is_none() {
        *password = Some(wallet_password(terminal)?);
    }
    Ok(password.as_deref().unwrap_or_default())
}

fn wallet_password(terminal: bool) -> Result<String, String> {
    if let Ok(password) = std::env::var("DUCKTAPE_PASSWORD") {
        return Ok(password);
    }
    match terminal {
        true => rpassword::prompt_password("wallet password: ").map_err(|error| error.to_string()),
        false => Err("Set DUCKTAPE_PASSWORD to the wallet's password.".to_owned()),
    }
}

fn prompt(asked: &str) -> Result<String, String> {
    print!("{asked}");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    read_line()
}

fn read_line() -> Result<String, String> {
    let mut typed = String::new();
    let read = std::io::stdin()
        .read_line(&mut typed)
        .map_err(|error| error.to_string())?;
    match read {
        0 => Err("The input closed before an answer.".to_owned()),
        _ => Ok(typed.trim().to_owned()),
    }
}

fn joined(read: Result<Result<String, String>, rt::task::Lost>) -> Result<String, String> {
    read.map_err(|error| error.to_string())?
}
