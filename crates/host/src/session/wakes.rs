//! Every network's rail woken as the roster or a seat moves, from whichever
//! thread moved it: the runtime's one changes channel, fanned out.
use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use gpui_kit::{Context, Task};

/// Each rail's wake.
pub struct Wakes {
    rails: Vec<UnboundedSender<()>>,
    _changes: Task<()>,
}

impl Wakes {
    pub fn new(mut changes: UnboundedReceiver<()>, cx: &mut Context<Self>) -> Self {
        let _changes = cx.spawn(async move |this, cx| {
            while changes.next().await.is_some() {
                while changes.try_recv().is_ok() {}
                let woke = this.update(cx, |this, _| {
                    this.rails.retain(|rail| rail.unbounded_send(()).is_ok())
                });
                if woke.is_err() {
                    break;
                }
            }
        });
        Self {
            rails: Vec::new(),
            _changes,
        }
    }

    pub fn wake(&mut self) -> UnboundedReceiver<()> {
        let (send, receive) = mpsc::unbounded();
        self.rails.push(send);
        receive
    }
}
