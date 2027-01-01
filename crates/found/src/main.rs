//! ducktape-found: the founding a node runs, answered from a terminal or by an agent through the
//! library the app answers it with, from its first question to the network it opens.

use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ducktape_founding::{self as founding, Consent, FOUNDED_ALREADY, Heard, Said};
use ducktape_locale::{Phrase, Tongue, say};
use node_seal::channel::Asking;
use noded_client::Client;
use noded_client::wire::Watching;
use noded_client::wire::setup::InputKind;

use ducktape_found::consent::{self, Kept};
use ducktape_found::decide::{self, Answer, At, Given, Shown, Step};
use ducktape_found::told::Told;

ducktape_locale::sentences!();

const WAITS_ON_AN_ANSWER: u8 = 3;
const ANOTHER_WAY: &str =
    "Or choose another way, by its id where --choose takes it, or by none to see them again:";

const WORDS_COME: &str = "Your account’s 24 recovery words will print once on stderr. Keep them private. Anyone with them can use your account.";

/// The founding procedure a node runs, answered as the app answers it.
#[derive(clap::Parser)]
#[command(
    name = "ducktape-found",
    about = "Create a workspace on the computer running `ducktape run`. Answer the setup questions \
             in a terminal or one per run"
)]
struct Args {
    #[arg(long, help = "the computer address shown by `ducktape run`")]
    node: String,
    #[arg(
        long,
        help = "the local folder whose wallet keeps your account key [default: $DUCKTAPE_HOME]"
    )]
    workspace: Option<PathBuf>,
    #[arg(
        long,
        help = "a file holding the private setup code shown by `ducktape run` \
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
        help = "name the workspace and agree to create your account key on this computer"
    )]
    found: Option<String>,
    #[arg(long, help = "the name people will see for your account")]
    user: Option<String>,
    #[arg(
        long,
        requires = "at",
        conflicts_with = "restart",
        help = "open the workspace as it is if setup stopped"
    )]
    open_desk: bool,
    #[arg(long, help = "resume setup where it stopped")]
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
    terminal: Option<Tongue>,
    languages: Vec<String>,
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

fn terminal_language(terminal: bool, get: impl Fn(&str) -> Option<String>) -> Option<Tongue> {
    terminal.then(|| {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .filter_map(get)
            .find(|value| !value.is_empty())
            .unwrap_or_default();
        Tongue::brought(locale.split(['.', '@']).next().unwrap_or_default())
    })
}

async fn found(args: Args) -> Result<Ended, String> {
    let terminal = terminal_language(std::io::stdin().is_terminal(), |key| {
        std::env::var(key).ok()
    });
    let t = terminal.unwrap_or_default();
    let explain = |why: Phrase| why.said(t).to_string();
    let workspace = match &args.workspace {
        Some(dir) => dir.clone(),
        None => ducktape_home::root()?,
    };
    let asking =
        founding::asking(&setup_code(args.code_file.as_deref(), terminal)?).map_err(explain)?;
    let mut given = given(&args)?;
    let run = Run {
        client: Client::new(args.node.clone()),
        asking,
        workspace,
        node: args.node.clone(),
        again: again(&args),
        terminal,
        languages: terminal
            .into_iter()
            .map(|t| t.language().to_owned())
            .collect(),
    };
    let mut password = None;
    let mut told = Told::new(t);
    let mut shown: Option<Watching> = None;
    let first = Watching {
        founding: 0,
        seen: 0,
    };
    let mut heard = founding::watch(&run.client, &run.asking, &run.languages, first)
        .await
        .map_err(explain)?;
    loop {
        let setup = match heard {
            Heard::Over => return run.founded().await,
            Heard::State(setup) => setup,
        };
        if founding::moved(shown, &setup) {
            for line in told.lines(&setup.progress) {
                println!("{line}");
            }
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
                founding::watch(&run.client, &run.asking, &run.languages, standing)
                    .await
                    .map_err(explain)?,
            ),
            Step::Reply(reply) => Then::Heard(run.tell(standing, Said::Reply(reply)).await?),
            Step::OpenDesk => Then::Opening,
            Step::Name(named) => Then::Heard(run.tell(standing, Said::Name(named)).await?),
            Step::Key { network, founded } => {
                let password = opened(&mut password, run.terminal)?;
                let kept = consent::made(&run.workspace, network, founded, password, |words| {
                    show_words(words, t)
                })?;
                let key = consent::signer(&run.workspace, &kept, password)?;
                Then::Heard(run.tell(standing, founding::keyed(key.as_ref())).await?)
            }
            Step::Sign { body, consent } => {
                let password = opened(&mut password, run.terminal)?;
                let signing = kept.iter().find(|kept| kept.consent() == *consent);
                let signing = signing.ok_or_else(|| say!(t, lost_record).to_string())?;
                let key = consent::signer(&run.workspace, signing, password)?;
                let said = founding::signed(key.as_ref(), body)
                    .await
                    .map_err(explain)?;
                Then::Heard(run.tell(standing, said).await?)
            }
            Step::Restart => Then::Restarting,
            Step::Show(waits) => match run.terminal {
                Some(t) => asked(&waits, at, t).await?,
                None => {
                    run.print_waiting(&waits, at);
                    Then::Ended(Ended::WaitsOnAnAnswer)
                }
            },
            Step::Done => Then::Ended(run.founded().await?),
            Step::Stop(why) => Then::Ended(Ended::Stopped(explain(why))),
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
        founding::tell(&self.client, &self.asking, &self.languages, at, said)
            .await
            .map_err(|why| why.said(self.terminal.unwrap_or_default()).to_string())
    }

    async fn founded(&self) -> Result<Ended, String> {
        let status = self.client.status().await;
        let t = self.terminal.unwrap_or_default();
        let status = status.map_err(|error| error.said().said(t).to_string())?;
        let kept = consent::kept(&self.workspace)?;
        match consent::founder(&kept, &status.network, status.time) {
            Some(kept) => {
                println!("{}", consent::closing(&self.workspace, kept, &self.node, t));
                Ok(Ended::Done)
            }
            None => Ok(Ended::Stopped(FOUNDED_ALREADY.said(t).to_string())),
        }
    }

    fn print_waiting(&self, waits: &Shown<'_>, at: At) {
        let again = &self.again;
        match waits {
            Shown::Details(refused) => {
                if let Some(why) = refused {
                    println!("{}", why.said().english());
                }
                println!(
                    "Name your workspace and your account. Set DUCKTAPE_PASSWORD to your wallet password. This creates your account key on this computer:\n  {again} --found <workspace> --user <your-name>"
                );
                println!("{WORDS_COME}");
            }
            Shown::Stopped(why) => {
                println!(
                    "Setup stopped: {why}\n  {again} --restart\n  {again} --at {at} --open-desk"
                );
            }
            Shown::Input(input) => {
                println!("Setup asks: {}", input.title);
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
                    InputKind::ModelAccount { .. } => println!("{}", decide::OLDER_NODE.english()),
                }
            }
            Shown::Key { network, .. } => {
                println!(
                    "Next, create your account key for {network} and keep it in the wallet in {}.",
                    self.workspace.display()
                );
                println!(
                    "To continue setting up {network}, set DUCKTAPE_PASSWORD to your wallet password:\n  {again} --found '{network}'"
                );
                println!("{WORDS_COME}");
            }
            Shown::Failed(why) => {
                println!("Setup stopped: {why}");
                println!("To run it again from where it stopped:\n  {again} --restart");
            }
        }
    }
}

async fn asked(waits: &Shown<'_>, at: At, t: Tongue) -> Result<Then, String> {
    match waits {
        Shown::Details(refused) => {
            if let Some(why) = refused {
                println!("{}", why.said().said(t));
            }
            let network = prompt(&say!(t, workspace_name), t)?;
            let user = prompt(&say!(t, your_name), t)?;
            let yes = prompt(&say!(t, confirm_workspace, network, user), t)?;
            match yes.eq_ignore_ascii_case("y") {
                true => Ok(Then::Named { network, user }),
                false => Ok(Then::Ended(Ended::Stopped(say!(t, cancelled).to_string()))),
            }
        }
        Shown::Stopped(why) => {
            println!("{}", say!(t, stopped, why));
            match prompt(&say!(t, retry_or_open), t)?.as_str() {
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
                    let typed = prompt(&format!("[{default}]"), t)?;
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
                    let typed = prompt(&say!(t, choose_numbers), t)?;
                    let chosen = match typed.is_empty() {
                        true => choices
                            .iter()
                            .filter(|choice| choice.chosen)
                            .map(|choice| choice.id.clone())
                            .collect(),
                        false => numbered(&typed, choices, t)?,
                    };
                    Answer::Chosen(chosen)
                }
                InputKind::Open { url, back } => pasted(returned(url, back, t).await?),
                InputKind::Secret => pasted(
                    rpassword::prompt_password(format!("{} ", say!(t, enter_secret)))
                        .map_err(|error| error.to_string())?,
                ),
                InputKind::ModelAccount { .. } => {
                    return Err(decide::OLDER_NODE.said(t).to_string());
                }
            };
            Ok(Then::Answered(at, answer))
        }
        Shown::Key { network, .. } => {
            let typed = prompt(&say!(t, confirm_key, network), t)?;
            match typed.eq_ignore_ascii_case("y") {
                true => Ok(Then::Consented((*network).to_owned())),
                false => Ok(Then::Ended(Ended::Stopped(say!(t, cancelled).to_string()))),
            }
        }
        Shown::Failed(why) => {
            println!("{}", say!(t, stopped, why));
            let typed = prompt(&say!(t, run_again), t)?;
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
    t: Tongue,
) -> Result<Vec<String>, String> {
    typed
        .split(',')
        .map(|number| {
            let picked = number.trim().parse::<usize>().ok();
            let choice = picked.and_then(|nth| choices.get(nth.wrapping_sub(1)));
            choice
                .map(|choice| choice.id.clone())
                .ok_or_else(|| say!(t, other_number, number = number.trim()).to_string())
        })
        .collect()
}

async fn returned(url: &str, back: &str, t: Tongue) -> Result<String, String> {
    let loopback = rt::net::Loopback::parse(back);
    let bound = loopback.as_ref().map(rt::net::Loopback::bind);
    if let Some(Err(error)) = &bound {
        println!("{}", say!(t, cannot_listen, back, error));
    }
    println!("{}", say!(t, open_page, url));
    println!("{}", say!(t, paste_address));
    let typed = rt::task::blocking(move || read_line(t));
    let (Some(loopback), Some(Ok(listener))) = (loopback, bound) else {
        return joined(typed.await);
    };
    let close = say!(t, close_tab);
    let page =
        format!("<!doctype html><meta charset=\"utf-8\"><title>Ducktape</title><p>{close}</p>");
    let back = loopback.returned(listener, &page);
    tokio::pin!(back, typed);
    let first = tokio::select! {
        came = &mut back => Pasted::CameBack(came),
        entered = &mut typed => Pasted::Typed(entered),
    };
    match first {
        Pasted::CameBack(came) => {
            let address = came.map_err(|error| error.to_string())?;
            println!("{}", say!(t, came_back));
            joined((&mut typed).await)?;
            Ok(address)
        }
        Pasted::Typed(entered) => joined(entered),
    }
}

fn show_words(words: &str, t: Tongue) -> Result<(), String> {
    let heading = say!(t, recovery_words);
    let warning = say!(t, keep_private);
    writeln!(std::io::stderr(), "{heading}\n\n  {words}\n\n{warning}")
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

fn setup_code(file: Option<&Path>, terminal: Option<Tongue>) -> Result<String, String> {
    if let Some(file) = file {
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        return Ok(text.trim().to_owned());
    }
    if let Ok(code) = std::env::var("DUCKTAPE_SETUP_CODE") {
        return Ok(code);
    }
    match terminal {
        Some(t) => rpassword::prompt_password(format!("{} ", say!(t, setup_code)))
            .map_err(|error| error.to_string()),
        None => Err(
            "Give the private setup code in DUCKTAPE_SETUP_CODE or with --code-file.".to_owned(),
        ),
    }
}

fn opened(password: &mut Option<String>, terminal: Option<Tongue>) -> Result<&str, String> {
    if password.is_none() {
        *password = Some(wallet_password(terminal)?);
    }
    Ok(password.as_deref().unwrap_or_default())
}

fn wallet_password(terminal: Option<Tongue>) -> Result<String, String> {
    if let Ok(password) = std::env::var("DUCKTAPE_PASSWORD") {
        return Ok(password);
    }
    match terminal {
        Some(t) => rpassword::prompt_password(format!("{} ", say!(t, wallet_password)))
            .map_err(|error| error.to_string()),
        None => Err("Set DUCKTAPE_PASSWORD to the wallet's password.".to_owned()),
    }
}

fn prompt(asked: &str, t: Tongue) -> Result<String, String> {
    print!("{asked} ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    read_line(t)
}

fn read_line(t: Tongue) -> Result<String, String> {
    let mut typed = String::new();
    let read = std::io::stdin()
        .read_line(&mut typed)
        .map_err(|error| error.to_string())?;
    match read {
        0 => Err(say!(t, input_closed).to_string()),
        _ => Ok(typed.trim().to_owned()),
    }
}

fn joined(read: Result<Result<String, String>, rt::task::Lost>) -> Result<String, String> {
    read.map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_uses_its_message_locale_and_scripts_keep_their_own_protocol() {
        let locale = |name: &str| {
            Some(
                match name {
                    "LC_ALL" => "",
                    "LC_MESSAGES" => "ko_KR.UTF-8",
                    _ => "en_US.UTF-8",
                }
                .to_owned(),
            )
        };
        assert_eq!(terminal_language(false, locale), None);
        let korean = terminal_language(true, locale).unwrap();
        assert_eq!(korean.language(), "ko");
        assert_eq!(say!(korean, workspace_name), "워크스페이스 이름:");
        let english = terminal_language(true, |_| Some("C".into())).unwrap();
        assert_eq!(say!(english, workspace_name), "Workspace name:");
        assert_eq!(say!(english, your_name), "What should people call you?");
        assert_eq!(say!(korean, your_name), "어떤 이름을 사용할까요?");
        for (t, key) in [(korean, "계정 키"), (english, "account key")] {
            let question = say!(t, confirm_workspace, network = "pond", user = "Ada");
            for word in ["pond", "Ada", key, "[y/N]"] {
                assert!(question.contains(word), "{question}");
            }
        }
    }
}
