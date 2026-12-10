//! `record-installer`: verifies a release record of `--from` under the pinned key, refuses one of
//! another commit than `--commit`, and prints the url and sha256 its signed manifest names for
//! `--platform`'s installer, so a tool fetches exactly the bytes that release signed.

use std::path::PathBuf;
use std::process::ExitCode;

use ducktape_updater::layout::Channel;
use ducktape_updater::{RELEASE_KEY, ReleaseRecord, TrustedKeys, verify_record};

const USAGE: &str = "usage: record-installer --from CHANNEL --record-file PATH --commit SHA \
--platform OS-ARCH";

struct Args {
    from: Channel,
    record: PathBuf,
    commit: String,
    platform: String,
}

fn main() -> ExitCode {
    let keys = TrustedKeys {
        pinned: RELEASE_KEY,
        successor: None,
    };
    match parse(std::env::args().skip(1)).and_then(|args| installer(&args, &keys)) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("record-installer: {error}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let (mut from, mut record, mut commit, mut platform) = (None, None, None, None);
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(format!("{flag} wants a value"))?;
        match flag.as_str() {
            "--from" => from = Some(Channel::of(&value).ok_or(format!("{value} is no channel"))?),
            "--record-file" => record = Some(PathBuf::from(value)),
            "--commit" => commit = Some(value),
            "--platform" => platform = Some(value),
            _ => return Err(format!("{flag} is no flag")),
        }
    }
    let missing = |flag: &str| format!("{flag} is missing");
    Ok(Args {
        from: from.ok_or(missing("--from"))?,
        record: record.ok_or(missing("--record-file"))?,
        commit: commit.ok_or(missing("--commit"))?,
        platform: platform.ok_or(missing("--platform"))?,
    })
}

fn installer(args: &Args, keys: &TrustedKeys) -> Result<String, String> {
    let from = args.from.name();
    let shown = args.record.display().to_string();
    let text = std::fs::read(&args.record).map_err(|error| format!("{shown}: {error}"))?;
    let record: ReleaseRecord =
        serde_json::from_slice(&text).map_err(|error| format!("{shown}: {error}"))?;
    let verified = verify_record(&record, from, keys)
        .map_err(|refusal| format!("the {from} record does not verify: {refusal}"))?;
    if verified.record.source.commit != args.commit {
        return Err(format!(
            "the {from} record is of commit {}, not {}",
            verified.record.source.commit, args.commit
        ));
    }
    let platform = &args.platform;
    let signed = verified
        .verified
        .manifest
        .installers
        .get(platform)
        .ok_or(format!("the {from} record signs no {platform} installer"))?;
    let url = signed.url.as_deref().ok_or(format!(
        "the {from} record's {platform} installer names no url"
    ))?;
    Ok(format!("{url} {}", signed.sha256))
}
