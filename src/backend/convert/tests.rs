//! The conversion service against identity's own schema.
use super::*;
use serde_json::json;

fn identity() -> Interface {
    interface_of("identity", &crate::backend::send::tests::identity_code()).unwrap()
}

#[test]
fn an_op_encodes_as_the_programs_own_bytes_and_one_that_does_not_fit_names_where() {
    let op = json!({"set_name": {"account": 12, "name": "chat"}});
    let bytes = op_bytes("identity", &identity(), &op).unwrap();
    let own = abi::encode(&identity::Op::SetName {
        account: 12,
        name: "chat".into(),
    });
    assert!(bytes == own, "identity's own bytes for the op");
    let short = json!({"set_name": {"account": 12}});
    let failure = op_bytes("identity", &identity(), &short).unwrap_err();
    assert!(
        failure.to_string().contains("field name is missing"),
        "{failure}"
    );
}

#[test]
fn code_with_no_schema_section_is_schemaless() {
    let failure = interface_of("identity", b"\0asm\x01\0\0\0").unwrap_err();
    assert!(
        matches!(&failure, Unconverted::Schemaless(program) if program == "identity"),
        "{failure:?}"
    );
}

#[test]
fn the_schema_answers_a_programs_index_one_op_or_refuses_one_it_has_not() {
    let code = crate::backend::send::tests::identity_code();
    let asked = |op: Option<&str>| {
        let op = op.map(str::to_owned);
        Ask::of(Some("identity".into()), op, None, None, None, None).unwrap()
    };
    let index = schema("identity", &code, asked(None)).unwrap();
    assert_eq!(index["program"], "identity");
    assert!(index["ops"].get("set_name").is_some(), "{index}");
    let one = schema("identity", &code, asked(Some("set_name"))).unwrap();
    assert!(one.get("shape").is_some(), "{one}");
    let none = schema("identity", &code, asked(Some("no_such_op"))).unwrap_err();
    assert!(matches!(none, Unconverted::Unasked(_)), "{none:?}");
}
