//! ducktape-found: the founding a node runs, answered from a terminal or by an agent through the
//! library the app answers it with, from its first question to the team's greeting.

use std::io::{IsTerminal as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use abi::founding::{Details, InputKind, Progress, Reply};
use ducktape_founding::sign_in::preflight::{self, Checked};
use ducktape_founding::sign_in::{self, Keyed};
use ducktape_founding::{self as founding, Consent, Heard, PROVIDERS, Said, Way};
use node_seal::SetupCode;
use noded_client::Client;
use noded_client::wire::{Setup, Watching};

use ducktape_found::consent::{self, Kept};
use ducktape_found::decide::{self, Answer, At, Given, Making, ModelGiven, Purpose, Shown, Step};
use ducktape_found::pending::{self, Begun};

const WAITS_ON_AN_ANSWER: u8 = 3;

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
        value_delimiter = ',',
        help = "the ids a question offers, comma-separated"
    )]
    choose: Vec<String>,
    #[arg(long, help = "the model account's provider: anthropic or openai")]
    model: Option<String>,
    #[arg(long, help = "the model account's name [default: the provider's]")]
    name: Option<String>,
    #[arg(
        long,
        help = "the environment variable holding the model account's API key"
    )]
    key_env: Option<String>,
    #[arg(
        long,
        help = "make the model account by signing in to the provider's plan"
    )]
    plan: bool,
    #[arg(
        long,
        help = "the code a plan's sign-in came back with, or the address it ended on"
    )]
    paste: Option<String>,
    #[arg(
        long,
        help = "the founder's consent: make its key for the network of this name"
    )]
    found: Option<String>,
    #[arg(long, help = "the founder's account name")]
    user: Option<String>,
    #[arg(long, help = "the team's model id from the provider's catalog")]
    use_model: Option<String>,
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
    code: SetupCode,
    workspace: PathBuf,
    node: String,
    again: String,
    terminal: bool,
}

/// A model account made, or a plan's sign-in begun at this page.
enum Made {
    Account(Checked),
    Begun { url: String, account: String },
}

/// What finished a terminal sign-in first: the browser coming back, or the person's typed line.
enum Pasted {
    CameBack(String),
    Typed(Result<Result<String, String>, rt::task::Lost>),
}

/// What a step came to: the node's next state, an answer or consent to go on with, or the end.
enum Then {
    Beginning(Details),
    Opening,
    Heard(Heard),
    Answered(At, Answer),
    Consented(String),
    Restarting,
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
    let code = founding::code(&setup_code(args.code_file.as_deref(), terminal)?)?;
    let mut given = given(&args)?;
    let run = Run {
        client: Client::new(args.node.clone()),
        code,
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
    let mut heard = founding::watch(&run.client, &run.code, first).await?;
    loop {
        let setup = match heard {
            Heard::Over => {
                let kept = consent::kept(&run.workspace)?;
                let ours = consent::founded_through(&kept, &run.node).map(Kept::consent);
                return Ok(over(ours.as_ref()));
            }
            Heard::State(setup) => setup,
        };
        if founding::moved(shown, &setup) {
            print_progress(&setup, &mut printed);
        }
        let at = At {
            founding: setup.founding,
            seen: setup.seen,
        };
        shown = Some(Watching {
            founding: at.founding,
            seen: at.seen,
        });
        let kept = consent::kept(&run.workspace)?;
        let held: Vec<Consent> = kept.iter().map(Kept::consent).collect();
        let then = match decide::step(&setup.waiting, at, &held, &given) {
            Step::Watch => {
                let watching = Watching {
                    founding: at.founding,
                    seen: at.seen,
                };
                Then::Heard(founding::watch(&run.client, &run.code, watching).await?)
            }
            Step::Reply(reply) => Then::Heard(run.tell(Said::Reply(reply)).await?),
            Step::OpenDesk => Then::Opening,
            Step::Model {
                given,
                node,
                purpose,
            } => match run.model(at, given).await? {
                Made::Account(account) => run.checked(account, &args, node, purpose).await?,
                Made::Begun { url, account } => run.signing_in(at, &url, &account, purpose).await?,
            },
            Step::Paste {
                code,
                node,
                purpose,
            } => {
                let account = run.pasted(at, code).await?;
                run.checked(account, &args, node, purpose).await?
            }
            Step::Key { network, founded } => {
                let password = opened(&mut password, run.terminal)?;
                let kept = consent::made(&run.workspace, &run.node, network, founded, password)?;
                Then::Heard(run.tell(Said::Keyed(kept.key)).await?)
            }
            Step::Sign { body, consent } => {
                let password = opened(&mut password, run.terminal)?;
                let signing = kept.iter().find(|kept| kept.consent() == *consent);
                let signing = signing.ok_or("the founder key's record went away")?;
                let key = consent::signer(&run.workspace, signing, password)?;
                let said = founding::signed(&key, body).await?;
                Then::Heard(run.tell(said).await?)
            }
            Step::Restart => Then::Restarting,
            Step::Show(waits) => match run.terminal {
                true => asked(&waits, at)?,
                false => {
                    run.print_waiting(&waits, at);
                    Then::Ended(Ended::WaitsOnAnAnswer)
                }
            },
            Step::Done => {
                println!(
                    "The founding is done. The network's node answers at {}.",
                    run.node
                );
                Then::Ended(Ended::Done)
            }
            Step::Stop(why) => Then::Ended(Ended::Stopped(why)),
        };
        heard = match then {
            Then::Beginning(details) => {
                given.found = Some(details.network.clone());
                given.answer = None;
                run.tell(Said::Begin(details)).await?
            }
            Then::Opening => {
                given.open_desk = None;
                run.tell(Said::OpenDesk).await?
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
            Then::Restarting => {
                given.restart = false;
                run.tell(Said::Restart).await?
            }
            Then::Ended(ended) => return Ok(ended),
        };
    }
}

impl Run {
    async fn tell(&self, said: Said) -> Result<Heard, String> {
        founding::tell(&self.client, &self.code, said).await
    }

    async fn model(&self, at: At, given: &ModelGiven) -> Result<Made, String> {
        let provider = founding::provider_named(&given.provider)
            .ok_or_else(|| format!("No provider is named {}.", given.provider))?;
        match &given.making {
            Making::Key(key) => {
                let wire = provider
                    .wire()
                    .ok_or_else(|| format!("{} takes no API key.", provider.name))?;
                let keyed = Keyed {
                    wire,
                    base: wire.base().to_owned(),
                    key: key.clone(),
                };
                let checked = preflight::key(keyed, given.name.clone()).await?;
                checked.ready().map(Made::Account)
            }
            Making::Plan => {
                let plan = provider
                    .plan()
                    .ok_or_else(|| format!("{} has no plan to sign in to.", provider.name))?;
                let (url, pending) = sign_in::start(plan).map_err(founding::said)?;
                let begun = Begun {
                    at,
                    provider: provider.id.to_owned(),
                    name: given.name.clone(),
                    pending,
                };
                pending::keep(&self.workspace, &begun)?;
                let account = format!("{} · {}", given.name, provider.name);
                Ok(Made::Begun { url, account })
            }
        }
    }

    async fn signing_in(
        &self,
        at: At,
        url: &str,
        account: &str,
        purpose: Purpose,
    ) -> Result<Then, String> {
        println!("Sign in at: {url}");
        if !self.terminal {
            let details = match purpose {
                Purpose::Begin => " --found <network> --user <your-name> --use-model <model-id>",
                _ => "",
            };
            println!(
                "Then give the code the page shows, or the address the browser ended on:\n  {} --at {at} --paste '<code>'{details}",
                self.again
            );
            return Ok(Then::Ended(Ended::WaitsOnAnAnswer));
        }
        println!("Then paste the code the page shows, or the address the browser ended on.");
        let back = founding::came_back(url, account);
        let typed = rt::task::blocking(read_line);
        tokio::pin!(back, typed);
        let first = tokio::select! {
            Some(code) = &mut back => Pasted::CameBack(code),
            entered = &mut typed => Pasted::Typed(entered),
        };
        let pasted = match first {
            Pasted::CameBack(code) => {
                println!("Signed in. Press Enter to go on.");
                joined((&mut typed).await)?;
                code
            }
            Pasted::Typed(entered) => joined(entered)?,
        };
        Ok(Then::Answered(at, Answer::Paste(pasted)))
    }

    async fn pasted(&self, at: At, code: &str) -> Result<Checked, String> {
        let begun = pending::begun(&self.workspace)?.ok_or_else(|| {
            "No sign-in was begun here: answer with --model <provider> --plan first.".to_owned()
        })?;
        if begun.at != at {
            return Err(format!(
                "That sign-in was begun for the question at {}, not this one at {at}: begin it again with --plan.",
                begun.at
            ));
        }
        pending::forget(&self.workspace)?;
        preflight::login(begun.pending, code, begun.name)
            .await?
            .ready()
    }

    async fn checked(
        &self,
        account: Checked,
        args: &Args,
        node: &[u8],
        purpose: Purpose,
    ) -> Result<Then, String> {
        let said = match purpose {
            Purpose::Answer => Said::Reply(Reply::ModelAccount(account.seal(node)?)),
            Purpose::Replace => Said::AddModel(account.seal(node)?),
            Purpose::Begin => {
                for offered in account.models() {
                    println!("  {}", offered.id);
                }
                let field = |value: &Option<String>, flag: &str, label: &str| {
                    let answer = match value {
                        Some(value) => value.clone(),
                        None if self.terminal => prompt(&format!("{label}: "))?,
                        None => {
                            return Err(format!(
                                "Give --{flag} with the login to found the network."
                            ));
                        }
                    };
                    let answer = answer.trim();
                    match answer.is_empty() {
                        true => Err(format!("{label} is empty.")),
                        false => Ok(answer.to_owned()),
                    }
                };
                let model = field(&args.use_model, "use-model", "Team model id")?;
                let selected = account.select(&model)?;
                let name = field(&args.user, "user", "Your name")?;
                let network = field(&args.found, "found", "Network name")?;
                if args.found.is_none() {
                    let yes = prompt(&format!(
                        "Found {network} as {name} using {model} with the key kept in this wallet? [y/N] "
                    ))?;
                    if !yes.eq_ignore_ascii_case("y") {
                        return Ok(Then::Ended(Ended::Stopped("Not founded.".into())));
                    }
                }
                return Ok(Then::Beginning(selected.details(network, name, node)?));
            }
        };
        Ok(Then::Heard(self.tell(said).await?))
    }

    fn print_waiting(&self, waits: &Shown<'_>, at: At) {
        let again = &self.again;
        match waits {
            Shown::Details => {
                print_providers();
                println!(
                    "Use DUCKTAPE_PASSWORD for the founder's wallet.\n  {again} --at {at} --found <network> --user <your-name> --use-model <model-id> --model <provider> (--plan | --key-env <VARIABLE>)"
                );
            }
            Shown::Stopped(why) => {
                println!(
                    "The founding stopped: {why}\n  {again} --restart\n  {again} --at {at} --model <provider> [--name <new-name>] (--plan | --key-env <VARIABLE>)\n  {again} --at {at} --open-desk"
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
                    InputKind::ModelAccount { .. } => {
                        print_providers();
                        println!(
                            "Answer with:\n  {again} --at {at} --model <provider> [--name <name>] --key-env <VARIABLE>\n  or {again} --at {at} --model <provider> [--name <name>] --plan"
                        );
                    }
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
            }
            Shown::Failed(why) => {
                println!("The founding stopped: {why}");
                println!("To run it again from where it stopped:\n  {again} --restart");
            }
        }
    }
}

fn asked(waits: &Shown<'_>, at: At) -> Result<Then, String> {
    match waits {
        Shown::Details => Ok(Then::Answered(at, Answer::Model(model_typed()?))),
        Shown::Stopped(why) => {
            println!("The founding stopped: {why}");
            match prompt("Try again, add a model account, or open the desk without the greeting? [retry/add/open/leave] ")?.as_str() {
                "retry" => Ok(Then::Restarting),
                "add" => Ok(Then::Answered(at, Answer::Model(model_typed()?))),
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
                InputKind::ModelAccount { .. } => Answer::Model(model_typed()?),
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
                true => Ok(Then::Restarting),
                false => Ok(Then::Ended(Ended::Stopped((*why).to_owned()))),
            }
        }
    }
}

fn numbered(typed: &str, choices: &[abi::founding::Choice]) -> Result<Vec<String>, String> {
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

fn model_typed() -> Result<ModelGiven, String> {
    print_providers();
    let typed = prompt("provider: ")?;
    let provider =
        founding::provider_named(&typed).ok_or_else(|| format!("No provider is named {typed}."))?;
    let named = prompt(&format!("name [{}]: ", provider.name.to_lowercase()))?;
    let name = match named.is_empty() {
        true => provider.name.to_lowercase(),
        false => named,
    };
    let way = prompt("plan sign-in or API key? [plan/key] ")?;
    let making = match way.as_str() {
        "plan" => Making::Plan,
        "key" => {
            Making::Key(rpassword::prompt_password("API key: ").map_err(|error| error.to_string())?)
        }
        other => return Err(format!("{other} is neither plan nor key.")),
    };
    Ok(ModelGiven {
        provider: provider.id.to_owned(),
        name,
        making,
    })
}

fn print_providers() {
    for provider in &PROVIDERS {
        let ways: Vec<&str> = provider
            .ways
            .iter()
            .map(|way| match way {
                Way::Plan(_) => "plan sign-in",
                Way::Key(_) => "API key",
            })
            .collect();
        println!(
            "  {}  {} by {} ({})",
            provider.id,
            provider.name,
            provider.company,
            ways.join(", ")
        );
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

fn over(used: Option<&Consent>) -> Ended {
    match founding::over(used) {
        Ok(_) => Ended::Done,
        Err(why) => Ended::Stopped(why.to_owned()),
    }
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
        restart: args.restart,
        open_desk: at.filter(|_| args.open_desk),
    })
}

fn answer_of(args: &Args) -> Result<Option<Answer>, String> {
    if let Some(text) = &args.answer {
        return Ok(Some(Answer::Text(text.clone())));
    }
    if !args.choose.is_empty() {
        return Ok(Some(Answer::Chosen(args.choose.clone())));
    }
    if let Some(code) = &args.paste {
        return Ok(Some(Answer::Paste(code.clone())));
    }
    let Some(provider) = &args.model else {
        return Ok(None);
    };
    let named = founding::provider_named(provider)
        .ok_or_else(|| format!("No provider is named {provider}: anthropic or openai."))?;
    let making = match (&args.key_env, args.plan) {
        (Some(variable), _) => Making::Key(
            std::env::var(variable).map_err(|_| format!("The environment holds no {variable}."))?,
        ),
        (None, true) => Making::Plan,
        (None, false) => {
            return Err("A model account is made with --key-env <VARIABLE> or --plan.".to_owned());
        }
    };
    let name = args
        .name
        .clone()
        .unwrap_or_else(|| named.name.to_lowercase());
    Ok(Some(Answer::Model(ModelGiven {
        provider: named.id.to_owned(),
        name,
        making,
    })))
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
    std::io::stdin()
        .read_line(&mut typed)
        .map_err(|error| error.to_string())?;
    Ok(typed.trim().to_owned())
}

fn joined(read: Result<Result<String, String>, rt::task::Lost>) -> Result<String, String> {
    read.map_err(|error| error.to_string())?
}
