//! What a founding has made so far, in the well beside it: the figure becomes each thing in turn, over their names.

use super::super::super::figure::Figure;
use super::super::super::ink::*;
use super::walk::{Kind, Made};
use crate::a11y::Control as _;
use ducktape_host::locale::Tongue;
use gpui_kit::*;
use std::time::Duration;

pub(super) const ROOM_FOR_NAMES: f32 = 100.;

const A_NAME_COMES: Duration = Duration::from_millis(300);

pub(super) fn figures(made: &[Made], opens: bool) -> Vec<Figure> {
    let mut agents = 0;
    let mut stands = Figure::Roll;
    let becomes = made.iter().map(|made| {
        stands = match made.kind {
            Some(Kind::Computer) => Figure::Computer,
            Some(Kind::Network) => Figure::Pond,
            Some(Kind::Person) => Figure::Duck,
            Some(Kind::Agent) => {
                agents += 1;
                Figure::followed(agents)
            }
            Some(Kind::Room) => Figure::Room,
            Some(Kind::Message) => Figure::Message,
            None => stands,
        };
        stands
    });
    let begins = std::iter::once(Figure::Roll);
    begins
        .chain(becomes)
        .chain(opens.then_some(Figure::Duck))
        .collect()
}

pub(super) fn names(made: &[Made], at: usize, ink: &Ink, t: Tongue) -> Option<AnyElement> {
    if made.is_empty() {
        return None;
    }
    let comes = || Animation::new(A_NAME_COMES).with_easing(ease_out_quint());
    let name = |(nth, one): &(usize, &Made)| {
        let opens_with_the_duck = at > made.len();
        let lit = opens_with_the_duck || at == nth + 1;
        sans(600, 14.)
            .max_w_full()
            .truncate()
            .line_height(relative(1.4))
            .text_color(if lit { ink.ink } else { ink.muted })
            .child(words(("made", *nth), one.name.clone()))
            .with_animation(("made/comes", *nth), comes(), |name, now| name.opacity(now))
    };
    let numbered: Vec<(usize, &Made)> = made.iter().enumerate().collect();
    let lines = numbered.chunk_by(|(_, a), (_, b)| a.kind == b.kind);
    let lines = lines.map(|line| {
        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_wrap()
            .gap_x(px(10.))
            .children(line.iter().map(name))
    });
    let names = div()
        .id("made")
        .control(Role::Group, say!(t, made_so_far))
        .absolute()
        .inset_0()
        .overflow_hidden()
        .px(px(18.))
        .pb(px(16.))
        .flex()
        .flex_col()
        .justify_end()
        .children(lines);
    Some(deferred(names).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::{Figure, Kind, Made, figures};
    use ducktape_host::locale::Words;

    fn made(kinds: &[Option<Kind>]) -> Vec<Made> {
        let made = |kind: &Option<Kind>| Made {
            kind: *kind,
            name: Words::as_is("a name"),
        };
        kinds.iter().map(made).collect()
    }

    #[test]
    fn everything_made_has_its_figure_and_the_duck_ends_it() {
        use Kind::{Agent, Computer, Message, Network, Person, Room};
        let team = [
            Computer, Network, Person, Agent, Agent, Agent, Agent, Room, Message,
        ];
        let team = team.map(Some);
        let drawn = [
            Figure::Roll,
            Figure::Computer,
            Figure::Pond,
            Figure::Duck,
            Figure::DuckAndOne,
            Figure::DuckAndTwo,
            Figure::DuckAndThree,
            Figure::DuckAndThree,
            Figure::Room,
            Figure::Message,
            Figure::Duck,
        ];
        assert_eq!(figures(&made(&team), true), drawn);
        assert_eq!(figures(&made(&team[..2]), false), drawn[..3]);
        assert_eq!(figures(&[], false), [Figure::Roll]);
        let unknown = [Some(Computer), None, Some(Room), None];
        let stands = [
            Figure::Roll,
            Figure::Computer,
            Figure::Computer,
            Figure::Room,
            Figure::Room,
        ];
        assert_eq!(figures(&made(&unknown), false), stands);
    }
}
