//! `ducktape-app update`: what Settings › Updates does, from a shell. The copy that runs this profile is asked over its
//! socket and does it; where none runs, this process is the install's one updater until it is done.

use ducktape_host::locale::Tongue;
use ducktape_updater::TrustedKeys;
use ducktape_updater::layout::{BASE_URL, Channel};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::channel::{self, Input, Shown, Updater, Updates};
use super::{Layout, Refusal};

const USAGE: &str =
    "usage: ducktape-app update [--status | [--channel stable|development] [--automatic on|off]]";
const GOES_ON: &str =
    "The Ducktape that runs does it now: `ducktape-app update --status` says how it stands";
const HELD_ELSEWHERE: &str = "another Ducktape, or another `ducktape-app update`, holds this install: ask again once it ends";
pub(super) const NO_CHECK_IS_KEPT: &str = "what the last check found is not kept while Ducktape is closed: `ducktape-app update` checks now and takes what is newer";

/// The presses a shell makes for a person; none of them asks only how updates stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Asked {
    channel: Option<Channel>,
    automatic: Option<bool>,
    now: bool,
}

/// What goes over the profile's socket, told by its one field from the launches that go there too.
#[derive(Serialize, Deserialize)]
struct Handed {
    update: Asked,
}

#[derive(Serialize, Deserialize)]
struct Told {
    taken: bool,
    said: String,
}

impl Asked {
    pub(super) fn parse(args: &[String]) -> Option<Asked> {
        let mut asked = Asked::default();
        let mut args = args.iter().map(String::as_str).peekable();
        if args.next_if_eq(&"--status").is_some() {
            return args.next().is_none().then_some(asked);
        }
        while let Some(arg) = args.next() {
            match arg {
                "--channel" => asked.channel = Some(Channel::of(args.next()?)?),
                "--automatic" => asked.automatic = Some(switch(args.next()?)?),
                _ => return None,
            }
        }
        asked.now = asked == Asked::default();
        Some(asked)
    }

    pub(super) fn presses_that_waste_no_download(self) -> impl Iterator<Item = Input> {
        let automate = |on| (self.automatic == Some(on)).then_some(Input::Automate(on));
        let choose = self.channel.map(Input::Choose);
        let update = self.now.then_some(Input::Update);
        [automate(false), choose, automate(true), update]
            .into_iter()
            .flatten()
    }
}

fn switch(word: &str) -> Option<bool> {
    match word {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

pub(crate) fn cli(args: &[String], ready_to_work_alone: impl FnOnce()) -> i32 {
    let Some(asked) = Asked::parse(args) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let told = match handed_over(asked) {
        Ok(None) => {
            ready_to_work_alone();
            done_here(asked).map_err(|refusal| refusal.to_string())
        }
        Ok(Some(told)) => Ok(told),
        Err(refused) => Err(refused),
    };
    match told {
        Ok(told) => {
            println!("{}", told.said);
            i32::from(!told.taken)
        }
        Err(refused) => {
            eprintln!("ducktape-app update: {refused}");
            1
        }
    }
}

fn handed_over(update: Asked) -> Result<Option<Told>, String> {
    let words = serde_json::to_vec(&Handed { update }).map_err(|error| error.to_string())?;
    let Some(answer) = crate::profile::asked_of_the_running_copy(&words)? else {
        return Ok(None);
    };
    let told = serde_json::from_slice(&answer);
    told.map(Some).map_err(|_| {
        "the Ducktape that runs is older than this command: quit it, open it, then ask again".into()
    })
}

pub(crate) fn answer_to_a_shell(asked: &Value) -> Option<Vec<u8>> {
    let Handed { update } = Handed::deserialize(asked).ok()?;
    serde_json::to_vec(&taken_by_the_app(update)).ok()
}

fn taken_by_the_app(asked: Asked) -> Told {
    let shown = match channel::updates(Tongue::ENGLISH) {
        Updates::Here(shown) => shown,
        Updates::Stopped(why) => return not_taken(&why),
        Updates::Elsewhere => return not_taken(HELD_ELSEWHERE),
        Updates::Off => {
            return not_taken("The Ducktape that runs is not installed: it stays as it is");
        }
    };
    asked
        .presses_that_waste_no_download()
        .for_each(channel::say);
    Told {
        taken: true,
        said: match asked == Asked::default() {
            true => standing(&shown),
            false => GOES_ON.to_owned(),
        },
    }
}

fn not_taken(why: &str) -> Told {
    Told {
        taken: false,
        said: why.to_owned(),
    }
}

fn done_here(asked: Asked) -> Result<Told, Refusal> {
    let mut updater = the_installs_updater()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| Refusal::new("no_runtime", error.to_string()))?;
    runtime.block_on(updater.do_what_a_shell_asked(&channel::client(), asked))?;
    Ok(Told {
        taken: updater.answered_and_refused_nothing(),
        said: said_where_none_runs(&updater),
    })
}

pub(super) fn said_where_none_runs(updater: &Updater) -> String {
    let shown = updater.shown();
    match updater.knows_of_no_check() {
        true => format!(
            "{}: {NO_CHECK_IS_KEPT}\n{}",
            super::version(),
            choices(&shown)
        ),
        false => standing(&shown),
    }
}

fn the_installs_updater() -> Result<Updater, Refusal> {
    let layout = Layout::host().ok_or_else(|| {
        Refusal::new(
            "layout_unresolvable",
            "cannot resolve the app directories: set $HOME",
        )
    })?;
    let own = std::env::current_exe()
        .map_err(|error| Refusal::new("own_unresolvable", error.to_string()))?;
    if !layout.owns(&own) {
        return Err(Refusal::new(
            "not_installed",
            "this copy is not installed: `ducktape-app install` installs it",
        ));
    }
    if !super::hold_install(&layout)? {
        return Err(Refusal::new("install_busy", HELD_ELSEWHERE));
    }
    let own_id = super::file_id(&own)?;
    let phase = super::boot::takeover_at(&layout, &own, own_id)?.ok_or_else(|| {
        Refusal::new(
            "another_release_installed",
            "the install names another release than this one: run the installed one",
        )
    })?;
    let channel = channel::read_channel(&layout);
    let keys = TrustedKeys::published();
    Ok(Updater::new(layout, phase, keys, channel, BASE_URL))
}

fn standing(shown: &Shown) -> String {
    let so_far = shown.progress.as_ref().map(|progress| &progress.said);
    let beside = so_far.or(shown.checked.as_ref());
    let beside = beside.map(|said| format!(", {said}")).unwrap_or_default();
    let says_what_goes_on = shown.switching || shown.progress.is_some();
    let is_from_before_this_check = shown.checking && !says_what_goes_on;
    let checking = match is_from_before_this_check {
        true => "checking now; before this check, ",
        false => "",
    };
    format!(
        "{}: {checking}{}{beside}\n{}",
        super::version(),
        shown.status,
        choices(shown),
    )
}

fn choices(shown: &Shown) -> String {
    let automatic = match shown.automatic {
        true => "on",
        false => "off",
    };
    format!("channel {}, automatic {automatic}", shown.channel.name())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::locale::Words;
    use serde_json::json;

    fn parsed(args: &[&str]) -> Option<Vec<Input>> {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        Asked::parse(&args).map(|asked| asked.presses_that_waste_no_download().collect())
    }

    #[test]
    fn a_shells_words_are_the_presses_they_name_and_anything_else_is_refused() {
        assert_eq!(parsed(&[]), Some(vec![Input::Update]));
        assert_eq!(parsed(&["--status"]), Some(Vec::new()));
        assert_eq!(
            parsed(&["--channel", "development", "--automatic", "off"]),
            Some(vec![
                Input::Automate(false),
                Input::Choose(Channel::Development)
            ])
        );
        assert_eq!(
            parsed(&["--automatic", "on", "--channel", "stable"]),
            Some(vec![Input::Choose(Channel::Stable), Input::Automate(true)])
        );
        for wrong in [
            &["--channel"][..],
            &["--channel", "nightly"],
            &["--automatic", "yes"],
            &["--status", "--channel", "stable"],
            &["now"],
        ] {
            assert_eq!(parsed(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn an_answer_from_before_the_check_under_way_says_that_it_is() {
        let said = |checking| {
            let shown = Shown {
                channel: Channel::Stable,
                automatic: true,
                status: Words::as_is("Up to date"),
                download_size: None,
                restart: false,
                update_now: false,
                checked: Some(Words::as_is("checked at 10:02")),
                checking,
                switching: false,
                progress: None,
            };
            let said = standing(&shown);
            said.split_once(": ").unwrap().1.to_owned()
        };
        assert_eq!(
            said(false),
            "Up to date, checked at 10:02\nchannel stable, automatic on"
        );
        assert_eq!(
            said(true),
            "checking now; before this check, Up to date, checked at 10:02\nchannel stable, automatic on"
        );
    }

    #[test]
    fn only_what_a_shell_asks_of_the_updater_is_answered() {
        let launch = serde_json::to_value(crate::shell::Launch::default()).unwrap();
        assert_eq!(answer_to_a_shell(&launch), None, "a launch goes on");
        let newer = json!({
            "update": {"channel": null, "automatic": null, "now": false, "later": true},
        });
        assert_eq!(
            answer_to_a_shell(&newer),
            None,
            "half of an ask is not done"
        );
        let update = Asked::parse(&[]).unwrap();
        let asked = serde_json::to_value(Handed { update }).unwrap();
        assert!(crate::shell::Launch::deserialize(&asked).is_err());
        assert!(answer_to_a_shell(&asked).is_some());
    }
}
