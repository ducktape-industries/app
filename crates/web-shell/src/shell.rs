//! Which shell a page starts: the phone's on a touch-first browser, else the desk; the desk too for a link that
//! carries a setup code, since only the desk founds a network.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Phone,
    Desk,
}

impl Shell {
    pub fn of(touch: bool, sets_up: bool) -> Self {
        match (touch, sets_up) {
            (true, false) => Self::Phone,
            (_, _) => Self::Desk,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Shell;

    #[test]
    fn a_setup_link_opens_where_a_network_is_founded_from_a_touch_screen_too() {
        assert_eq!(Shell::of(true, true), Shell::Desk);
        assert_eq!(Shell::of(false, true), Shell::Desk);
    }

    #[test]
    fn with_no_setup_link_a_touch_screen_gets_the_phone_and_a_pointer_the_desk() {
        assert_eq!(Shell::of(true, false), Shell::Phone);
        assert_eq!(Shell::of(false, false), Shell::Desk);
    }
}
