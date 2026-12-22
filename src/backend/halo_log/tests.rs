use super::*;

impl Kept {
    fn kept(&self) -> Range<u64> {
        let files = self.files();
        let oldest = files.previous.as_ref().unwrap_or(&files.this);
        oldest.places.start..files.this.places.end
    }
}

fn line(n: i64) -> HaloLine {
    HaloLine {
        at: n,
        level: tracing::Level::WARN,
        target: "halo::light".to_owned(),
        message: "the halo's light node could not follow an epoch close".to_owned(),
        fields: vec![("epoch".to_owned(), n.to_string())],
    }
}

fn back_from(log: &Kept, mut place: u64) -> Vec<HaloLogLine> {
    let mut found = Vec::new();
    while place > log.kept().start {
        let read = log.before(place).unwrap();
        assert!(read.reached < place, "a read back stood still at {place}");
        place = read.reached;
        found.splice(0..0, read.lines);
    }
    found
}

fn on_from(log: &Kept, mut place: u64) -> Vec<HaloLogLine> {
    let mut found = Vec::new();
    while place < log.kept().end {
        let read = log.after(place).unwrap();
        assert!(read.reached > place, "a read on stood still at {place}");
        place = read.reached;
        found.extend(read.lines);
    }
    found
}

fn numbers(lines: &[HaloLogLine]) -> Vec<i64> {
    lines.iter().map(|it| it.line.at).collect()
}

#[test]
fn every_line_reads_back_whole_either_way_and_after_the_app_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    let launches = Launches::of(dir.path(), "halo");
    let log = Kept::open(&launches).unwrap();
    assert_eq!(log.kept(), 0..0);
    for n in 0..200 {
        log.write(line(n)).unwrap();
    }
    let all: Vec<i64> = (0..200).collect();
    let back = back_from(&log, log.kept().end);
    assert_eq!(numbers(&back), all);
    assert_eq!(back[7].line, line(7));
    assert_eq!(on_from(&log, 0), back);
    assert_eq!(numbers(&on_from(&log, back[150].place)), all[150..]);
    assert_eq!(numbers(&back_from(&log, back[150].place)), all[..150]);

    let again = Kept::open(&launches).unwrap();
    again.write(line(200)).unwrap();
    assert_eq!(numbers(&back_from(&again, again.kept().end)).len(), 201);
}

#[test]
fn a_place_names_the_same_line_after_the_file_turns_over_and_until_it_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let launches = Launches::bounded(dir.path(), "halo", 2_000);
    let log = Kept::open(&launches).unwrap();
    log.write(line(0)).unwrap();
    let first = log.after(0).unwrap().lines[0].clone();
    let mut n = 0;
    while log.files().previous.is_none() {
        n += 1;
        log.write(line(n)).unwrap();
    }
    assert_eq!(log.after(first.place).unwrap().lines[0], first);
    let whole: Vec<i64> = (0..=n).collect();
    assert_eq!(numbers(&back_from(&log, log.kept().end)), whole);
    while log.kept().start == 0 {
        n += 1;
        log.write(line(n)).unwrap();
    }
    let kept = numbers(&back_from(&log, log.kept().end));
    assert_eq!(kept.last(), Some(&n));
    assert!(kept[0] > 0);
    assert_eq!(numbers(&on_from(&log, first.place)), kept);
    assert_eq!(log.before(log.kept().start).unwrap().lines, Vec::new());
}

#[test]
fn a_line_longer_than_one_read_comes_whole_and_one_that_does_not_read_is_passed_over() {
    let dir = tempfile::tempdir().unwrap();
    let log = Kept::open(&Launches::of(dir.path(), "halo")).unwrap();
    log.write(line(0)).unwrap();
    let long = HaloLine {
        message: "x".repeat(3 * READ as usize),
        ..line(1)
    };
    log.write(long.clone()).unwrap();
    log.files().write(b"{\"at\":2,\"lev\n").unwrap();
    log.write(line(3)).unwrap();
    let back = back_from(&log, log.kept().end);
    assert_eq!(numbers(&back), [0, 1, 3]);
    assert_eq!(back[1].line, long);
    assert_eq!(on_from(&log, 0), back);
}

#[test]
fn whoever_hears_it_hears_where_it_ends_now() {
    let dir = tempfile::tempdir().unwrap();
    let log = Kept::open(&Launches::of(dir.path(), "halo")).unwrap();
    let mut grows = log.grows();
    assert!(!grows.has_changed().unwrap());
    log.write(line(0)).unwrap();
    log.write(line(1)).unwrap();
    assert!(grows.has_changed().unwrap());
    assert_eq!(*grows.borrow_and_update(), log.kept().end);
    assert!(!grows.has_changed().unwrap());
}
