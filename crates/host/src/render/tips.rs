//! A view's tooltip, drawn in its pane's portal while the window's pointer
//! router holds it open (`pointer.rs`): at the pointer, fitted to the pane.
//! Its content is a tree beside the view's own (`supplies.rs`), and what
//! happens in it happens in the view's: a click in a tooltip is the person's.
use super::*;
use gpui_kit::{Anchor, Edges, Subscription};

pub(super) struct Tip {
    request: u32,
    character_index: Option<u32>,
    at: Point<Pixels>,
    drawn: Option<Drawing>,
}

struct Drawing {
    content: Arc<wire::Node>,
    tree: Entity<ViewTree>,
    _said: [Subscription; 5],
}

impl Tip {
    pub(super) fn tree(&self) -> Option<&Entity<ViewTree>> {
        self.drawn.as_ref().map(|drawn| &drawn.tree)
    }
}

impl ViewTree {
    pub(super) fn tip_show(
        &mut self,
        request: u32,
        character_index: Option<u32>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.tip = Some(Tip {
            request,
            character_index,
            at,
            drawn: None,
        });
        cx.emit(wire::Event::TooltipRequest {
            request,
            character_index,
        });
        cx.notify();
    }

    pub(super) fn tip_hide(&mut self, cx: &mut Context<Self>) {
        if self.tip.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn tip_shows(&self) -> bool {
        let Some(tip) = &self.tip else {
            return false;
        };
        (self.tooltips.get(&tip.request)).is_some_and(|held| {
            tip.character_index.is_none() || held.character_index == tip.character_index
        })
    }

    pub(super) fn tip_element(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.tip_shows() {
            return None;
        }
        let tree = self.tip_tree(cx)?;
        let tip = self.tip.as_ref()?;
        let surface = super::pointer::surface(cx.entity_id(), tree.into_any_element());
        Some(
            super::anchored::Fitted {
                children: vec![surface],
                anchor: Anchor::TopLeft,
                position: Some(tip.at + point(px(1.), px(1.))),
                local: false,
                offset: Point::default(),
                margin: Edges {
                    bottom: self.home_bar(),
                    ..Edges::default()
                },
                base: None,
                shown: None,
            }
            .into_any_element(),
        )
    }

    /// The tree its content is drawn in, built anew for new content.
    fn tip_tree(&mut self, cx: &mut Context<Self>) -> Option<Entity<ViewTree>> {
        let tip = self.tip.as_ref()?;
        let held = self.tooltips.get(&tip.request)?;
        let drawn = (tip.drawn.as_ref()).filter(|drawn| Arc::ptr_eq(&drawn.content, &held.content));
        if let Some(drawn) = drawn {
            return Some(drawn.tree.clone());
        }
        let content = held.content.clone();
        let mut tree = self.beside(Tree::of((*content).clone(), held.styles.wire().clone()));
        tree.layer = None;
        let tree = cx.new(|_| tree);
        self.tip.as_mut()?.drawn = Some(Drawing {
            content,
            tree: tree.clone(),
            _said: [
                Self::says_what::<wire::Event>(&tree, cx),
                Self::says_what::<web::Opened>(&tree, cx),
                Self::says_what::<web::OpenArtifact>(&tree, cx),
                Self::says_what::<Dropped>(&tree, cx),
                Self::says_what::<InputTaken>(&tree, cx),
            ],
        });
        Some(tree)
    }

    fn says_what<E: Clone + 'static>(tip: &Entity<Self>, cx: &mut Context<Self>) -> Subscription
    where
        Self: EventEmitter<E>,
    {
        cx.subscribe(tip, |this, tip, said: &E, cx| {
            let tip = tip.read(cx);
            if let Some(at) = tip.take_activation() {
                this.activation.set(Some(at));
                this.held.set(tip.take_held());
                this.gives.set(this.gives.get().and(tip.take_gives()));
            }
            cx.emit(said.clone());
        })
    }
}
