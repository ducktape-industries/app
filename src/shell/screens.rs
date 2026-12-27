//! Names as the shell shows them: a program's, by its row or, where the rail lists none, as
//! [`name_as_read`] says it, and an account name's initials. (screens_tests.rs pins
//! `screens::initials`; the file keeps its name until that test moves.)
use crate::runtime::{RailRow, name_as_read};

pub(super) fn program_name(rail: &[RailRow], program: &str) -> String {
    let row = rail.iter().find(|row| row.program == program);
    row.map_or_else(|| name_as_read(program), |row| row.label.clone())
}

pub(super) fn initials(name: &str) -> String {
    let letters: String = name
        .split_whitespace()
        .filter_map(|word| word.chars().find(|c| c.is_alphanumeric()))
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    match letters.is_empty() {
        true => "?".into(),
        false => letters,
    }
}
