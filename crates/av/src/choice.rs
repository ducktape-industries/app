//! What one view has said of the app's microphone and speaker, which every call shares: only a
//! device it had not named yet is the person's pick, so a call or a piece opened naming none, or
//! naming again what the view named before, leaves the choice as it stands.

type Id = Option<String>;

/// A change of the app's choice: each device left alone (`None`), or moved to one or back to the
/// system's own (`Some(None)`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pick {
    pub input: Option<Id>,
    pub output: Option<Id>,
}

/// The microphone and the speaker one view named last.
#[derive(Debug, Default)]
pub struct Named {
    input: Id,
    output: Id,
}

impl Named {
    /// A call or a piece the view opened, naming these.
    pub fn opened(&mut self, input: &Id, output: &Id) -> Pick {
        Pick {
            input: input.as_ref().and_then(|_| newly(&mut self.input, input)),
            output: self.opened_output(output).output,
        }
    }

    /// An open microphone of the view that names these now.
    pub fn moved(&mut self, input: &Id, output: &Id) -> Pick {
        Pick {
            input: newly(&mut self.input, input),
            output: newly(&mut self.output, output),
        }
    }

    /// A voice the view opened, naming this speaker.
    pub fn opened_output(&mut self, output: &Id) -> Pick {
        Pick {
            input: None,
            output: output
                .as_ref()
                .and_then(|_| newly(&mut self.output, output)),
        }
    }

    /// An open piece of the view that names this speaker now.
    pub fn moved_output(&mut self, output: &Id) -> Pick {
        Pick {
            input: None,
            output: newly(&mut self.output, output),
        }
    }
}

fn newly(named: &mut Id, now: &Id) -> Option<Id> {
    if named == now {
        return None;
    }
    named.clone_from(now);
    Some(now.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_picks_a_device_once_and_gives_it_back_only_by_unnaming_it() {
        let headset: Id = Some("headset".into());
        let mut view = Named::default();
        assert_eq!(view.opened(&None, &None), Pick::default());
        let pick = view.opened(&headset, &headset);
        assert_eq!(pick.input, Some(headset.clone()));
        assert_eq!(pick.output, Some(headset.clone()));
        let joined = view.opened_output(&headset);
        assert_eq!(joined, Pick::default(), "one more voice of the same view");
        assert_eq!(view.opened_output(&None), Pick::default());
        assert_eq!(view.moved_output(&headset), Pick::default());
        assert_eq!(view.moved_output(&None).output, Some(None));
        assert_eq!(view.moved_output(&None), Pick::default());
        let system = view.moved(&None, &None);
        assert_eq!((system.input, system.output), (Some(None), None));
    }
}
