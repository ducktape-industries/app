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
