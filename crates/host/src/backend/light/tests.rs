use abi::BlobId;
use light::StateProof;

use super::*;

fn entry(name: &str, code: u8) -> Program {
    Program {
        name: name.into(),
        code: BlobId::Sha256([code; 32]),
        bare: false,
    }
}

fn written(value: Vec<u8>) -> Found {
    Found::Written {
        value,
        proof: StateProof {
            location: 1,
            proof: Vec::new(),
        },
    }
}

fn asked(name: &str, before: Option<u64>) -> Asked {
    Asked {
        key: key_of(&entry(name, 0)),
        value: None,
        before,
    }
}

fn proven(name: &str, found: Found) -> Proven {
    Proven {
        key: key_of(&entry(name, 0)),
        found,
    }
}

#[test]
fn a_roster_entry_is_keyed_as_the_programs_role_keeps_it() {
    assert_eq!(key_of(&entry("chat", 1)), b"p/chat\0\0".to_vec());
    let view = Program {
        bare: true,
        ..entry("duck/board", 1)
    };
    assert_eq!(key_of(&view), b"v/duck/board\0\0".to_vec());
    assert_eq!(key_of(&entry("a\0b", 1)), b"p/a\0\xffb\0\0".to_vec());
}

#[test]
fn a_proven_row_reads_back_as_its_roster_entry() {
    let written = Entry {
        program: "chat".into(),
        code: BlobId::Sha256([7; 32]),
        params: vec![1, 2],
    };
    let read = program_of(b"p/chat\0\0", &abi::encode(&written)).unwrap();
    assert_eq!(read, entry("chat", 7));
    let view = View {
        name: "duck/board".into(),
        view: BlobId::Sha256([9; 32]),
    };
    let read = program_of(b"v/duck/board\0\0", &abi::encode(&view)).unwrap();
    assert!(read.bare);
    assert_eq!(read.code, BlobId::Sha256([9; 32]));
}

#[test]
fn a_row_proven_under_another_programs_key_is_refused() {
    let written = Entry {
        program: "files".into(),
        code: BlobId::Sha256([7; 32]),
        params: Vec::new(),
    };
    let read = program_of(b"p/chat\0\0", &abi::encode(&written));
    assert!(matches!(read, Err(Fetch::Refused(_))), "{read:?}");
}

#[test]
fn the_roster_is_the_written_rows_and_a_row_not_at_the_close_is_left_out() {
    let chat = Entry {
        program: "chat".into(),
        code: BlobId::Sha256([7; 32]),
        params: Vec::new(),
    };
    let rows = [
        proven("chat", written(abi::encode(&chat))),
        proven("files", Found::Absent),
    ];
    let Sorted { programs, again } =
        sorted(vec![asked("chat", None), asked("files", None)], &rows).unwrap();
    assert_eq!(programs, vec![entry("chat", 7)]);
    assert!(again.is_empty());
}

#[test]
fn a_row_sent_back_is_asked_again_from_where_the_node_stopped() {
    let rows = [proven("chat", Found::Before(40))];
    let Sorted { programs, again } = sorted(vec![asked("chat", Some(90))], &rows).unwrap();
    assert!(programs.is_empty());
    assert_eq!(again, vec![asked("chat", Some(40))]);
}

#[test]
fn a_row_sent_back_no_earlier_than_it_was_asked_is_refused() {
    for end in [90, 120] {
        let rows = [proven("chat", Found::Before(end))];
        let refused = sorted(vec![asked("chat", Some(90))], &rows);
        assert!(matches!(refused, Err(Fetch::Refused(_))), "{end}");
    }
}

#[test]
fn a_host_with_no_trust_keeps_the_roster_the_node_gave() {
    let client = RpcClient::new("http://127.0.0.1:9".to_owned());
    let roster = vec![entry("chat", 1)];
    let kept = futures::executor::block_on(super::proven(&client, roster.clone())).unwrap();
    assert_eq!(kept, roster);
}
