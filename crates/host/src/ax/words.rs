//! The words a window painted, each with whether a node says it where it stands (AX-125). A word no
//! node says is one a screen reader passes by, and nothing in the tree alone tells of it. A window
//! keeps what it painted in tests only, so the door does not ask this.
use super::audit::Painted;
use super::tree::in_window;
use crate::a11y::{AX_LEAVING, SAID_OTHERWISE};
use gpui_kit::accesskit::{Affine, Node, NodeId, Point, Rect, TreeUpdate};
use gpui_kit::{Bounds, Pixels, Window};
use std::collections::HashMap;

/// Ends the words of what asks more before it acts. It is a sign to the eye: nobody says it.
const STEP_TO_COME: char = '…';

struct Said {
    at: Rect,
    words: Vec<String>,
    /// The least and the most a slider or a stepper goes to: its scale's numbers are its to say.
    scale: Option<[f64; 2]>,
}

impl Said {
    fn says(&self, words: &str) -> bool {
        let of_the_scale = self.scale.zip(words.parse::<f64>().ok());
        self.words.iter().any(|said| said.contains(words))
            || of_the_scale.is_some_and(|([least, most], number)| (least..=most).contains(&number))
    }
}

pub(super) fn painted(update: Option<&TreeUpdate>, window: &Window) -> Vec<Painted> {
    let Some(update) = update else {
        return Vec::new();
    };
    let (said, leaving) = said(update);
    let scale = f64::from(window.scale_factor());
    let otherwise: Vec<Bounds<Pixels>> = window.drawn_as(SAID_OTHERWISE).collect();
    let is_short = |at: Bounds<Pixels>| otherwise.iter().any(|it| it.contains(&at.center()));
    let is_leaving = |at: Bounds<Pixels>| {
        let at = at.center();
        let at = Point::new(f64::from(at.x) * scale, f64::from(at.y) * scale);
        leaving.iter().any(|it| it.contains(at))
    };
    window
        .painted_words()
        .filter(|(words, _)| words.chars().any(char::is_alphanumeric))
        .filter(|(_, at)| !is_short(*at) && !is_leaving(*at))
        .map(|(words, bounds)| {
            let (at, sought) = (scaled(bounds, scale), plain(words));
            let sought = sought.trim_end_matches(STEP_TO_COME);
            let says = |node: &Said| overlaps(node.at, at) && node.says(sought);
            Painted {
                said: said.iter().any(says),
                words: words.to_string(),
                at: [at.x0, at.y0, at.x1, at.y1].map(|edge| (edge / scale).round() as i32),
            }
        })
        .collect()
}

/// What each node says, and where what is leaving is still drawn.
fn said(update: &TreeUpdate) -> (Vec<Said>, Vec<Rect>) {
    let nodes: HashMap<NodeId, &Node> = update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let root = update.tree.as_ref().map_or(NodeId(0), |tree| tree.root);
    let mut left = vec![(root, Affine::IDENTITY)];
    let (mut said, mut leaving) = (Vec::new(), Vec::new());
    while let Some((id, inherited)) = left.pop() {
        let Some(node) = nodes.get(&id) else {
            continue;
        };
        let (transform, at) = in_window(node, inherited);
        if node.class_name() == Some(AX_LEAVING) {
            leaving.extend(at);
        }
        if node.is_hidden() {
            continue;
        }
        left.extend(node.children().iter().map(|child| (*child, transform)));
        let words = [
            node.label(),
            node.value(),
            node.description(),
            node.placeholder(),
        ];
        said.extend(at.map(|at| {
            Said {
                at,
                words: words.into_iter().flatten().map(plain).collect(),
                scale: node
                    .min_numeric_value()
                    .zip(node.max_numeric_value())
                    .map(|(least, most)| [least, most]),
            }
        }));
    }
    (said, leaving)
}

fn plain(words: &str) -> String {
    let words: Vec<&str> = words.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

fn scaled(bounds: Bounds<Pixels>, scale: f64) -> Rect {
    let edge = |edge: Pixels| f64::from(edge) * scale;
    Rect {
        x0: edge(bounds.left()),
        y0: edge(bounds.top()),
        x1: edge(bounds.right()),
        y1: edge(bounds.bottom()),
    }
}

fn overlaps(one: Rect, other: Rect) -> bool {
    let beside = one.x1 <= other.x0 || other.x1 <= one.x0;
    let above = one.y1 <= other.y0 || other.y1 <= one.y0;
    !beside && !above
}
