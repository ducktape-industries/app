//! Which program an id names on a network. A screen, an op and a link name a program by the id its code was
//! written as, and a network may run that code under another: renamed since, which the programs role says,
//! or put up under another name, which only the code says (`program::requires`). What a person has of a
//! program (its seats, its face, what its view kept) follows a rename alone (`Roster::current`), since any
//! code may state any id.
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    /// Each rename, the former id first.
    renames: Vec<(String, String)>,
    /// Each program listed, and the id its code was written as where it says one.
    listed: Vec<(String, Option<String>)>,
}

impl Names {
    pub(super) fn new(
        renames: Vec<(String, String)>,
        listed: Vec<(String, Option<String>)>,
    ) -> Self {
        Self { renames, listed }
    }

    /// The program `id` names for the view of `own`. A screen belongs to the program it came with, so the
    /// id that one was written as is its own, whatever else runs here under it.
    pub(super) fn asked_by<'a>(&'a self, own: &'a str, id: &'a str) -> &'a str {
        let is_its_own = (self.listed.iter())
            .any(|(program, written_as)| program == own && written_as.as_deref() == Some(id));
        match is_its_own {
            true => own,
            false => self.named(id),
        }
    }

    /// The program listed under `id`, now or before a rename; where none is, the one program whose code was
    /// written as it. Two that were name neither.
    pub(super) fn named<'a>(&'a self, id: &'a str) -> &'a str {
        let current = (self.renames.iter())
            .find(|(from, _)| from == id)
            .map_or(id, |(_, to)| to);
        if self.listed.iter().any(|(program, _)| program == current) {
            return current;
        }
        let mut written = (self.listed.iter())
            .filter(|(_, written_as)| written_as.as_deref() == Some(id))
            .map(|(program, _)| program.as_str());
        match (written.next(), written.next()) {
            (Some(program), None) => program,
            _ => current,
        }
    }

    /// Every id that names a program running under another for the view of `own`, each with that one.
    pub(super) fn told_to(&self, own: &str) -> Vec<(String, String)> {
        let former = self.renames.iter().map(|(from, _)| from);
        let written = (self.listed.iter()).filter_map(|(_, written_as)| written_as.as_ref());
        let ids: BTreeSet<&String> = former.chain(written).collect();
        (ids.into_iter())
            .map(|id| (id.clone(), self.asked_by(own, id).to_owned()))
            .filter(|(id, runs_as)| id != runs_as)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORGE: &str = "ducktape-industries/forge";

    fn names(renames: &[(&str, &str)], listed: &[(&str, Option<&str>)]) -> Names {
        Names::new(
            (renames.iter())
                .map(|(from, to)| ((*from).into(), (*to).into()))
                .collect(),
            (listed.iter())
                .map(|(program, written_as)| ((*program).into(), written_as.map(str::to_owned)))
                .collect(),
        )
    }

    #[test]
    fn code_put_up_under_another_name_is_found_by_the_id_it_was_written_as() {
        let names = names(&[], &[("forge", Some(FORGE)), ("eden", None)]);
        assert_eq!(names.asked_by("forge", FORGE), "forge", "its own screen");
        assert_eq!(names.asked_by("eden", FORGE), "forge", "another's");
        assert_eq!(names.named(FORGE), "forge", "a link");
        assert_eq!(
            names.named("ducktape-industries/chat"),
            "ducktape-industries/chat"
        );
        assert_eq!(
            names.told_to("eden"),
            [(FORGE.to_owned(), "forge".to_owned())]
        );
    }

    #[test]
    fn a_program_of_that_very_name_goes_before_one_that_only_says_so() {
        let names = names(&[], &[(FORGE, Some(FORGE)), ("acme/forge", Some(FORGE))]);
        assert_eq!(names.named(FORGE), FORGE);
        assert_eq!(names.asked_by("ducktape-industries/task", FORGE), FORGE);
        assert_eq!(
            names.asked_by("acme/forge", FORGE),
            "acme/forge",
            "but each screen has its own"
        );
        assert_eq!(names.told_to(FORGE), []);
        assert_eq!(
            names.told_to("acme/forge"),
            [(FORGE.to_owned(), "acme/forge".to_owned())]
        );
    }

    #[test]
    fn two_that_say_one_id_name_neither_for_anyone_else() {
        let names = names(&[], &[("a/forge", Some(FORGE)), ("b/forge", Some(FORGE))]);
        assert_eq!(names.named(FORGE), FORGE);
        assert_eq!(names.asked_by("b/forge", FORGE), "b/forge");
    }

    #[test]
    fn a_rename_leads_on_whatever_the_code_says() {
        let names = names(
            &[
                ("forge", FORGE),
                ("crosspond", "ducktape-industries/crosspond"),
            ],
            &[
                (FORGE, Some(FORGE)),
                ("ducktape-industries/crosspond", Some("crosspond")),
            ],
        );
        assert_eq!(names.named("forge"), FORGE);
        assert_eq!(names.named("crosspond"), "ducktape-industries/crosspond");
        let told = |from: &str, to: &str| (from.to_owned(), to.to_owned());
        assert_eq!(
            names.told_to(FORGE),
            [
                told("crosspond", "ducktape-industries/crosspond"),
                told("forge", FORGE)
            ],
        );
    }
}
