use super::*;
use std::io::Write as _;

fn logged(log: Log, said: &[&str]) {
    let subscriber = tracing_subscriber::registry().with(file_layer(log, none));
    tracing::subscriber::with_default(subscriber, || {
        for line in said {
            tracing::info!(target: "ducktape::app", "{line}");
        }
    });
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ducktape-app-log-{name}-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    dir
}

#[test]
fn a_launch_keeps_the_one_before_it_and_a_copy_holds_both_in_the_logs_format() {
    let dir = fresh_dir("launches");
    let launches = Launches::in_dir(&dir.join("logs"));
    logged(launches.begin().unwrap(), &["the first launch's line"]);
    logged(launches.begin().unwrap(), &["the second launch's line"]);
    launches.copy_to(&dir.join("both.log")).unwrap();
    let both = std::fs::read_to_string(dir.join("both.log")).unwrap();
    let lines: Vec<&str> = both.lines().collect();
    assert_eq!(lines.len(), 2, "{both}");
    assert!(
        lines[0].ends_with("ducktape::app: the first launch's line"),
        "{both}"
    );
    assert!(
        lines[1].ends_with("ducktape::app: the second launch's line"),
        "{both}"
    );
    assert!(lines.iter().all(|line| line.contains(" INFO ")), "{both}");
    assert!(!both.contains('\u{1b}'), "colour in the log: {both}");

    logged(launches.begin().unwrap(), &["the third launch's line"]);
    launches.copy_to(&dir.join("last.log")).unwrap();
    let last = std::fs::read_to_string(dir.join("last.log")).unwrap();
    assert!(!last.contains("first launch"), "{last}");
    assert!(
        last.contains("second launch") && last.contains("third launch"),
        "{last}"
    );
    assert!(
        launches.copy_to(&dir.join("last.log")).is_err(),
        "a copy wrote over a file already there"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_long_run_turns_its_log_over_at_the_bound_and_keeps_every_line_whole() {
    let dir = fresh_dir("long-run");
    let launches = Launches::bounded(&dir, "app", 512);
    let said: Vec<String> = (0..100).map(|n| format!("line {n:03}")).collect();
    let said: Vec<&str> = said.iter().map(String::as_str).collect();
    logged(launches.resume().unwrap(), &said);

    let this = std::fs::read_to_string(dir.join("app.log")).unwrap();
    let previous = std::fs::read_to_string(dir.join("app.previous.log")).unwrap();
    for (name, text) in [("app.log", &this), ("app.previous.log", &previous)] {
        assert!(
            text.len() <= 512,
            "{name} holds {} bytes: {text}",
            text.len()
        );
        assert!(text.ends_with('\n'), "{name} ends mid-line: {text}");
    }
    let kept: Vec<usize> = previous
        .lines()
        .chain(this.lines())
        .map(|line| {
            let (_, number) = line
                .rsplit_once("ducktape::app: line ")
                .unwrap_or_else(|| panic!("a line not whole: {line}"));
            number.parse().unwrap()
        })
        .collect();
    let oldest_kept = kept[0];
    assert!(
        oldest_kept > 0,
        "the oldest lines were kept past the bound: {kept:?}"
    );
    let every_line_since: Vec<usize> = (oldest_kept..100).collect();
    assert_eq!(kept, every_line_since);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_resumed_log_appends_to_what_is_there_and_counts_it_toward_the_bound() {
    let dir = fresh_dir("resumed");
    std::fs::create_dir_all(&dir).unwrap();
    let launches = Launches::bounded(&dir, "app", 512);
    let earlier = "a line an earlier launch left\n";
    std::fs::write(dir.join("app.log"), earlier).unwrap();
    logged(launches.resume().unwrap(), &["the resumed launch's line"]);
    let this = std::fs::read_to_string(dir.join("app.log")).unwrap();
    assert!(this.starts_with(earlier), "{this}");
    assert!(
        this.ends_with("ducktape::app: the resumed launch's line\n"),
        "{this}"
    );
    assert!(!dir.join("app.previous.log").exists());

    let nearly_full = format!("{}\n", "x".repeat(500));
    std::fs::write(dir.join("app.log"), &nearly_full).unwrap();
    logged(launches.resume().unwrap(), &["the line past the bound"]);
    let previous = std::fs::read_to_string(dir.join("app.previous.log")).unwrap();
    assert_eq!(previous, nearly_full);
    let this = std::fs::read_to_string(dir.join("app.log")).unwrap();
    assert_eq!(this.lines().count(), 1, "{this}");
    assert!(
        this.ends_with("ducktape::app: the line past the bound\n"),
        "{this}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_writers_of_one_log_follow_each_others_turnover_and_keep_every_line() {
    let dir = fresh_dir("two-writers");
    let launches = Launches::bounded(&dir, "app", 512);
    let mut running = launches.resume().unwrap();
    let mut sending = launches.resume().unwrap();
    for n in 0..200 {
        let writer = match n % 3 {
            0 => &mut sending,
            _ => &mut running,
        };
        writer
            .write_all(format!("line {n:03}\n").as_bytes())
            .unwrap();
    }

    let this = std::fs::read_to_string(dir.join("app.log")).unwrap();
    let previous = std::fs::read_to_string(dir.join("app.previous.log")).unwrap();
    for (name, text) in [("app.log", &this), ("app.previous.log", &previous)] {
        assert!(
            text.len() <= 512,
            "{name} holds {} bytes: {text}",
            text.len()
        );
    }
    let kept: Vec<usize> = previous
        .lines()
        .chain(this.lines())
        .map(|line| line.strip_prefix("line ").unwrap().parse().unwrap())
        .collect();
    let oldest_kept = kept[0];
    assert!(
        oldest_kept > 0,
        "the oldest lines were kept past the bound: {kept:?}"
    );
    let every_line_since: Vec<usize> = (oldest_kept..200).collect();
    assert_eq!(kept, every_line_since);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_line_the_shell_keeps_itself_stays_out_of_the_log() {
    let dir = fresh_dir("shell-lines");
    let launches = Launches::in_dir(&dir);
    let taken: Takes = |line| line.target() == "halo";
    let log = file_layer(launches.resume().unwrap(), taken);
    tracing::subscriber::with_default(tracing_subscriber::registry().with(log), || {
        tracing::info!(target: "halo", "listed");
        tracing::info!(target: "ducktape::app", "opened");
    });
    let held = std::fs::read_to_string(launches.path()).unwrap();
    assert!(
        held.contains("opened") && !held.contains("listed"),
        "{held}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
