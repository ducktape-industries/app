//! The chain as the node last told it: its height, and the node's whole answer. When it was last heard is
//! in wall seconds (`notify::wall()`), so the open node menu ages it from its own clock. Written by
//! `Session` from the node's heads and its status answers.
use gpui_kit::Context;

#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    /// The node's height; -1 until one answered.
    pub height: i64,
    pub node: Option<crate::backend::NodeStatus>,
    /// The wall second the node last answered, however long the height
    /// stood: taken without a notify, since it moves on every answered
    /// poll and only an open node menu's own clock reads it.
    pub heard: i64,
}

impl Default for Chain {
    /// No node answered yet.
    fn default() -> Self {
        Self {
            height: -1,
            node: None,
            heard: 0,
        }
    }
}

impl Chain {
    /// Takes `next`; notifies only when the height or the node's answer
    /// moved. `true` when it notified.
    pub fn set(&mut self, next: Chain, cx: &mut Context<Self>) -> bool {
        let moved = (self.height, &self.node) != (next.height, &next.node);
        *self = next;
        if moved {
            cx.notify();
        }
        moved
    }
}
