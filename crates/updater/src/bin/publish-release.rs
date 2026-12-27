//! `publish-release`: the release job's signer. It names each archive and installer by its sha256, signs the channel's
//! manifest and writes the channel's one file, checked as the app checks it; `--out` is uploaded in that same order.
//! Nothing is signed by a seed that is not the key for `--sequence`; `--expect-key` is a dry run's, with a throwaway seed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ducktape_updater::layout::Channel;
use ducktape_updater::{
    Artifact, Input, Manifest, RECORD, RecordedArtifact, Release, ReleaseRecord, SCHEMA, Sha,
    Signature, SignedManifest, Source, TrustedKeys, layout, verify_manifest, verify_record,
};

const USAGE: &str = "usage: RELEASE_SIGNING_KEY=<64 hex> publish-release --channel stable|development \
--sequence <committer time> --display TEXT \
--published-at TIME --out DIR --archive <os>-<arch>=PATH [--archive ...] \
[--installer <os>-<arch>=PATH.EXT ...] [--notes-url URL] \
[--expect-key HEX] [--record FILES_ROOT, as the signer's release-manifest tool: SIGNER_INPUTS, \
SIGNER_REPO, SIGNER_COMMIT and SIGNER_CHECK set, and --published-at the commit's time]";

#[derive(Debug, PartialEq, Eq)]
struct Args {
    channel: Channel,
    sequence: u64,
    display: String,
    published_at: String,
    notes_url: String,
    out: PathBuf,
    archives: Vec<(String, PathBuf)>,
    installers: Vec<(String, PathBuf)>,
    keys: TrustedKeys,
    record: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Handed {
    inputs: Vec<Input>,
    repo: String,
    commit: String,
    check: u64,
}

fn main() -> ExitCode {
    let published = parse(std::env::args().skip(1)).and_then(|args| {
        let seed = std::env::var("RELEASE_SIGNING_KEY")
            .map_err(|_| "RELEASE_SIGNING_KEY is not set".to_string())?;
        let handed = match args.record {
            Some(_) => Some(handed()?),
            None => None,
        };
        publish(&args, &seed, handed.as_ref())
    });
    match published {
        Ok(summary) => {
            print!("{summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("publish-release: {error}\n{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn handed() -> Result<Handed, String> {
    let var = |name: &str| {
        std::env::var(name).map_err(|_| format!("--record needs {name}, which the signer sets"))
    };
    let path = var("SIGNER_INPUTS")?;
    let text = std::fs::read(&path).map_err(|error| format!("{path}: {error}"))?;
    let inputs = serde_json::from_slice(&text).map_err(|error| format!("{path}: {error}"))?;
    let check = var("SIGNER_CHECK")?;
    Ok(Handed {
        inputs,
        repo: var("SIGNER_REPO")?,
        commit: var("SIGNER_COMMIT")?,
        check: check
            .parse()
            .map_err(|_| format!("SIGNER_CHECK is {check:?}, not a check id"))?,
    })
}

fn extension(path: &Path) -> Option<&str> {
    path.extension().and_then(|extension| extension.to_str())
}

fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let (mut channel, mut sequence, mut display, mut published_at, mut out) =
        (None, None, None, None, None);
    let (mut notes_url, mut archives, mut keys) =
        (String::new(), Vec::new(), TrustedKeys::published());
    let (mut installers, mut record) = (Vec::new(), None);
    let mut args = args.into_iter();
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--channel" => {
                channel = Some(Channel::of(&value).ok_or("--channel is stable or development")?);
            }
            "--sequence" => {
                sequence = Some(value.parse().map_err(|_| "--sequence takes a number")?);
            }
            "--display" => display = Some(value),
            "--published-at" => published_at = Some(value),
            "--notes-url" => notes_url = value,
            "--out" => out = Some(PathBuf::from(value)),
            "--archive" => {
                let (platform, path) = value
                    .split_once('=')
                    .filter(|(platform, _)| platform.matches('-').count() == 1)
                    .ok_or("--archive takes <os>-<arch>=PATH")?;
                archives.push((platform.to_string(), PathBuf::from(path)));
            }
            "--installer" => {
                let (platform, path) = value
                    .split_once('=')
                    .filter(|(platform, path)| {
                        platform.matches('-').count() == 1 && extension(Path::new(path)).is_some()
                    })
                    .ok_or("--installer takes <os>-<arch>=PATH.EXT")?;
                installers.push((platform.to_string(), PathBuf::from(path)));
            }
            "--expect-key" => {
                let expected = value.parse().map_err(|_| "--expect-key takes 64 hex")?;
                keys = TrustedKeys::pinned(expected);
            }
            "--record" => record = Some(value),
            _ => return Err(format!("unknown flag {flag}")),
        }
    }
    if archives.is_empty() {
        return Err("no --archive".into());
    }
    Ok(Args {
        channel: channel.ok_or("--channel is required")?,
        sequence: sequence.ok_or("--sequence is required")?,
        display: display.ok_or("--display is required")?,
        published_at: published_at.ok_or("--published-at is required")?,
        notes_url,
        out: out.ok_or("--out is required")?,
        archives,
        installers,
        keys,
        record,
    })
}

fn publish(args: &Args, seed: &str, handed: Option<&Handed>) -> Result<String, String> {
    let signer = args.keys.signing_key_for(seed, args.sequence)?;
    let io = |what: &str, error: std::io::Error| format!("{what}: {error}");
    std::fs::create_dir_all(&args.out).map_err(|error| io("--out", error))?;
    let mut summary = String::new();
    let mut artifacts = BTreeMap::new();
    for (platform, path) in &args.archives {
        let bytes = std::fs::read(path).map_err(|error| io(&path.display().to_string(), error))?;
        let sha = Sha::digest(&bytes);
        let name = layout::archive_name(&sha, platform);
        std::fs::write(args.out.join(&name), &bytes).map_err(|error| io(&name, error))?;
        summary.push_str(&format!("{name}\n"));
        let artifact = Artifact {
            sha256: sha,
            size: bytes.len() as u64,
            url: Some(layout::archive_url(layout::BASE_URL, &sha, platform)),
        };
        if artifacts.insert(platform.clone(), artifact).is_some() {
            return Err(format!("two archives for {platform}"));
        }
    }
    let mut installers = BTreeMap::new();
    for (platform, path) in &args.installers {
        let shown = path.display().to_string();
        let extension = extension(path).ok_or(format!("{shown} has no extension"))?;
        let bytes = std::fs::read(path).map_err(|error| io(&shown, error))?;
        let sha = Sha::digest(&bytes);
        let name = layout::installer_name(&sha, platform, extension);
        std::fs::write(args.out.join(&name), &bytes).map_err(|error| io(&name, error))?;
        summary.push_str(&format!("{name}\n"));
        let installer = Artifact {
            sha256: sha,
            size: bytes.len() as u64,
            url: Some(layout::installer_url(
                layout::BASE_URL,
                &sha,
                platform,
                extension,
            )),
        };
        if installers.insert(platform.clone(), installer).is_some() {
            return Err(format!("two installers for {platform}"));
        }
    }
    let manifest = Manifest {
        schema: SCHEMA,
        channel: args.channel.name().into(),
        sequence: args.sequence,
        published_at: args.published_at.clone(),
        release: Release {
            sha256_id: Sha::ZERO,
            display: args.display.clone(),
            notes_url: args.notes_url.clone(),
        },
        artifacts,
        installers,
        successor_key: args.keys.successor_at(args.sequence),
    }
    .sealed();
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).expect("a Manifest serializes");
    let signature = Signature::sign(&signer, &manifest_bytes);
    let file = SignedManifest {
        manifest_bytes,
        signature,
        handovers: args.keys.handovers().to_vec(),
    }
    .file();
    SignedManifest::from_file(file.as_bytes())
        .and_then(|signed| verify_manifest(&signed, args.channel.name(), &args.keys))
        .map_err(|refusal| format!("the signed manifest does not verify: {refusal}"))?;
    let name = args.channel.file();
    std::fs::write(args.out.join(&name), &file).map_err(|error| io(&name, error))?;
    summary.push_str(&format!("{name}\n"));
    if let (Some(root), Some(handed)) = (&args.record, handed) {
        record(args, root, handed, &manifest, file)?;
    }
    Ok(summary)
}

fn record(
    args: &Args,
    root: &str,
    handed: &Handed,
    manifest: &Manifest,
    channel_file: String,
) -> Result<(), String> {
    let mut artifacts = BTreeMap::new();
    for (platform, artifact) in &manifest.artifacts {
        let input = handed
            .inputs
            .iter()
            .find(|input| input.sha256 == artifact.sha256)
            .ok_or_else(|| {
                format!(
                    "{platform}'s archive (sha256 {}) is no input the signer handed over: the record names each artifact by its blob",
                    artifact.sha256
                )
            })?;
        let recorded = RecordedArtifact {
            sha256: artifact.sha256,
            size: artifact.size,
            blob: input.blob.clone(),
            check: input.check,
        };
        artifacts.insert(platform.clone(), recorded);
    }
    let record = ReleaseRecord {
        record: RECORD,
        channel_file,
        artifacts,
        source: Source {
            repo: handed.repo.clone(),
            commit: handed.commit.clone(),
            check: handed.check,
        },
        inputs: handed.inputs.clone(),
    };
    verify_record(&record, args.channel.name(), &args.keys)
        .map_err(|refusal| format!("the record does not verify: {refusal}"))?;
    let mut text = serde_json::to_string_pretty(&record).expect("a record serializes");
    text.push('\n');
    let io = |what: &str, error: std::io::Error| format!("{what}: {error}");
    std::fs::write(args.out.join("record.json"), &text)
        .map_err(|error| io("record.json", error))?;
    let root = root.trim_end_matches('/');
    let out = args
        .out
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("--out names a folder")?;
    let tag = serde_json::json!({
        "name": format!("release/{}/{}", args.channel.name(), args.sequence),
        "message": text,
        "time": args.sequence,
    });
    let files: Vec<serde_json::Value> = args
        .archives
        .iter()
        .map(|(platform, _)| {
            let sha = manifest.artifacts[platform].sha256;
            let name = layout::archive_name(&sha, platform);
            let path = format!("{root}/{}/Ducktape-{platform}.tar.gz", args.channel.name());
            serde_json::json!({"path": path, "from": format!("{out}/{name}")})
        })
        .collect();
    let publish = match args.channel {
        Channel::Stable => serde_json::json!({"files": files, "tag": tag}),
        Channel::Development => serde_json::json!({"tag": tag}),
    };
    std::fs::write(args.out.join("publish.json"), publish.to_string())
        .map_err(|error| io("publish.json", error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_updater::release::signing_key_from_hex;
    use ducktape_updater::{Handover, Platform, PublicKey, RELEASE_KEY};

    fn args(out: PathBuf, archive: PathBuf, pinned: PublicKey) -> Args {
        Args {
            channel: Channel::Development,
            sequence: 7,
            display: "0.1.0+abc1234".into(),
            published_at: "2026-10-13T00:00:00Z".into(),
            notes_url: String::new(),
            out,
            archives: vec![(Platform::HOST.key(), archive)],
            installers: Vec::new(),
            keys: TrustedKeys::pinned(pinned),
            record: None,
        }
    }

    #[test]
    fn the_flags_parse_and_a_missing_one_is_named() {
        let parsed = parse(
            [
                "--channel",
                "development",
                "--sequence",
                "7",
                "--display",
                "d",
                "--published-at",
                "t",
                "--out",
                "/o",
                "--archive",
                "linux-x86_64=/a.tar.gz",
                "--installer",
                "macos-aarch64=/d/a.dmg",
            ]
            .map(String::from),
        )
        .unwrap();
        assert_eq!(
            parsed.keys,
            TrustedKeys::published(),
            "the published keys unless told"
        );
        assert_eq!(parsed.channel, Channel::Development);
        assert_eq!(
            parsed.archives,
            vec![("linux-x86_64".into(), PathBuf::from("/a.tar.gz"))]
        );
        assert_eq!(
            parsed.installers,
            vec![("macos-aarch64".into(), PathBuf::from("/d/a.dmg"))]
        );
        let missing = parse(["--sequence", "7"].map(String::from)).unwrap_err();
        assert_eq!(missing, "no --archive");
        let bad = parse(["--archive", "linux=/a"].map(String::from)).unwrap_err();
        assert!(bad.contains("<os>-<arch>"), "{bad}");
        let bad = parse(["--installer", "macos-aarch64=/d/image"].map(String::from)).unwrap_err();
        assert!(bad.contains("PATH.EXT"), "{bad}");
        let bad = parse(["--channel", "beta"].map(String::from)).unwrap_err();
        assert!(bad.contains("stable or development"), "{bad}");
        let unnamed = parse(["--archive", "linux-x86_64=/a"].map(String::from)).unwrap_err();
        assert_eq!(unnamed, "--channel is required");
    }

    #[test]
    fn a_seed_that_is_not_the_pinned_keys_signs_nothing() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("a.tar.gz");
        std::fs::write(&archive, b"archive").unwrap();
        let out = root.path().join("out");
        let refused = publish(
            &args(out.clone(), archive, RELEASE_KEY),
            &"07".repeat(32),
            None,
        );
        assert!(refused.unwrap_err().contains("nothing was signed"));
        assert!(!out.exists());
    }

    #[test]
    fn a_channel_file_carries_the_whole_chain_and_only_the_key_of_its_sequence_signs() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("a.tar.gz");
        std::fs::write(&archive, b"archive").unwrap();
        let (old, new) = ("07".repeat(32), "08".repeat(32));
        let key = |seed: &str| PublicKey::of(&signing_key_from_hex(seed).unwrap());
        let handover = Handover::signed(&signing_key_from_hex(&old).unwrap(), key(&new), 7);
        let pinned = TrustedKeys::pinned(key(&old));
        let mut asked = args(root.path().join("out"), archive, key(&old));
        asked.keys = pinned.walked(std::slice::from_ref(&handover)).unwrap();
        let refused = publish(&asked, &old, None).unwrap_err();
        assert!(refused.contains("nothing was signed"), "{refused}");
        let read = |asked: &Args| {
            let file = std::fs::read(asked.out.join("development.json")).unwrap();
            let signed = SignedManifest::from_file(&file).unwrap();
            assert_eq!(signed.handovers, std::slice::from_ref(&handover));
            verify_manifest(&signed, "development", &pinned)
                .unwrap()
                .manifest
        };
        publish(&asked, &new, None).unwrap();
        assert_eq!(read(&asked).successor_key, None);
        asked.sequence = 6;
        publish(&asked, &old, None).unwrap();
        let announced = read(&asked).successor_key.unwrap();
        assert_eq!((announced.pubkey, announced.from_sequence), (key(&new), 7));
    }

    #[test]
    fn a_publish_writes_an_archive_named_by_its_sha_and_a_pair_the_app_accepts() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("a.tar.gz");
        std::fs::write(&archive, b"archive").unwrap();
        let out = root.path().join("out");
        let seed = "07".repeat(32);
        let key = PublicKey::of(&signing_key_from_hex(&seed).unwrap());
        let summary = publish(&args(out.clone(), archive, key), &seed, None).unwrap();
        let name = layout::archive_name(&Sha::digest(b"archive"), &Platform::HOST.key());
        assert_eq!(summary, format!("{name}\ndevelopment.json\n"));
        assert_eq!(std::fs::read(out.join(&name)).unwrap(), b"archive");
        let signed =
            SignedManifest::from_file(&std::fs::read(out.join("development.json")).unwrap())
                .unwrap();
        let keys = TrustedKeys::pinned(key);
        assert_eq!(
            verify_manifest(&signed, "stable", &keys).unwrap_err(),
            ducktape_updater::Refusal::ChannelMismatch
        );
        let verified = verify_manifest(&signed, "development", &keys).unwrap();
        let artifact = verified.manifest.artifact_for(Platform::HOST).unwrap();
        assert_eq!(
            (artifact.sha256, artifact.size),
            (Sha::digest(b"archive"), 7)
        );
        assert_eq!(artifact.url, Some(format!("{}{name}", layout::BASE_URL)));
        assert_eq!(verified.manifest.sequence, 7);
        assert!(verified.manifest.installers.is_empty());
    }

    #[test]
    fn an_installer_is_staged_by_its_sha_and_signed_into_the_manifest() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("a.tar.gz");
        std::fs::write(&archive, b"archive").unwrap();
        let image = root.path().join("ducktape-app-aarch64-apple-darwin.dmg");
        std::fs::write(&image, b"image").unwrap();
        let out = root.path().join("out");
        let seed = "07".repeat(32);
        let key = PublicKey::of(&signing_key_from_hex(&seed).unwrap());
        let mut asked = args(out.clone(), archive, key);
        asked.installers = vec![("macos-aarch64".into(), image.clone())];
        let summary = publish(&asked, &seed, None).unwrap();
        let archive_name = layout::archive_name(&Sha::digest(b"archive"), &Platform::HOST.key());
        let image_sha = Sha::digest(b"image");
        let image_name = layout::installer_name(&image_sha, "macos-aarch64", "dmg");
        assert_eq!(
            summary,
            format!("{archive_name}\n{image_name}\ndevelopment.json\n"),
            "archives, then installers, then the channel file"
        );
        assert_eq!(std::fs::read(out.join(&image_name)).unwrap(), b"image");
        let file = std::fs::read_to_string(out.join("development.json")).unwrap();
        let keys = TrustedKeys::pinned(key);
        let verified = verify_manifest(
            &SignedManifest::from_file(file.as_bytes()).unwrap(),
            "development",
            &keys,
        )
        .unwrap();
        let installer = &verified.manifest.installers["macos-aarch64"];
        assert_eq!((installer.sha256, installer.size), (image_sha, 5));
        assert_eq!(
            installer.url,
            Some(format!("{}{image_name}", layout::BASE_URL))
        );
        let tampered = file.replace(&image_sha.to_string(), &Sha::digest(b"evil").to_string());
        assert_ne!(tampered, file);
        assert!(
            SignedManifest::from_file(tampered.as_bytes())
                .and_then(|signed| verify_manifest(&signed, "development", &keys))
                .is_err(),
            "an installer is under the signature"
        );
        asked.installers.push(("macos-aarch64".into(), image));
        let twice = publish(&asked, &seed, None).unwrap_err();
        assert_eq!(twice, "two installers for macos-aarch64");
    }

    #[test]
    fn a_record_names_each_archive_by_the_blob_the_signer_handed_over_and_asks_for_its_tag() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("a.tar.gz");
        std::fs::write(&archive, b"archive").unwrap();
        let out = root.path().join("out");
        let seed = "07".repeat(32);
        let key = PublicKey::of(&signing_key_from_hex(&seed).unwrap());
        let sha = Sha::digest(b"archive");
        let input = Input {
            job: "linux".into(),
            check: 1340,
            path: "dist/a.tar.gz".into(),
            blob: format!("sha256:{}", "ab".repeat(32)),
            sha256: sha,
        };
        let handed = Handed {
            inputs: vec![input.clone()],
            repo: "app".into(),
            commit: "c0ffee".repeat(6) + "c0ff",
            check: 1756,
        };
        let mut asked = args(out.clone(), archive.clone(), key);
        asked.record = Some("/shared/releases/app/".into());
        let summary = publish(&asked, &seed, Some(&handed)).unwrap();
        let name = layout::archive_name(&sha, &Platform::HOST.key());
        assert_eq!(
            summary,
            format!("{name}\ndevelopment.json\n"),
            "the R2 upload order is unchanged"
        );
        let text = std::fs::read_to_string(out.join("record.json")).unwrap();
        let record: ReleaseRecord = serde_json::from_str(&text).unwrap();
        verify_record(&record, "development", &TrustedKeys::pinned(key)).unwrap();
        assert_eq!(record.artifacts[&Platform::HOST.key()].blob, input.blob);
        assert_eq!((record.source.check, record.inputs), (1756, vec![input]));
        assert_eq!(
            record.channel_file,
            std::fs::read_to_string(out.join("development.json")).unwrap(),
            "the channel file R2 serves, byte for byte"
        );
        let asked_for = |out: &Path| -> serde_json::Value {
            serde_json::from_slice(&std::fs::read(out.join("publish.json")).unwrap()).unwrap()
        };
        assert_eq!(
            asked_for(&out),
            serde_json::json!({"tag": {"name": "release/development/7", "message": text, "time": 7}}),
            "a development release puts no archive in files"
        );
        asked.channel = Channel::Stable;
        asked.out = root.path().join("stable");
        publish(&asked, &seed, Some(&handed)).unwrap();
        assert_eq!(
            asked_for(&asked.out)["files"],
            serde_json::json!([{
                "path": format!("/shared/releases/app/stable/Ducktape-{}.tar.gz", Platform::HOST.key()),
                "from": format!("stable/{name}"),
            }]),
            "the path names no release, so the next stable's archive takes the last one's place"
        );
        let stranger = Handed {
            inputs: Vec::new(),
            ..handed
        };
        let refused = publish(&asked, &seed, Some(&stranger)).unwrap_err();
        assert!(
            refused.contains("is no input the signer handed over"),
            "{refused}"
        );
    }
}
