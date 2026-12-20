//! What every shell entity is built from: a value whose one write compares
//! first, a value the top derives from exactly the entities its derive reads,
//! the handle a view reads an entity through, and how an entity runs work on the kernel's runtime.
use gpui_kit::{App, Context, Entity, EntityId, Global, Subscription};
use std::any::TypeId;
use std::cell::RefCell;
use std::future::Future;

/// A shared value. Its one write compares first: setting an equal value
/// notifies no observer, so a write that moves nothing draws nothing. The
/// entity notified is whichever holds it: the slice itself, or a shell's
/// own entity wrapping one (the desktop's `Desk`).
pub struct Slice<T: PartialEq>(T);

impl<T: PartialEq + 'static> Slice<T> {
    pub fn new(value: T) -> Self {
        Self(value)
    }

    pub fn get(&self) -> &T {
        &self.0
    }

    /// Takes `value` and notifies when it differs from the one held;
    /// `true` when it did.
    pub fn set<E: 'static>(&mut self, value: T, cx: &mut Context<E>) -> bool {
        if self.0 == value {
            return false;
        }
        self.0 = value;
        cx.notify();
        true
    }

    /// A field-wise edit, compared as a whole once `edit` has run.
    pub fn edit<E: 'static>(&mut self, edit: impl FnOnce(&mut T), cx: &mut Context<E>) -> bool
    where
        T: Clone,
    {
        edit_compared(&mut self.0, edit, cx)
    }
}

/// Runs `edit` on a copy of `value` and keeps the copy when it differs:
/// `true`, and a notify of the entity, when it did. A `Slice`'s value and
/// the state `Session` and `Account` hold are written through it.
pub fn edit_compared<T: Clone + PartialEq, E: 'static>(
    value: &mut T,
    edit: impl FnOnce(&mut T),
    cx: &mut Context<E>,
) -> bool {
    let mut next = value.clone();
    edit(&mut next);
    if next == *value {
        return false;
    }
    *value = next;
    cx.notify();
    true
}

type Follow = Box<dyn FnOnce(&mut App, Box<dyn Fn(&mut App)>) -> Subscription>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Followed {
    Entity(EntityId),
    Global(TypeId),
}

/// What a derive reads entities through: each entity it reads is one its slice follows, so what a
/// slice reads and what it follows are one list, made again by every derive.
pub struct Reads<'a> {
    app: &'a App,
    read: RefCell<Vec<(Followed, Follow)>>,
}

impl<'a> Reads<'a> {
    pub fn read<E: 'static>(&self, entity: &Entity<E>) -> &'a E {
        let followed = entity.clone();
        self.follow(Followed::Entity(entity.entity_id()), move || {
            Box::new(move |cx, moved| cx.observe(&followed, move |_, cx| moved(cx)))
        });
        entity.read(self.app)
    }

    pub fn global<G: Global>(&self) -> Option<&'a G> {
        self.follow(Followed::Global(TypeId::of::<G>()), || {
            Box::new(|cx, moved| cx.observe_global::<G>(move |cx| moved(cx)))
        });
        self.app.try_global::<G>()
    }

    fn follow(&self, id: Followed, follow: impl FnOnce() -> Follow) {
        let mut read = self.read.borrow_mut();
        if read.iter().all(|(seen, _)| *seen != id) {
            read.push((id, follow()));
        }
    }
}

/// A slice of the top's state that one view draws: derived again whenever an entity its last
/// derive read moves, following exactly those, and notifying only when it differs.
pub struct Derived<T: PartialEq + 'static> {
    value: T,
    derive: Box<dyn Fn(&Reads) -> T>,
    following: Vec<(Followed, Subscription)>,
}

impl<T: PartialEq + 'static> Derived<T> {
    pub fn new(derive: impl Fn(&Reads) -> T + 'static, cx: &mut Context<Self>) -> Self {
        let (value, read) = derived(&derive, cx);
        let mut this = Self {
            value,
            derive: Box::new(derive),
            following: Vec::new(),
        };
        this.follow(read, cx);
        this
    }

    pub fn get(&self) -> &T {
        &self.value
    }

    pub fn derive_again(&mut self, cx: &mut Context<Self>) -> bool {
        let (next, read) = derived(&self.derive, cx);
        self.follow(read, cx);
        if next == self.value {
            return false;
        }
        self.value = next;
        cx.notify();
        true
    }

    fn follow(&mut self, read: Vec<(Followed, Follow)>, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let mut was = std::mem::take(&mut self.following);
        for (id, follow) in read {
            let following = match was.iter().position(|(followed, _)| *followed == id) {
                Some(at) => was.swap_remove(at).1,
                None => {
                    let this = this.clone();
                    let moved: Box<dyn Fn(&mut App)> = Box::new(move |cx| {
                        let _ = this.update(cx, |derived, cx| derived.derive_again(cx));
                    });
                    follow(cx, moved)
                }
            };
            self.following.push((id, following));
        }
    }
}

pub fn read_once<T>(derive: impl Fn(&Reads) -> T, cx: &App) -> T {
    derived(&derive, cx).0
}

fn derived<T>(derive: &dyn Fn(&Reads) -> T, cx: &App) -> (T, Vec<(Followed, Follow)>) {
    let reads = Reads {
        app: cx,
        read: RefCell::new(Vec::new()),
    };
    let value = derive(&reads);
    (value, reads.read.into_inner())
}

/// A view's handle on an entity it reads. Making one subscribes the view,
/// so a notify of the entity re-renders it: a cached view that reads an
/// entity without observing it is drawn stale. A view holds these, never a
/// bare `Entity`.
pub struct Observed<T: 'static> {
    entity: Entity<T>,
    _observing: Subscription,
}

impl<T: 'static> Observed<T> {
    pub fn new<V: 'static>(entity: &Entity<T>, cx: &mut Context<V>) -> Self {
        Self {
            entity: entity.clone(),
            _observing: cx.observe(entity, |_, _, cx| cx.notify()),
        }
    }

    pub fn read<'a>(&self, cx: &'a App) -> &'a T {
        self.entity.read(cx)
    }

    /// The handle itself, for a write the view owns (a measurement it
    /// commits after the frame).
    pub fn entity(&self) -> &Entity<T> {
        &self.entity
    }
}

/// Polls and drops `work` with the views kernel's tokio runtime entered: its timers
/// and sockets need the runtime, and the window thread is not one of its
/// threads.
pub async fn on_runtime<R>(work: impl Future<Output = R>) -> R {
    rt::task::entered(work).await
}

/// Runs `work` on the window thread inside the kernel's runtime
/// (`on_runtime`), then hands its output to `land` on the entity.
/// Dropping the task drops the work; an entity already gone takes nothing.
pub fn spawn_on_runtime<E: 'static, R: 'static>(
    cx: &mut Context<E>,
    work: impl Future<Output = R> + 'static,
    land: impl FnOnce(&mut E, R, &mut Context<E>) + 'static,
) -> gpui_kit::Task<()> {
    cx.spawn(async move |this, cx| {
        let output = on_runtime(work).await;
        let _ = this.update(cx, |this, cx| land(this, output, cx));
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::notifies;
    use gpui_kit::{AppContext as _, TestAppContext};

    #[gpui_kit::test]
    fn an_equal_value_notifies_nothing_and_a_changed_one_once(cx: &mut TestAppContext) {
        let slice = cx.new(|_| Slice::new(1));
        let (seen, _observing) = notifies(&slice, cx);
        assert!(!slice.update(cx, |slice, cx| slice.set(1, cx)));
        assert_eq!(seen.get(), 0, "an equal value notified");
        assert!(slice.update(cx, |slice, cx| slice.set(2, cx)));
        assert_eq!(seen.get(), 1, "a changed value did not notify once");
        assert!(!slice.update(cx, |slice, cx| slice.edit(|value| *value *= 1, cx)));
        assert_eq!(seen.get(), 1, "an edit that changed nothing notified");
        assert!(slice.update(cx, |slice, cx| slice.edit(|value| *value += 1, cx)));
        assert_eq!(
            seen.get(),
            2,
            "an edit that changed the value did not notify once"
        );
        assert_eq!(slice.read_with(cx, |slice, _| *slice.get()), 3);
    }

    #[gpui_kit::test]
    fn a_derived_slice_notifies_only_when_what_it_derives_moves(cx: &mut TestAppContext) {
        let (tens, ones) = (cx.new(|_| Slice::new(1u32)), cx.new(|_| Slice::new(7u32)));
        let derived = {
            let (tens, ones) = (tens.clone(), ones.clone());
            cx.new(|cx| {
                Derived::new(
                    move |reads| (*reads.read(&tens).get() > 0, *reads.read(&ones).get() % 2),
                    cx,
                )
            })
        };
        let (seen, _observing) = notifies(&derived, cx);
        tens.update(cx, |tens, cx| tens.set(5, cx));
        ones.update(cx, |ones, cx| ones.set(9, cx));
        assert_eq!(
            seen.get(),
            0,
            "a source moved and the derived value did not, yet it notified"
        );
        ones.update(cx, |ones, cx| ones.set(4, cx));
        assert_eq!(
            seen.get(),
            1,
            "the derived value moved and did not notify once"
        );
        assert_eq!(
            derived.read_with(cx, |derived, _| *derived.get()),
            (true, 0)
        );
        tens.update(cx, |tens, cx| tens.set(0, cx));
        assert_eq!(seen.get(), 2);
        assert_eq!(
            derived.read_with(cx, |derived, _| *derived.get()),
            (false, 0)
        );
    }

    #[gpui_kit::test]
    fn a_derived_slice_follows_exactly_what_its_last_derive_read(cx: &mut TestAppContext) {
        let which = cx.new(|_| Slice::new(true));
        let (left, right) = (cx.new(|_| Slice::new(1u32)), cx.new(|_| Slice::new(2u32)));
        let derived = {
            let (which, left, right) = (which.clone(), left.clone(), right.clone());
            cx.new(|cx| {
                Derived::new(
                    move |reads| match *reads.read(&which).get() {
                        true => *reads.read(&left).get(),
                        false => *reads.read(&right).get(),
                    },
                    cx,
                )
            })
        };
        let (seen, _observing) = notifies(&derived, cx);
        right.update(cx, |right, cx| right.set(3, cx));
        assert_eq!(seen.get(), 0, "a source the derive did not read moved it");
        which.update(cx, |which, cx| which.set(false, cx));
        assert_eq!(seen.get(), 1, "what it reads moved and it did not notify");
        assert_eq!(derived.read_with(cx, |derived, _| *derived.get()), 3);
        right.update(cx, |right, cx| right.set(4, cx));
        assert_eq!(seen.get(), 2, "a source it began to read is not followed");
        left.update(cx, |left, cx| left.set(9, cx));
        assert_eq!(
            seen.get(),
            2,
            "a source it no longer reads is still followed"
        );
        assert_eq!(derived.read_with(cx, |derived, _| *derived.get()), 4);
    }

    struct Reader(Observed<Slice<u8>>);

    #[gpui_kit::test]
    fn making_an_observed_subscribes_its_view(cx: &mut TestAppContext) {
        let slice = cx.new(|_| Slice::new(0));
        let reader = cx.new(|cx| Reader(Observed::new(&slice, cx)));
        let (seen, _observing) = notifies(&reader, cx);
        slice.update(cx, |slice, cx| slice.set(0, cx));
        assert_eq!(
            seen.get(),
            0,
            "the reader was told of a value that did not move"
        );
        slice.update(cx, |slice, cx| slice.set(7, cx));
        assert_eq!(seen.get(), 1, "the slice moved and its reader was not told");
        assert_eq!(
            reader.read_with(cx, |reader, cx| *reader.0.read(cx).get()),
            7
        );
    }

    #[gpui_kit::test]
    fn work_spawned_on_the_runtime_polls_inside_it(cx: &mut TestAppContext) {
        let slice = cx.new(|_| Slice::new(false));
        let _work = slice.update(cx, |_, cx| {
            spawn_on_runtime(
                cx,
                async { tokio::runtime::Handle::try_current().is_ok() },
                |slice, inside, cx| {
                    slice.set(inside, cx);
                },
            )
        });
        cx.run_until_parked();
        assert!(
            slice.read_with(cx, |slice, _| *slice.get()),
            "the work ran outside the kernel's runtime"
        );
    }
}
