//! What a person takes hold of and carries. A press on something that says its address (`Lifts`)
//! lifts it once the pointer moves away, and the window's `Hand` has it until it is let go or put
//! back. Which addresses it takes, where it may be let go and what is drawn meanwhile are the
//! window's own: a window with no hand carries nothing. A view that moves rows by the pointer
//! itself (`Mark::Follows`) keeps them while the pointer is over the ground it follows it on.
use super::super::inputs::Engine;
use super::super::svg_limits::{GlyphSource, svg_glyph};
use super::*;
use gpui_kit::{Entity, EventEmitter};

/// As far as a press may stray and still be a press.
const STRAYS: f64 = 4.;

/// A press at `from` is no longer one with the pointer at `at`.
pub fn strays(from: Point<Pixels>, at: Point<Pixels>) -> bool {
    (at - from).magnitude() >= STRAYS
}

const LEFT_BEHIND: f32 = 0.32;
const WORDS: usize = 120;

/// What is carried: something the network names by its address, or something of the window's own,
/// by the number the window knows it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Load {
    Address(SharedString),
    Own(u64),
}

#[derive(Clone)]
pub struct Carried {
    pub load: Load,
    pub words: SharedString,
    pub at: Point<Pixels>,
    /// The pointer is where the view it came from moves it by itself.
    pub on_its_ground: bool,
    glyph: Option<GlyphSource>,
    source: ElementId,
    view: EntityId,
    stays_faint: bool,
}

impl Carried {
    /// The picture it is known by where it was, in the ink around it.
    pub fn glyph(&self, side: Pixels) -> Option<Div> {
        let unturned = wire::SvgTransformation {
            scale: [1., 1.],
            translate: [0., 0.],
            rotate: 0.,
        };
        let glyph = svg_glyph(self.glyph.clone()?, unturned);
        Some(div().size(side).flex_shrink_0().child(glyph))
    }
}

type Takes = Box<dyn Fn(&Load, &App) -> bool>;

/// What the person at a window has in hand.
pub struct Hand {
    takes: Takes,
    carried: Option<Carried>,
}

/// Something carried was let go where the pointer was.
pub struct LetGo(pub Carried);

impl EventEmitter<LetGo> for Hand {}

impl Hand {
    pub fn new(takes: impl Fn(&Load, &App) -> bool + 'static) -> Self {
        Self {
            takes: Box::new(takes),
            carried: None,
        }
    }

    pub fn carried(&self) -> Option<&Carried> {
        self.carried.as_ref()
    }

    /// What is carried goes back where it was, let go of nowhere.
    pub fn put_back(&mut self, cx: &mut Context<Self>) {
        self.leave(cx);
    }

    fn leave(&mut self, cx: &mut Context<Self>) -> Option<Carried> {
        let carried = self.carried.take()?;
        App::notify(cx, carried.view);
        cx.notify();
        Some(carried)
    }

    fn hear(&mut self, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Lift(carried) => {
                App::notify(cx, carried.view);
                self.carried = Some(*carried);
                cx.notify();
            }
            Step::Move(at, on_its_ground) => {
                if let Some(carried) = &mut self.carried {
                    (carried.at, carried.on_its_ground) = (at, on_its_ground);
                    cx.notify();
                }
            }
            Step::LetGo => {
                if let Some(carried) = self.leave(cx) {
                    cx.emit(LetGo(carried));
                }
            }
            Step::PutBack => self.put_back(cx),
        }
    }
}

pub(super) enum Step {
    Lift(Box<Carried>),
    Move(Point<Pixels>, bool),
    LetGo,
    PutBack,
}

/// What a press takes hold of: all of what it is drawn as, or a range of a text's.
#[derive(Clone)]
pub(in crate::render) struct Lift {
    pub(in crate::render) range: Option<Range<usize>>,
    pub(in crate::render) load: Load,
    pub(in crate::render) words: SharedString,
    pub(in crate::render) glyph: Option<GlyphSource>,
}

/// The text whose ranges are taken hold of, as it is laid out.
#[derive(Clone)]
pub(in crate::render) enum Laid {
    Text(TextLayout),
    Field(Engine),
}

impl Laid {
    fn character_at(&self, at: Point<Pixels>, cx: &App) -> Option<usize> {
        match self {
            Laid::Text(text) => text.index_for_position(at).ok(),
            Laid::Field(engine) => Some(engine.character_at(at, cx)),
        }
    }
}

/// What can be taken hold of in one node, and for a text's ranges its layout.
#[derive(Clone)]
pub(in crate::render) struct LiftSpec {
    pub(in crate::render) lifts: Rc<[Lift]>,
    pub(in crate::render) laid: Option<Laid>,
}

impl LiftSpec {
    /// The links marked in `text`, each taken hold of by its own words.
    pub(in crate::render) fn links(
        text: &str,
        marks: &[wire::TextMark],
        laid: impl FnOnce() -> Laid,
    ) -> Option<Self> {
        let links = marks.iter().filter_map(|mark| {
            let wire::Mark::Link(address) = &mark.mark else {
                return None;
            };
            let range = mark.range.start as usize..mark.range.end as usize;
            let words = text.get(range.clone())?.to_owned();
            Some(Lift {
                range: Some(range),
                load: Load::Address(address.clone().into()),
                words: words.into(),
                glyph: None,
            })
        });
        let lifts: Rc<[Lift]> = links.collect();
        (!lifts.is_empty()).then(|| Self {
            lifts,
            laid: Some(laid()),
        })
    }
}

pub(super) struct Source {
    id: ElementId,
    view: EntityId,
    spec: LiftSpec,
    before_what_it_holds: Hitbox,
    hitbox: Hitbox,
}

impl Source {
    fn lift_at(&self, at: Point<Pixels>, cx: &App) -> Option<&Lift> {
        let character = (self.spec.laid.as_ref()).and_then(|laid| laid.character_at(at, cx));
        self.spec.lifts.iter().find(|lift| match &lift.range {
            None => true,
            Some(range) => character.is_some_and(|at| range.contains(&at)),
        })
    }
}

/// What the press that just came takes hold of, if the window's hand takes it.
pub(super) fn pressed(
    router: &Rc<RefCell<Router>>,
    event: &MouseDownEvent,
    window: &Window,
    cx: &App,
) -> Option<Carried> {
    let hand = router.borrow().hand.as_ref()?.upgrade()?;
    let found = (event.click_count == 1).then(|| router.borrow_mut().lift_at(window, cx))??;
    (hand.read(cx).takes)(&found.load, cx).then_some(found)
}

pub(super) fn step(router: &Rc<RefCell<Router>>, step: Step, cx: &mut App) {
    let hand = (router.borrow().hand.as_ref()).and_then(WeakEntity::upgrade);
    if let Some(hand) = hand {
        hand.update(cx, |hand, cx| hand.hear(step, cx));
    }
}

impl Router {
    /// The innermost thing under the pointer that can be carried, unless what is drawn in it there
    /// takes the whole drag for its own.
    fn lift_at(&mut self, window: &Window, cx: &App) -> Option<Carried> {
        self.sources.retain(|source| source.strong_count() > 0);
        let at = window.mouse_position();
        let sources = self.sources.iter().filter_map(Weak::upgrade);
        let found = sources.filter_map(|source| {
            let source = source.borrow();
            let lift = (source.lift_at(at, cx)).filter(|_| source.hitbox.is_hovered(window))?;
            let carried = Carried {
                load: lift.load.clone(),
                words: lift.words.clone(),
                at,
                on_its_ground: false,
                glyph: lift.glyph.clone(),
                source: source.id.clone(),
                view: source.view,
                stays_faint: lift.range.is_none(),
            };
            Some((
                window.hitbox_index(source.before_what_it_holds.id)?,
                carried,
            ))
        });
        let (order, carried) = found.max_by_key(|(order, _)| *order)?;
        let drags_inside_it = self.regions().iter().any(|region| {
            let region = region.borrow();
            let takes_drags = matches!(region.mark, Mark::Keeps | Mark::Follows);
            takes_drags
                && region.hitbox.is_hovered(window)
                && window.hitbox_index(region.hitbox.id) > Some(order)
        });
        (!drags_inside_it).then_some(carried)
    }

    /// The pointer is still on the ground where the view that drew what was pressed at `from` moves
    /// it by itself.
    fn on_its_ground(&mut self, from: Point<Pixels>, at: Point<Pixels>) -> bool {
        self.regions().iter().any(|region| {
            let region = region.borrow();
            let ground = visible(&region.hitbox);
            region.mark == Mark::Follows && ground.contains(&from) && ground.contains(&at)
        })
    }

    pub(super) fn carry(&mut self, at: Point<Pixels>, is_down: bool) -> Effects {
        let step = match self.gesture {
            _ if !is_down => return self.let_go(Step::PutBack),
            Gesture::Held { at: from, .. } if !strays(from, at) => None,
            Gesture::Held {
                at: from,
                in_a_field,
            } => {
                self.took = true;
                self.gesture = Gesture::Carrying { from, in_a_field };
                let on_its_ground = self.on_its_ground(from, at);
                let its_view_moves_it = self.on_its_ground(from, from);
                self.in_hand.take().map(|held| {
                    Step::Lift(Box::new(Carried {
                        at,
                        on_its_ground,
                        stays_faint: held.stays_faint && !its_view_moves_it,
                        ..held
                    }))
                })
            }
            Gesture::Carrying { from, .. } => Some(Step::Move(at, self.on_its_ground(from, at))),
            Gesture::Idle | Gesture::Selecting { .. } => None,
        };
        Effects {
            carry: step,
            claim: matches!(
                self.gesture,
                Gesture::Held {
                    in_a_field: true,
                    ..
                } | Gesture::Carrying {
                    in_a_field: true,
                    ..
                }
            ),
            ..Effects::default()
        }
    }

    pub(super) fn let_go(&mut self, step: Step) -> Effects {
        self.in_hand = None;
        let gesture = std::mem::take(&mut self.gesture);
        let carrying = matches!(gesture, Gesture::Carrying { .. });
        Effects {
            carry: carrying.then_some(step),
            ..Effects::default()
        }
    }
}

impl ViewTree {
    /// What a press on the node takes hold of, where it says its address.
    pub(in crate::render) fn lifts_of(&self, node: &wire::Node) -> Option<LiftSpec> {
        let interactivity = node.interactivity()?;
        let address = interactivity.resource.clone()?;
        let named = || interactivity.aria.label.as_ref().map(ToString::to_string);
        let words = words_of(node).or_else(named).unwrap_or_default();
        let lift = Lift {
            range: None,
            load: Load::Address(address),
            words: words.into(),
            glyph: self.glyph_of(node),
        };
        Some(LiftSpec {
            lifts: [lift].into(),
            laid: None,
        })
    }

    pub(in crate::render) fn lifting(
        &self,
        spec: LiftSpec,
        entered: bool,
        place: u64,
        child: AnyElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut hasher = std::hash::DefaultHasher::new();
        let key = NodeKey {
            tree: cx.entity_id(),
            path: self.authored_path.clone(),
            place: if entered { 0 } else { place },
        };
        key.hash(&mut hasher);
        Lifts {
            id: ElementId::NamedInteger("lifts".into(), hasher.finish()),
            spec,
            child,
        }
        .into_any_element()
    }
}

/// The words it is drawn with, one after another; a letter that stands for a face is none of them.
fn words_of(node: &wire::Node) -> Option<String> {
    fn gather(node: &wire::Node, words: &mut String) {
        let said = match node {
            wire::Node::Text(view_wire::TextNode { content, .. }) => Some(&**content),
            wire::Node::RichText { text, .. } => Some(&**text),
            _ => None,
        };
        let said = said.map(str::trim).unwrap_or_default();
        if said.chars().nth(1).is_some() {
            words.extend((!words.is_empty()).then_some(' '));
            words.extend(said.chars().take(WORDS));
        }
        let is_said = matches!(node, wire::Node::RichText { .. });
        for child in node.children().iter().filter(|_| !is_said) {
            if words.len() < WORDS {
                gather(child, words);
            }
        }
    }
    let mut words = String::new();
    gather(node, &mut words);
    (!words.is_empty()).then_some(words)
}

/// `child`, taken hold of by a press that moves away: the app's own way to what a view says with
/// its address.
pub fn lifts(
    id: impl Into<ElementId>,
    load: Load,
    words: impl Into<SharedString>,
    child: impl IntoElement,
) -> AnyElement {
    let lift = Lift {
        range: None,
        load,
        words: words.into(),
        glyph: None,
    };
    Lifts {
        id: id.into(),
        spec: LiftSpec {
            lifts: [lift].into(),
            laid: None,
        },
        child: child.into_any_element(),
    }
    .into_any_element()
}

struct Lifts {
    id: ElementId,
    spec: LiftSpec,
    child: AnyElement,
}

impl Lifts {
    fn is_carried(&self, window: &Window, cx: &App) -> bool {
        let hand = router(window, cx).and_then(|router| router.borrow().hand.as_ref()?.upgrade());
        let carried = hand.as_ref().and_then(|hand| hand.read(cx).carried());
        carried.is_some_and(|carried| carried.stays_faint && carried.source == self.id)
    }
}

impl Element for Lifts {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn moves_along(&self) -> bool {
        true
    }

    fn shows(&self) -> gpui_kit::Shows {
        gpui_kit::Shows::Nothing
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let router = router(window, cx).filter(|router| router.borrow().hand.is_some());
        let Some(router) = router else {
            self.child.prepaint(window, cx);
            return;
        };
        let begins = Bounds::new(bounds.origin, Default::default());
        let begins = window.insert_hitbox(begins, HitboxBehavior::Normal);
        self.child.prepaint(window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let view = window.current_view();
        let fresh = || Source {
            id: self.id.clone(),
            view,
            spec: self.spec.clone(),
            before_what_it_holds: begins.clone(),
            hitbox: hitbox.clone(),
        };
        let (source, new) = kept(self.id.clone(), window, fresh);
        *source.borrow_mut() = fresh();
        if new {
            router.borrow_mut().sources.push(Rc::downgrade(&source));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let faint = self.is_carried(window, cx).then_some(LEFT_BEHIND);
        window.with_element_opacity(faint, |window| self.child.paint(window, cx));
    }
}

/// The window's pointer router (`Layer`), with a hand to carry with.
pub fn with_a_hand(hand: &Entity<Hand>) -> Routing {
    Routing {
        selects: true,
        hand: Some(hand.downgrade()),
    }
}
