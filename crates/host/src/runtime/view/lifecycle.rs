use super::*;
use crate::backend::blobs::{Arrived, Blob};
use crate::contract::{Entries, Preparation};
use ducktape_locale::Phrase;
use noded_client::words;
use std::sync::atomic::{AtomicBool, Ordering};
use view_wire::methods::Method as _;

/// Where a replacement's state comes from: in hand (or none), or asked of the drawn view.
enum Handover {
    Has(Option<Vec<u8>>),
    Kept(Option<Vec<u8>>),
    Asked(async_channel::Receiver<Landed>),
}

/// What a view asks of the host that the host holds already, for this pane or for every view: who
/// reads here, what this app does, and what the view that embeds it hands it. A replacement is
/// answered these before its first tree is taken (`View::first_frame`).
const HELD_BY_THE_HOST: [&str; 4] = [
    wire::methods::HostSession::KIND,
    wire::methods::WatchKey::KIND,
    wire::methods::HostMethods::KIND,
    wire::methods::FramingGiven::KIND,
];

/// The host's facts a drawn view holds for its replacement (`View::ambient`).
pub struct Ambient {
    pub theme: Option<(bool, design::Look)>,
    pub touch: Option<bool>,
    pub in_card: bool,
    pub viewport: Option<(f32, f32, f32)>,
    pub locale: Option<Vec<String>>,
    pub chosen: Chosen,
    pub session: Option<Props>,
    pub key: Option<Vec<u8>>,
    pub framed: wire::methods::Framing,
}

impl View {
    /// The same view over another connection: the node subscriptions go on,
    /// opened on it, and the rest of the work started on the old one is
    /// retired (`kernel::reconnected`).
    pub fn reconnect(&mut self, connection: &Connection) {
        if self.connection.rev == connection.rev {
            return;
        }
        kernel::acts::reconnected(&self.connection.chain, self.instance);
        self.connection = connection.clone();
        self.clipboard = Default::default();
        kernel::reconnected(self, connection);
    }

    /// It asks over the connection its network has now, which may have come while it was made. A network whose node was
    /// let go has none, and the view's subscriptions wait on the old one for the next.
    pub fn goes_over(&mut self) {
        let now = self.connection.current();
        if now.client.is_some() {
            self.reconnect(&now);
        }
    }

    pub async fn load(
        program: &'static str,
        code: Option<(::abi::BlobId, bool)>,
        asked_of: &Connection,
        generation: u64,
        mounted: &Arc<Mutex<Mounted>>,
        timing: &mut LoadTiming,
        waits_for_code: &AtomicBool,
    ) -> Result<Loaded, Unloaded> {
        let before_any_candidate = |failure: Failure| Unloaded {
            hash: None,
            failure,
        };
        let logged = |hash: Option<&[u8; 32]>, state: &str, reason: &str| {
            log_source(program, hash, state, generation, reason);
        };
        let says = |manifest: Option<&str>| {
            let moved = lock(mounted).says(generation, program, asked_of, code, manifest);
            if let Some(network) = asked_of.on.get().filter(|_| moved) {
                network.faces.keep(asked_of);
            }
        };
        let instance = lock(mounted).instance;
        let for_this_load = || {
            let mut changed = lock(mounted).wake.subscribe();
            changed.mark_changed();
            let seat = Arc::downgrade(mounted);
            Preparation::Following(Box::pin(futures::stream::unfold(
                changed,
                move |mut changed| {
                    let seat = seat.clone();
                    async move {
                        changed.changed().await.ok()?;
                        let needed = seat.upgrade().is_some_and(|seat| {
                            let seat = lock(&seat);
                            seat.generation == generation && seat.instance != 0
                        });
                        Some((needed, changed))
                    }
                },
            )))
        };
        if let Some(path) = view_override(program) {
            let reason = format!("DUCKTAPE_VIEWS_DIR developer override: {}", path.display());
            logged(None, "Overridden", &reason);
            let shown = path.display().to_string();
            let bytes = Blob::from(std::fs::read(&path).map_err(|error| {
                before_any_candidate(Failure::Refused(words::failed_at(&shown, error)))
            })?);
            says(Some(manifest_text(&bytes).unwrap_or_default()));
            let runner = crate::contract::runner();
            // a compile apart reads the developer's file itself
            let code = Code {
                bytes: &bytes,
                file: Some((&path, 0)),
            };
            waits_for_code.store(true, Ordering::Relaxed);
            let hash = bytes.sha256();
            let prepared = Self::prepare(&**runner, hash, code, &shown, for_this_load())
                .await
                .map_err(before_any_candidate)?;
            let view = Box::new(ViewCode {
                from_file: Some(path.clone()),
                ..view_code(
                    runner,
                    None,
                    (hash, prepared.hold),
                    (&asked_of.chain, &bytes),
                )
            });
            return Ok(match instance == 0 && preload_compiles() {
                true => Loaded::Compiled(view),
                false => Loaded::Seat { code: view, shown },
            });
        }
        // compiled for this pane's seat out of this very blob: started as it
        // is. A seat no pane holds is never started, however often it loads
        if instance != 0 {
            super::super::seat::hold_code(mounted);
            if let (Some(components), Some((code, false))) = (&asked_of.components, code) {
                let ahead = kernel::describe::read_ahead(components.clone(), code);
                drop(rt::task::spawn(ahead));
            }
        }
        let startable = instance != 0 && lock(mounted).slot.startable(code, &asked_of.components);
        if startable {
            return Self::start(program, code, mounted, asked_of, timing);
        }
        let given = asked_of.on.get().and_then(|on| on.given(program));
        let listed = match given {
            Some(_) => None,
            None => {
                let Some(client) = asked_of.client.as_ref() else {
                    let why = phrase!(not_connected_to_node_yet);
                    logged(None, "Failed", &why.english());
                    return Err(before_any_candidate(Failure::Unreachable(why)));
                };
                let Some((blob, bare)) = code else {
                    let why = phrase!(this_networks_roster_does_not, program);
                    logged(None, "Failed", &why.english());
                    return Err(before_any_candidate(Failure::NotListed(why)));
                };
                Some((client, blob, bare))
            }
        };
        let blob = listed.map(|(_, blob, _)| blob);
        timing.started = Some(Instant::now());
        timing.path = "first";
        let key = crate::perf::Key::View { program, instance };
        let show = |stage: Slot| lock(mounted).show(generation, stage);
        let fetched = Instant::now();
        let arriving = {
            let mounted = mounted.clone();
            move |now: Arrived| lock(&mounted).show(generation, now.into())
        };
        let bytes = match (listed, &asked_of.components) {
            (None, _) => Ok(given.map(|bytes| (bytes, "app"))),
            (Some((_, blob, bare)), Some(components)) => {
                let view = crate::backend::views::Component::View;
                components
                    .one(blob, bare, view, move |_, now| arriving(now))
                    .await
            }
            (Some((client, blob, bare)), None) => {
                let asked = || arriving(Arrived::default());
                crate::backend::views::view_of(client, &blob, bare, asked).await
            }
        };
        timing.fetch = fetched.elapsed();
        crate::perf::record(key, "fetch", timing.fetch.as_micros() as u64);
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(error) => {
                logged(None, "Failed", &error.to_string());
                timing.outcome = "Failed";
                return Err(before_any_candidate(Failure::of(error)));
            }
        };
        let Some((view_bytes, from)) = bytes else {
            let hash = blob.as_ref().map(code_digest);
            logged(hash.as_ref(), "Missing", "");
            timing.hash = hash;
            timing.outcome = "Missing";
            says(None);
            return Ok(Loaded::Empty);
        };
        timing.blob = from;
        crate::perf::count(
            key,
            match from {
                "app" => "fetch.app",
                "disk" => "fetch.disk",
                _ => "fetch.node",
            },
            1,
        );
        crate::perf::gauge(key, "view_bytes", view_bytes.len() as u64);
        let hash = view_bytes.sha256();
        let shown = shown_as(program, &hash);
        if let (Some(components), Some(blob)) = (&asked_of.components, &blob) {
            components.prepares(blob, &hash);
        }
        // the bytes are here: the rail and Home list the program by its
        // manifest before any of its code is compiled
        says(Some(manifest_text(&view_bytes).unwrap_or_default()));
        show(Slot::Listed);
        let outcome: Result<Loaded, Failure> = async {
            // a view drawn of other code: this deployment replaces it, on
            // the seat's own thread once the code is prepared (`Mounted::swap`)
            let swap = {
                let locked = lock(mounted);
                match &locked.slot {
                    Slot::Ready(old) => {
                        let stays = old.runs(&hash) && !old.starts_over;
                        if stays {
                            return Ok(Loaded::Unchanged);
                        }
                        true
                    }
                    _ => false,
                }
            };
            if swap {
                timing.path = "swap";
            }
            show(Slot::Compiling);
            let compiled = Instant::now();
            waits_for_code.store(true, Ordering::Relaxed);
            let runner = crate::contract::runner();
            let code =
                Self::prepare(&**runner, hash, view_bytes.code(), &shown, for_this_load()).await;
            timing.compile = compiled.elapsed();
            crate::perf::record(key, "compile", timing.compile.as_micros() as u64);
            let prepared = code?;
            timing.code = prepared.source.name();
            crate::perf::count(
                key,
                match prepared.source {
                    CodeSource::Memory => "compile.memory",
                    CodeSource::Disk => "compile.disk",
                    CodeSource::Cold => "compile.cold",
                },
                1,
            );
            let mut view = view_code(
                runner,
                blob,
                (hash, prepared.hold),
                (&asked_of.chain, &view_bytes),
            );
            view.components = asked_of.components.clone();
            // a seat no pane holds stops here where the host preloads by
            // compiling (`Preload::Compile`, the desktop): the rail reads its
            // name and its icon off the manifest, and the pane that claims
            // it starts it. `Preload::Seat` (the phone) seats and inits it
            if swap {
                return Ok(Loaded::Swap {
                    code: Box::new(view),
                    shown,
                });
            }
            if instance == 0 && preload_compiles() {
                return Ok(Loaded::Compiled(Box::new(view)));
            }
            // seated and inited on the seat's own thread (`seat::start_in`),
            // which logs the outcome
            Ok(Loaded::Seat {
                code: Box::new(view),
                shown,
            })
        }
        .await;
        timing.hash = Some(hash);
        timing.outcome = match &outcome {
            Ok(Loaded::Fresh(_)) => {
                logged(Some(&hash), "Ready", "");
                "Ready"
            }
            Ok(Loaded::Seat { .. }) => "Seat",
            Ok(Loaded::Unchanged) => "Unchanged",
            Ok(Loaded::Compiled(_)) => {
                logged(Some(&hash), "Compiled", "");
                "Compiled"
            }
            Ok(_) => "Swap",
            Err(failure) => {
                logged(Some(&hash), "Failed", &failure.to_string());
                "Failed"
            }
        };
        outcome.map_err(|failure| Unloaded {
            hash: Some(hash),
            failure,
        })
    }

    /// The view a seat holds compiled out of the blob `code` names, handed
    /// to the seat's thread to start for the pane that claimed it
    /// (`seat::start_in`: an instance and its `init`), nothing fetched or
    /// compiled again. A seat that moved on meanwhile (a newer load, the
    /// program gone) has nothing here to start: the load is stale, and its
    /// failure lands nowhere.
    pub fn start(
        program: &'static str,
        code: Option<(::abi::BlobId, bool)>,
        mounted: &Arc<Mutex<Mounted>>,
        asked_of: &Connection,
        timing: &mut LoadTiming,
    ) -> Result<Loaded, Unloaded> {
        let view = {
            let locked = lock(mounted);
            match &locked.slot {
                Slot::Compiled(view) if locked.slot.startable(code, &asked_of.components) => {
                    view.clone()
                }
                _ => {
                    return Err(Unloaded {
                        hash: None,
                        failure: Failure::Refused(phrase!(seat_moved_on_before_its)),
                    });
                }
            }
        };
        timing.started = Some(Instant::now());
        timing.path = "first";
        timing.blob = "seat";
        timing.code = "seat";
        timing.hash = Some(view.hash);
        timing.outcome = "Seat";
        let shown = shown_as(program, &view.hash);
        Ok(Loaded::Seat { code: view, shown })
    }

    /// An instance of `view` for the pane `instance`, its manifest's facts
    /// on it, nothing run yet: `init`ed fresh, or `restore`d as a
    /// replacement. Each answer is awaited as it lands, on the seat's
    /// thread.
    pub async fn seated_from(
        program: &'static str,
        instance: u64,
        view: &ViewCode,
        shown: &str,
        connection: &Connection,
        timing: &mut LoadTiming,
    ) -> Result<Self, Failure> {
        let instantiated = Instant::now();
        let mut fresh = Self::seated(
            SeatId(program, instance),
            &view.runner,
            view.hash,
            view.listing.clone(),
            shown,
            connection.clone(),
            Entries::View,
        )
        .await
        .map_err(Failure::Refused)?;
        timing.instantiate = instantiated.elapsed();
        let key = fresh.perf_key();
        crate::perf::record(key, "instantiate", timing.instantiate.as_micros() as u64);
        crate::perf::record(key, "fuel.instantiate", fresh.fuel_used());
        fresh.code = Some(Box::new(view.clone()));
        fresh.deployed(view.hash);
        Ok(fresh)
    }

    /// A once-valid view carries its state over to a new instance of
    /// `code` for the pane `instance`, on the seat's thread (SPEC §4.6): the
    /// drawn view `alive` names is asked for its snapshot
    /// ([`Self::handover`]), then the new instance seated, restored from it
    /// and its first tree verified ([`Self::prepared`]), each step begun
    /// once the one before landed. The seat's lock is held only to ask and
    /// to read an answer, never across a wait; the seat does not turn the
    /// drawn view meanwhile (`Step::Swapping`). A drawn view that died, or
    /// that never answers its snapshot, hands over the state last kept of
    /// it. Everything the new instance runs is dropped where the seat moves
    /// past `generation`, so one that never returns holds up no newer code.
    pub async fn replacement(
        program: &'static str,
        code: &ViewCode,
        alive: &Arc<()>,
        mounted: &Arc<Mutex<Mounted>>,
        generation: u64,
        shown: &str,
        timing: &mut LoadTiming,
    ) -> Option<Result<(Self, bool), Failure>> {
        let handed_over = async {
            let (asked, ambient, connection, instance) = {
                let mut locked = lock(mounted);
                let instance = locked.instance;
                let old = drawn(&mut locked, alive)?;
                let connection = old.connection.current();
                let asked = old.handover(&code.hash);
                (asked, old.ambient(), connection, instance)
            };
            let (state, kept) = match asked {
                Handover::Has(state) => (state, false),
                Handover::Kept(state) => (state, true),
                Handover::Asked(landing) => {
                    let taken = Instant::now();
                    let landed = next(&landing).await;
                    let mut locked = lock(mounted);
                    let old = drawn(&mut locked, alive)?;
                    match landed {
                        death @ Landed::Fault(Fault::Runner(_)) => {
                            old.parked = Some(death);
                            (old.last_kept(), true)
                        }
                        landed => (
                            old.handed_over(landed, instance, &code.hash, taken, timing),
                            false,
                        ),
                    }
                }
            };
            Ok((state, kept, ambient, connection, instance))
        };
        let (state, kept, ambient, connection, instance) = match handed_over.await {
            Ok(handed_over) => handed_over,
            Err(failure) => return Some(Err(failure)),
        };
        let is_let_go = |seat: &Mounted| seat.generation != generation || seat.is_acted_in(alive);
        let fresh = async {
            let fresh =
                Self::seated_from(program, instance, code, shown, &connection, timing).await?;
            let (fresh, carried) = Self::prepared(fresh, (state, ambient), shown, timing).await?;
            // The runner-death path already resends what the snapshot lacks,
            // at most once. Only an ordinary replacement starting clean must reopen.
            Ok((fresh, !carried && !kept))
        };
        crate::runtime::seat::unless(mounted, is_let_go, fresh).await
    }

    pub async fn revived(mounted: &Arc<Mutex<Mounted>>, alive: &Arc<()>) -> Result<Self, Failure> {
        let shown;
        let (sibling, state, ambient) = {
            let mut locked = lock(mounted);
            let dead = drawn(&mut locked, alive)?;
            shown = shown_as(dead.program, &dead.running.code_hash());
            (dead.sibling(&shown), dead.last_kept(), dead.ambient())
        };
        let fresh = sibling.await.map_err(Failure::Refused)?;
        Self::prepared(fresh, (state, ambient), &shown, &mut LoadTiming::default())
            .await
            .map(|(fresh, _)| fresh)
    }

    /// The state last kept of this view, for the instance that goes on from it. Where this one was sent since
    /// waits for its seat again, or that instance would stand at the place the person was taken away from.
    fn last_kept(&mut self) -> Option<Vec<u8>> {
        let kept = self.kept.as_mut()?;
        if let Some(network) = self.connection.on.get() {
            crate::runtime::take_up_place(&network, self.program, self.instance, kept.owes());
        }
        kept.snapshot.clone()
    }

    pub fn stop(&mut self) {
        self.running.stop();
    }

    /// Ends this view where the call it has in flight goes on: a person's press waits for it, and nobody can tell a
    /// call that runs on from one that never returns. It is not begun anew by itself, as a view whose page died is:
    /// what it was given to do is there still, and the stop its pane says is how anybody hears of it.
    pub(in crate::runtime) fn ends_as_it_runs_on(&mut self) {
        self.ran_on = true;
        self.stop();
    }

    #[cfg(feature = "ui")]
    pub(in crate::runtime) fn runs_on(&self) -> bool {
        self.call.runs_on()
    }

    pub fn died_in_its_tick(&mut self, death: Landed) {
        self.tick_ended();
        self.parked = Some(death);
    }

    pub fn keep_due(&self) -> bool {
        let due = self.kept.as_ref().is_some_and(|kept| kept.due(self.ticks));
        due && self.may_be_asked()
    }

    pub fn may_be_asked(&self) -> bool {
        !self.ticking && self.fault.is_none()
    }

    pub fn begin_keep(&mut self) -> async_channel::Receiver<Landed> {
        if let Some(kept) = &mut self.kept {
            kept.asked(self.ticks);
        }
        self.begin_state()
    }

    pub fn begin_state(&mut self) -> async_channel::Receiver<Landed> {
        self.ran_on = false;
        self.running.begin_snapshot();
        self.landing()
    }

    pub fn left_landed(&mut self, landed: Landed) -> Option<Vec<u8>> {
        match self.snapshot_landed(landed) {
            Ok(Snapshot::Taken(state)) => Some(state),
            Ok(Snapshot::Refused(refusal)) => {
                state_dropped(
                    self.program,
                    self.hash.as_ref(),
                    "snapshot_refused",
                    &refusal,
                );
                None
            }
            Err(_) => None,
        }
    }

    pub fn left_its_tick(&mut self, landed: Landed) {
        self.tick_ended();
        let faulted = matches!(landed, Landed::Fault(_));
        if faulted {
            self.end(unexpected(landed));
        }
    }

    pub fn kept_landed(&mut self, landed: Landed) -> Option<Vec<u8>> {
        let taken = match self.snapshot_landed(landed) {
            Ok(Snapshot::Taken(state)) => Some(state),
            Ok(Snapshot::Refused(_)) | Err(_) => None,
        };
        if let Some(kept) = &mut self.kept {
            kept.answered(taken.clone());
        }
        taken
    }

    /// The host's facts this drawn view holds, for its replacement to draw
    /// its first tree by: the theme, the pointer, the body it is laid out
    /// in, who reads here and what its embedder hands it, as the seat last
    /// told them. The offset is the host's to read at any time.
    fn ambient(&self) -> Ambient {
        Ambient {
            theme: self.theme_sent,
            touch: self.touch_sent,
            in_card: self.in_card,
            viewport: self
                .viewport_sent
                .zip(self.rem_sent)
                .map(|((width, height), rem)| (width, height, rem)),
            locale: self.locale_sent.clone(),
            chosen: self.chosen.clone(),
            session: self.props_followed.clone(),
            key: self.key_current.clone(),
            framed: self.framed.clone(),
        }
    }

    /// A replacement hears the host's facts before its first frame, so the
    /// tree it draws is themed, laid out to its pane and in the reader's
    /// zone, and the seat's first turn finds nothing to tell it. Who reads
    /// is no event but the answer to what it asks ([`Self::first_frame`]),
    /// so that comes back to be told there.
    fn seed(&mut self, ambient: Ambient) -> Option<Props> {
        if let Some((dark, look)) = ambient.theme {
            self.sync_theme(dark, look);
        }
        if ambient.in_card {
            self.in_card();
        }
        if let Some(touch) = ambient.touch {
            self.sync_pointer(touch);
        }
        if let Some((width, height, rem)) = ambient.viewport {
            self.sync_viewport(width, height, rem);
        }
        if let Some(tags) = ambient.locale {
            self.sync_locale(tags);
        }
        self.sync_offset(kernel::offset_minutes());
        self.sync_shortcuts(&ambient.chosen);
        self.sync_keys();
        self.set_key(ambient.key);
        self.sync_framed(&ambient.framed);
        ambient.session
    }

    fn handover(&mut self, to: &[u8; 32]) -> Handover {
        if self.parked.is_some() {
            return Handover::Kept(self.last_kept());
        }
        if self.ticks == 0 {
            return Handover::Has(self.from.as_ref().map(|left| left.state.clone()));
        }
        if let Some(fault) = &self.fault {
            state_dropped(self.program, Some(to), "view_stopped", fault.words());
            return Handover::Has(None);
        }
        let landing = self.begin_state();
        if !self.runs(to) {
            self.stop();
        }
        Handover::Asked(landing)
    }

    /// The handover [`Self::handover`] asked for, landed (`taken` when it
    /// was asked): the snapshot, or none when it traps (`to` starts clean).
    /// A death is not one of these: [`Self::replacement`] goes on from the state last kept.
    fn handed_over(
        &mut self,
        landed: Landed,
        instance: u64,
        to: &[u8; 32],
        taken: Instant,
        timing: &mut LoadTiming,
    ) -> Option<Vec<u8>> {
        timing.snapshot = taken.elapsed();
        let key = crate::perf::Key::View {
            program: self.program,
            instance,
        };
        crate::perf::record(key, "snapshot", timing.snapshot.as_micros() as u64);
        crate::perf::record(key, "fuel.snapshot", self.fuel_used());
        match self.snapshot_landed(landed) {
            Ok(Snapshot::Taken(snapshot)) => {
                timing.snapshot_bytes = snapshot.len();
                crate::perf::gauge(key, "snapshot_bytes", snapshot.len() as u64);
                Some(snapshot)
            }
            Ok(Snapshot::Refused(refusal)) => {
                state_dropped(self.program, Some(to), "snapshot_refused", &refusal);
                None
            }
            Err(trap) => {
                state_dropped(self.program, Some(to), "snapshot_trapped", &trap);
                None
            }
        }
    }

    /// `fresh` started from `state`, a drawn view's handover: restored, or
    /// `init`ed in its place when there is none, when the view refuses it
    /// as not its own, or when the restore traps (on a new instance of its
    /// code then: a trapped one is not entered again). A page that dies
    /// under the restore fails the replacement: the state is in hand, and
    /// the drawn view keeps it until the next try. Its first tree is
    /// verified. Every answer is awaited as it lands.
    async fn prepared(
        fresh: Self,
        (state, ambient): (Option<Vec<u8>>, Ambient),
        shown: &str,
        timing: &mut LoadTiming,
    ) -> Result<(Self, bool), Failure> {
        let (mut fresh, carried) = fresh.started_from(state, shown, timing).await?;
        let session = fresh.seed(ambient);
        let framed = Instant::now();
        let frame = fresh.first_frame(&session, shown).await;
        let first_frame = framed.elapsed();
        timing.first_frame = Some(first_frame);
        crate::perf::record(
            fresh.perf_key(),
            "first_frame",
            first_frame.as_micros() as u64,
        );
        frame.map_err(|reason| fresh.failure(reason))?;
        Ok((fresh, carried))
    }

    pub async fn started_from(
        self,
        state: Option<Vec<u8>>,
        shown: &str,
        timing: &mut LoadTiming,
    ) -> Result<(Self, bool), Failure> {
        let mut fresh = self;
        let carried = match state {
            Some(state) => {
                let restored = Instant::now();
                let answered = fresh.restore(&state, shown).await;
                timing.restore = restored.elapsed();
                let key = fresh.perf_key();
                crate::perf::record(key, "restore", timing.restore.as_micros() as u64);
                crate::perf::record(key, "fuel.restore", fresh.fuel_used());
                match answered {
                    Ok(Restored::Carried) => {
                        if let Some(kept) = &mut fresh.kept {
                            kept.snapshot = Some(state);
                        }
                        true
                    }
                    Ok(Restored::Refused(refusal)) => {
                        state_dropped(
                            fresh.program,
                            fresh.hash.as_ref(),
                            "snapshot_refused",
                            &refusal,
                        );
                        false
                    }
                    Ok(Restored::Died(death)) => {
                        return Err(Failure::Refused(phrase!(
                            shown_replacements_instance_died_before,
                            shown,
                            death
                        )));
                    }
                    Err(trap) => {
                        state_dropped(fresh.program, fresh.hash.as_ref(), "restore_trapped", &trap);
                        fresh = fresh.sibling(shown).await.map_err(Failure::Refused)?;
                        false
                    }
                }
            }
            None => false,
        };
        if !carried {
            fresh.timed_inited(shown, timing).await?;
        }
        Ok((fresh, carried))
    }

    /// A new instance of this one's code, named and manifested as `load` made this
    /// one, nothing run in it yet. Every field is named here, so one added
    /// to `View` is a compile error until it says whether a sibling
    /// carries it: what `load` set (the seat, the manifest, the deployment)
    /// is carried, and what the instance ran into starts fresh.
    fn sibling<'s>(&self, shown: &'s str) -> impl Future<Output = Result<Self, Phrase>> + use<'s> {
        let Self {
            program,
            instance,
            listing,
            code,
            hash,
            starts_over: _,
            connection,
            activation: _,
            held: _,
            by_hand: _,
            undeclared_logged: _,
            unknown_logged: _,
            running,
            runner,
            landing: _,
            #[cfg(feature = "ui")]
                call: _,
            tick_call: _,
            tick_began: _,
            ticking: _,
            kept: _,
            parked: _,
            older: _,
            pending: _,
            theme_sent: _,
            touch_sent: _,
            in_card: _,
            viewport_sent: _,
            rem_sent: _,
            offset_sent: _,
            keys_sent: _,
            chosen: _,
            locale_sent: _,
            drawn: _,
            drawn_sent: _,
            hears_news: _,
            #[cfg(any(test, feature = "test-support"))]
                ticked_with: _,
            widget_commands: _,
            frame: _,
            styles: _,
            frame_reports: _,
            display_diagnostics: _,
            installed_generation: _,
            from: _,
            frame_rev: _,
            moved: _,
            tree: _,
            placed_a_device: _,
            node_commands: _,
            tooltip_responses: _,
            ticks: _,
            pictures: _,
            subscribers: _,
            props_followed: _,
            store_waiting: _,
            key_current: _,
            key_followed: _,
            visible: _,
            visibility_change: _,
            was_shown: _,
            stays_current: _,
            was_drawn: _,
            in_front: _,
            placement: _,
            placement_change: _,
            over_all: _,
            over_all_change: _,
            before: _,
            before_change: _,
            handed: _,
            place_response: _,
            hears_place: _,
            debug_mode: _,
            haptics: _,
            record_holds: _,
            keeps_above: _,
            floats: _,
            intents: _,
            pane_closed: _,
            asked_for_its_pane: _,
            #[cfg(feature = "catch")]
                catches: _,
            replies: _,
            joints: _,
            carried: _,
            tracks: _,
            #[cfg(feature = "call")]
                voice_calls: _,
            allowed: _,
            farewell: _,
            tasks: _,
            clipboard: _,
            code_texts: _,
            picker: _,
            unsealing: _,
            clocks: _,
            fault: _,
            past_memory: _,
            ran_on: _,
            alive: _,
            staged: _,
            entries,
            showing: _,
            asked_items: _,
            framed: _,
            laying: _,
            frame_asks: _,
            heard_asks: _,
        } = self;
        let (program, instance, runner) = (*program, *instance, runner.clone());
        let (code_hash, connection) = (running.code_hash(), connection.clone());
        let (listing, code, hash) = (listing.clone(), code.clone(), *hash);
        let entries = *entries;
        async move {
            let seat = SeatId(program, instance);
            let mut sibling = Self::seated(
                seat, &runner, code_hash, listing, shown, connection, entries,
            )
            .await?;
            sibling.code = code;
            sibling.hash = hash;
            Ok(sibling)
        }
    }

    /// `init`, timed into `timing` and the registry, as a load runs it, its
    /// answer awaited.
    pub async fn timed_inited(
        &mut self,
        shown: &str,
        timing: &mut LoadTiming,
    ) -> Result<(), Failure> {
        let started = Instant::now();
        let ran = self.inited(shown).await;
        timing.init = started.elapsed();
        crate::perf::record(self.perf_key(), "init", timing.init.as_micros() as u64);
        crate::perf::record(self.perf_key(), "fuel.init", self.fuel_used());
        ran.map_err(|reason| self.failure(reason))
    }

    /// Why the view stopped, as its seat shows it. A view of another wire level than this app's has
    /// both levels beside the reason, and only one of a later level stopped for its version: the wire
    /// only grows, so this app reads every earlier view.
    pub fn failure(&self, reason: Phrase) -> Failure {
        let vm_dump = self.debug_dump();
        let why = match () {
            () if self.past_memory => Some("memory"),
            () if self.ran_on => Some("fuel"),
            () => None,
        };
        let refusal = self.fault.as_ref().and_then(|fault| fault.refusal.clone());
        let stop = match (why, refusal) {
            (None, Some(refusal)) => ScreenStop::Refusal(refusal),
            (why, _) => {
                let trace = match (self.running.trace(), why) {
                    (Some(trace), Some(trap)) => Some(Trace { trap, ..trace }),
                    (None, Some(trap)) => Some(Trace {
                        trap,
                        place: None,
                        stack: Vec::new(),
                    }),
                    (trace, None) => trace,
                };
                ScreenStop::Trace(trace)
            }
        };
        let stopped = |reason, code: Option<&ViewCode>| {
            Box::new(super::super::seat::Stopped {
                reason,
                vm_dump,
                stop,
                code: code.and_then(|code| code.blob),
            })
        };
        if self.past_memory {
            tracing::error!(target: "ducktape::host", program = self.program, reason = %reason.english(), "a view passed its memory");
            return Failure::Trapped(stopped(
                phrase!(view_passed_its_memory),
                self.code.as_deref(),
            ));
        }
        if self.ran_on {
            return Failure::Trapped(stopped(phrase!(view_ran_on), self.code.as_deref()));
        }
        let reason = match foreign_wire(&self.listing.wire) {
            Some(wire) => phrase!(reason_and_its_wire, reason, wire),
            None => reason,
        };
        match level(&self.listing.wire) > wire::WIRE_LEVEL {
            true => Failure::Wire(stopped(reason, None)),
            false => Failure::Trapped(stopped(reason, self.code.as_deref())),
        }
    }

    pub(in crate::runtime) fn restart_code(&mut self) -> Option<(Box<ViewCode>, String)> {
        let code = self.code.take()?;
        let shown = shown_as(self.program, &code.hash);
        Some((code, shown))
    }

    pub(in crate::runtime) fn restarted<'s>(
        &self,
        shown: &'s str,
    ) -> impl Future<Output = Result<Self, Phrase>> + use<'s> {
        let sibling = self.sibling(shown);
        async move {
            let mut fresh = sibling.await?;
            fresh.inited(shown).await?;
            Ok(fresh)
        }
    }

    #[cfg(test)]
    pub(in crate::runtime) fn code_hash_for_test(&self) -> [u8; 32] {
        self.running.code_hash()
    }

    pub fn deployed(&mut self, hash: [u8; 32]) {
        self.hash = Some(hash);
    }

    /// The load generation that seated this instance — zero for one built
    /// directly by a test — so a candidate still loading retires nothing
    /// of the seated view.
    pub fn seated_generation(&self) -> u64 {
        self.installed_generation.unwrap_or_default()
    }

    pub fn runs(&self, code: &[u8; 32]) -> bool {
        self.hash.as_ref() == Some(code)
    }

    pub fn goes_on_as(&self, code: &[u8; 32]) -> bool {
        self.runs(code) && !self.answers_no_more()
    }

    pub fn holds_a_persons_work(&mut self) -> bool {
        let waits_for_an_answer = kernel::any_unanswered(&self.tasks);
        let has_not_heard_one =
            self.pending.iter().any(kernel::is_an_answer) || self.replies.holds_an_answer();
        waits_for_an_answer
            || has_not_heard_one
            || self.picker.is_in_use()
            || self.in_a_voice_call()
    }

    fn answers_no_more(&self) -> bool {
        self.fault.is_some() || self.parked.is_some()
    }

    pub fn has_input_to_answer(&self) -> bool {
        let is_input = |event: &wire::Event| {
            let comes_by_itself = matches!(
                event,
                wire::Event::Response { .. } | wire::Event::AnimationFrame { .. }
            );
            !comes_by_itself
        };
        // A destination arrives as a subscription response, but is input from
        // the person. A healthy swap cannot snapshot it before its turn lands.
        !self.answers_no_more()
            && (self.place_response.is_some() || self.pending.iter().any(is_input))
    }

    pub fn has_an_act_only_it_can_answer(&self) -> bool {
        let is_an_act = |event: &wire::Event| {
            matches!(
                event,
                wire::Event::Message(_)
                    | wire::Event::Click { .. }
                    | wire::Event::AuxClick { .. }
                    | wire::Event::MouseDown { .. }
                    | wire::Event::MouseUp { .. }
                    | wire::Event::MouseDownOut { .. }
                    | wire::Event::MouseUpOut { .. }
                    | wire::Event::KeyDown { .. }
                    | wire::Event::Select { .. }
                    | wire::Event::A11yAction { .. }
                    | wire::Event::Back { .. }
                    | wire::Event::FileDrop { .. }
            )
        };
        !self.answers_no_more() && self.pending.iter().any(is_an_act)
    }

    /// Whether there is something for it to do that waits for nobody to see it: what a person did here, an answer to
    /// what it asked, or a frame it has not ended. Its news, and an animation, wait until it is seen.
    pub fn has_work_unseen(&self) -> bool {
        let is_due = self.frame.busy || self.has_input_to_answer() || self.has_an_answer_to_hear();
        is_due && self.may_have_been_asked()
    }

    /// Whether the next tick of it comes soon, whatever the network does: one is out, it has more to hear, or it reads
    /// what this device keeps. The answer to that read is held in `replies` from the moment the read is over, so the
    /// reads are asked about first.
    pub fn goes_on_soon(&self) -> bool {
        self.ticking
            || self.frame.busy
            || !self.pending.is_empty()
            || kernel::reads_here(&self.tasks)
            || self.replies.holds_an_answer()
    }

    fn has_an_answer_to_hear(&self) -> bool {
        self.pending.iter().any(kernel::is_an_answer) || self.replies.holds_an_answer()
    }

    /// The requests it waits for before it goes on.
    pub fn awaits(&self) -> std::collections::BTreeSet<u64> {
        kernel::awaited(&self.tasks).collect()
    }

    /// Whether it still reads the place it was handed. One that hears no places was handed none.
    pub fn reads_where_it_goes(&self, asked_before: &std::collections::BTreeSet<u64>) -> bool {
        let hears_places = [super::Topic::Route, super::Topic::Return]
            .into_iter()
            .any(|topic| self.subscribers.first(topic).is_some());
        let waits_for_more = !self.awaits().is_subset(asked_before);
        hears_places && (waits_for_more || self.may_ask_on())
    }

    pub fn reads_what_it_shows(&self, asked_before: &std::collections::BTreeSet<u64>) -> bool {
        kernel::awaited_beside_writes(&self.tasks).any(|id| !asked_before.contains(&id))
    }

    pub fn may_ask_on(&self) -> bool {
        self.has_an_answer_to_hear() || self.frame.busy
    }

    /// Whether what it was asked to do is still under way: it has work to do now, or waits for an answer to go on from.
    pub fn is_unfinished(&self) -> bool {
        let is_under_way =
            self.ticking || self.has_work_unseen() || kernel::any_awaited(&self.tasks);
        is_under_way && self.may_have_been_asked()
    }

    /// Nobody asks anything of one no frame of which was drawn: it has its first drawn before it goes on. Which window is
    /// in front says nothing here, for one behind another is drawn and pressed too.
    fn may_have_been_asked(&self) -> bool {
        self.was_drawn && !self.answers_no_more()
    }

    /// Whether the view that embeds it holds an ask of its.
    pub fn waits_for_its_embedder(&self) -> bool {
        !self.frame_asks.is_empty()
    }

    /// Its pane closed ([`Self::pane_closed`]): what it asked for that pane ends, a call in it first. All else goes on.
    pub fn leaves_its_pane(&mut self) {
        self.say_farewell();
        for id in std::mem::take(&mut self.asked_for_its_pane) {
            self.lets_go_of(id);
        }
        #[cfg(feature = "catch")]
        self.catches.clear();
        self.give_up_item_asks();
    }

    fn snapshot_landed(&mut self, landed: Landed) -> Result<Snapshot, String> {
        match landed {
            Landed::Snapshot(state) => Ok(Snapshot::Taken(state)),
            Landed::SnapshotRefused(refusal) => Ok(Snapshot::Refused(refusal)),
            other => {
                let reason = unexpected(other);
                self.end(reason.clone());
                Err(reason)
            }
        }
    }

    pub async fn restore(&mut self, snapshot: &[u8], shown: &str) -> Result<Restored, String> {
        self.running.begin_restore(snapshot.to_vec());
        match self.landed().await {
            Landed::Restored => Ok(Restored::Carried),
            Landed::RestoreRefused(refusal) => Ok(Restored::Refused(refusal)),
            Landed::Fault(Fault::Runner(death)) => Ok(Restored::Died(death)),
            other => Err(format!("{shown}: restore trapped: {}", unexpected(other))),
        }
    }

    /// The view's `init` export: a fresh start, with no snapshot to restore,
    /// taken at once (a test's, on the wasmtime runner).
    #[cfg(test)]
    pub fn init(&mut self, shown: &str) -> Result<(), String> {
        now(self.inited(shown))
    }

    /// [`Self::init`], its answer awaited.
    pub async fn inited(&mut self, shown: &str) -> Result<(), Phrase> {
        self.running.begin_init();
        match self.landed().await {
            Landed::Inited => Ok(()),
            // the view's own words, as its panic hook handed them over
            Landed::Fault(Fault::Panicked(said)) => Err(words::own(said)),
            other => Err(words::own(format!(
                "{shown}: init trapped: {}",
                unexpected(other)
            ))),
        }
    }

    /// A restored instance's first ticks, until one leaves nothing owed:
    /// its whole tree, or it is no replacement. Owed is the resync a
    /// picture it names by hash alone may cost it (`Pictures::hold`), and
    /// what its first tick asked of [`HELD_BY_THE_HOST`]. A view keeps
    /// those out of its state and draws by them: a tree made without them
    /// lacks what only this app can draw, and each view it frames by a link
    /// of its network, and the seat would let go of the one that stands
    /// there, with all it has read. What else it asks waits for the first
    /// redraw, so one that is let go of before has asked nobody anything.
    pub async fn first_frame(
        &mut self,
        session: &Option<Props>,
        shown: &str,
    ) -> Result<(), Phrase> {
        let mut untold = Some(session);
        let mut requests = Vec::new();
        let mut cancels = Vec::new();
        loop {
            self.begin_tick();
            let landed = self.landed().await;
            self.tick_landed(landed);
            if let Some(fault) = &self.fault {
                return Err(words::own(format!("{shown}: {fault}")));
            }
            if self.tree.now().is_none() {
                return Err(phrase!(shown_replacement_did_not_publish, shown));
            }
            requests.append(&mut self.frame.requests);
            cancels.append(&mut self.frame.cancels);
            if let Some(session) = untold.take() {
                let is_held =
                    |asked: &mut wire::Request| HELD_BY_THE_HOST.contains(&asked.kind.as_str());
                for asked in requests.extract_if(.., is_held) {
                    self.asked(asked, session);
                }
            }
            if self.pending.is_empty() {
                break;
            }
        }
        requests.retain(|request| !cancels.contains(&request.id));
        self.frame.requests = requests;
        self.frame.cancels = cancels;
        self.ticks += 1;
        self.staged = true;
        Ok(())
    }

    /// The view instantiated and mounted; `shown` names it in errors: a
    /// test's, on the wasmtime runner, its compile waited for.
    #[cfg(test)]
    pub fn from_bytes(
        network: &Network,
        program: &'static str,
        bytes: &[u8],
        shown: &str,
    ) -> Result<Self, String> {
        let runner = crate::contract::runner();
        // held until the instance holds the code itself
        let code = {
            use sha2::Digest as _;
            sha2::Sha256::digest(bytes).into()
        };
        let prepared = Self::prepare(&**runner, code, Code::of(bytes), shown, Preparation::Needed);
        let _held = futures::executor::block_on(prepared).map_err(|failure| failure.to_string())?;
        let mut view = Self::instantiate(network, program, runner, code, shown)?;
        let manifest = manifest_text(bytes).unwrap_or_default();
        view.listing = list_face(program, &view.connection.chain, manifest);
        view.init(shown)?;
        Ok(view)
    }

    /// The view of `bytes` prepared, then seated from that code, as a load leaves it to the seat's
    /// thread ([`Self::seated_from`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn started_for_test(network: &Network, program: &'static str, bytes: &[u8]) -> Self {
        Self::started_on_for_test(crate::contract::runner(), None, network, program, bytes)
    }

    /// [`Self::started_for_test`] on `runner`, its code being `blob`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn started_on_for_test(
        runner: &Arc<dyn ViewRunner>,
        blob: Option<::abi::BlobId>,
        network: &Network,
        program: &'static str,
        bytes: &[u8],
    ) -> Self {
        let connection = lock(&network.connection).clone();
        let started = async {
            let hash = {
                use sha2::Digest as _;
                sha2::Sha256::digest(bytes).into()
            };
            let prepared = Self::prepare(
                &**runner,
                hash,
                Code::of(bytes),
                program,
                Preparation::Needed,
            )
            .await?;
            let code = view_code(
                runner,
                blob,
                (hash, prepared.hold),
                (&connection.chain, bytes),
            );
            let mut timing = LoadTiming::default();
            Self::seated_from(program, 0, &code, program, &connection, &mut timing).await
        };
        futures::executor::block_on(started)
            .unwrap_or_else(|failure| panic!("{program}: {failure}"))
    }

    /// The view's code checked (its manifest read; a wire other than this
    /// app's only warned of) and prepared on `runner` under `hash`, its
    /// sha256, which instances are seated by — the compile stage of a load,
    /// measured on its own. The answer's hold keeps the code prepared.
    pub async fn prepare(
        runner: &dyn ViewRunner,
        hash: [u8; 32],
        code: Code<'_>,
        shown: &str,
        preparation: Preparation,
    ) -> Result<Prepared, Failure> {
        let bytes = code.bytes;
        // refused here, a manifest `manifest_of` would read as empty never
        // reaches a seat
        let (manifest, unknown) = view_wire::manifest::read_manifest_noting(bytes)
            .ok_or_else(|| Failure::Refused(phrase!(shown_views_manifest_cannot_be, shown)))?;
        if !unknown.is_empty() {
            // a later build's capability grants nothing here: the view runs
            // without it, and its methods answer `unknown_request`
            tracing::warn!(target: "ducktape::app", reason = "capability_unknown",
                "{shown}: the view declares {unknown:?}, which this app does not know");
        }
        if let Some(wire) = foreign_wire(&manifest.wire_id) {
            // run all the same: what fails names the wire and the node
            let wire = wire.english();
            tracing::warn!(target: "ducktape::app", reason = "view_wire_differs", "{shown}: {wire}");
        }
        runner
            .prepare(hash, code, Self::view_bytes(), preparation)
            .await
            .map_err(|failure| Failure::Refused(words::own(format!("{shown}: {failure}"))))
    }

    pub fn view_bytes() -> usize {
        usize::try_from(crate::backend::view_bytes()).unwrap_or(usize::MAX)
    }

    /// [`Self::seated`] for a seat no pane holds, taken at once: a test's,
    /// on the wasmtime runner.
    #[cfg(any(test, feature = "test-support"))]
    pub fn instantiate(
        network: &Network,
        program: &'static str,
        runner: &Arc<dyn ViewRunner>,
        code: [u8; 32],
        shown: &str,
    ) -> Result<Self, String> {
        let connection = lock(&network.connection).clone();
        let listing = Listing {
            wire: wire::WIRE_LEVEL.to_string(),
            ..Default::default()
        };
        let seat = SeatId(program, 0);
        now(Self::seated(
            seat,
            runner,
            code,
            listing,
            shown,
            connection,
            Entries::View,
        ))
    }

    pub fn placed_in(&mut self, instance: u64) {
        self.instance = instance;
        #[cfg(feature = "ui")]
        self.call.placed_in(instance);
    }

    /// An instance of the prepared `code` seated by `runner`, its exports
    /// bound, nothing run yet: a fresh view is `init`ed, a replacement
    /// `restore`d. Its answers land on a channel of its own.
    pub async fn seated(
        SeatId(program, instance): SeatId,
        runner: &Arc<dyn ViewRunner>,
        code: [u8; 32],
        listing: Listing,
        shown: &str,
        connection: Connection,
        entries: Entries,
    ) -> Result<Self, Phrase> {
        let (land, landing) = match entries {
            Entries::View => Landing::reading_frames(),
            Entries::Notifier | Entries::Answers | Entries::Grammar => Landing::channel(),
        };
        #[cfg(feature = "ui")]
        let call = crate::runtime::seat::past_a_slice::Call::of(instance);
        #[cfg(feature = "ui")]
        let land = land.watched(call.clone());
        runner.instantiate(code, SeatId(program, instance), entries, land);
        let running = match landing.recv().await {
            Ok(Landed::Seated(running)) => running,
            Ok(other) => return Err(words::own(format!("{shown}: {}", unexpected(other)))),
            Err(_) => {
                return Err(phrase!(shown_runner_stopped_before_it, shown));
            }
        };
        let network = connection.on.get();
        let unsealing = network.map(|network| network.unsealing.of(program));
        let unsealing = unsealing.unwrap_or_default();
        Ok(Self {
            connection,
            activation: None,
            held: Default::default(),
            by_hand: Default::default(),
            program,
            instance,
            #[cfg(feature = "ui")]
            call,
            listing,
            older: Default::default(),
            code: None,
            undeclared_logged: Vec::new(),
            unknown_logged: Vec::new(),
            running,
            runner: runner.clone(),
            landing,
            tick_call: None,
            tick_began: None,
            ticking: false,
            kept: Kept::if_kept(),
            parked: None,
            pending: Vec::new(),
            theme_sent: None,
            touch_sent: None,
            in_card: false,
            viewport_sent: None,
            rem_sent: None,
            offset_sent: None,
            keys_sent: None,
            chosen: Chosen::default(),
            locale_sent: None,
            drawn: true,
            drawn_sent: true,
            hears_news: true,
            #[cfg(any(test, feature = "test-support"))]
            ticked_with: Vec::new(),
            widget_commands: Vec::new(),
            frame: wire::Frame::default(),
            styles: wire::Styles::default(),
            frame_reports: Default::default(),
            display_diagnostics: Default::default(),
            installed_generation: None,
            from: None,
            frame_rev: 0,
            moved: Default::default(),
            tree: Default::default(),
            placed_a_device: false,
            node_commands: Default::default(),
            tooltip_responses: Vec::new(),
            ticks: 0,
            pictures: Pictures::default(),
            subscribers: Default::default(),
            props_followed: None,
            store_waiting: Default::default(),
            key_current: None,
            key_followed: None,
            visible: false,
            visibility_change: None,
            was_shown: tokio::sync::watch::channel(false).0,
            stays_current: tokio::sync::watch::channel(true).0,
            was_drawn: false,
            in_front: kernel::in_front(),
            placement: Default::default(),
            placement_change: None,
            over_all: Default::default(),
            over_all_change: None,
            before: false,
            before_change: None,
            handed: None,
            place_response: None,
            hears_place: false,
            debug_mode: kernel::debug(),
            haptics: crate::haptics::heard(),
            record_holds: Vec::new(),
            keeps_above: false,
            floats: crate::contract::os().facts().floats,
            intents: Vec::new(),
            pane_closed: false,
            asked_for_its_pane: Default::default(),
            #[cfg(feature = "catch")]
            catches: Vec::new(),
            replies: Arc::default(),
            joints: Default::default(),
            carried: Default::default(),
            tracks: Default::default(),
            #[cfg(feature = "call")]
            voice_calls: Default::default(),
            allowed: Default::default(),
            farewell: None,
            tasks: Vec::new(),
            clipboard: Default::default(),
            code_texts: Default::default(),
            picker: Default::default(),
            unsealing,
            clocks: Vec::new(),
            fault: None,
            past_memory: false,
            ran_on: false,
            hash: None,
            starts_over: false,
            alive: Arc::new(()),
            staged: false,
            entries,
            showing: None,
            asked_items: Default::default(),
            framed: Default::default(),
            laying: Default::default(),
            frame_asks: Default::default(),
            heard_asks: Default::default(),
        })
    }

    pub fn set_key(&mut self, key: Option<Vec<u8>>) {
        self.key_current = key;
    }

    pub fn sync_key(&mut self) {
        if self.key_current == self.key_followed {
            return;
        }
        self.key_followed.clone_from(&self.key_current);
        if let Some(key) = self.key_current.clone() {
            self.publish(super::Topic::Key, key);
        }
    }

    pub fn sync_session(&mut self, props: &Option<Props>) {
        self.sync_key();
        self.sync_props(props);
    }

    pub fn sync_props(&mut self, props: &Option<Props>) {
        if *props == self.props_followed {
            return;
        }
        crate::runtime::store::follow(self, props);
        let was = std::mem::replace(&mut self.props_followed, props.clone());
        let told = |props: &Option<Props>| Some(props.as_ref()?.session_of(self.program));
        let (was, session) = (told(&was), told(props));
        let session_moved = session != was;
        if let Some(session) = session.filter(|_| session_moved) {
            self.publish(super::Topic::Session, wire::encode(&session));
        }
    }

    /// Its pane is shown: what it follows at the node begins where that waited for it
    /// (`OsFacts::feeds_wait_to_be_shown`).
    pub fn begins_to_follow(&self) {
        self.was_shown
            .send_if_modified(|was| !std::mem::replace(was, true));
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.visibility_change = Some(visible);
    }

    pub fn set_stays_current(&self, stays: bool) {
        self.stays_current
            .send_if_modified(|was| std::mem::replace(was, stays) != stays);
    }

    /// Where the seat placed the pane: told to the `host.placement`
    /// subscriptions on the next redraw when it moved.
    pub fn set_placement(&mut self, placement: wire::methods::Placement) {
        if self.placement == placement {
            return;
        }
        self.placement = placement;
        self.placement_change = Some(placement);
    }

    /// Where the shell seated the view of this program that stays over every screen, and how often the
    /// person called for it: told to the `host.over_all` subscriptions on the next redraw.
    pub fn set_over_all(&mut self, over_all: wire::methods::OverAll) {
        if self.over_all == over_all {
            return;
        }
        self.over_all = over_all;
        self.over_all_change = Some(over_all);
    }

    pub fn set_before(&mut self, before: bool) {
        if self.before == before {
            return;
        }
        self.before = before;
        self.before_change = Some(before);
    }

    /// A route a link left for this seat goes to its first route
    /// subscriber, once; with no subscriber it waits.
    pub fn sync_route(&mut self) {
        use crate::runtime::{Destination, take_destination};
        let Some(network) = self.connection.on.get() else {
            return;
        };
        let Some((id, destination, again)) =
            take_destination(&network, self.program, self.instance, &self.subscribers)
        else {
            return;
        };
        let payload = match &destination {
            Destination::Route(route) => wire::encode(route),
            Destination::Return(place, _) => wire::encode(place),
        };
        if let Some(kept) = &mut self.kept {
            kept.sent((!again).then(|| destination.clone()));
        }
        self.handed = Some(destination);
        self.place_response = Some(id);
        self.stream_item(id, payload);
    }

    pub fn shows(&mut self, route: String) {
        if let Some(network) = self.connection.on.get() {
            super::super::seat_shows(&network, self.program, self.instance, &route);
        }
        self.intents.push(Intent::Showing(route.clone()));
        self.showing = Some(route);
    }

    /// A route the view has still to hear: it waits for this seat, or for the next tick.
    pub(crate) fn route_queued(&self) -> bool {
        let hears = self.subscribers.first(super::Topic::Route).is_some();
        let network = self.connection.on.get().filter(|_| hears);
        self.hears_next(super::Topic::Route)
            || network.is_some_and(|network| {
                crate::runtime::route_waiting(&network, self.program, self.instance).is_some()
            })
    }

    fn hears_next(&self, topic: super::Topic) -> bool {
        let ids = self.subscribers.of(topic);
        (self.pending.iter()).any(|event| match event {
            wire::Event::Response { id, .. } => ids.contains(id),
            _ => false,
        })
    }

    pub(crate) fn hears_returns(&self) -> bool {
        self.subscribers.first(super::Topic::Return).is_some()
    }

    pub(crate) fn back_queued(&self) -> bool {
        let goes_back = |event: &wire::Event| matches!(event, wire::Event::Back { .. });
        let is_pending =
            self.pending.iter().any(goes_back) || self.hears_next(super::Topic::Return);
        let network = self.connection.on.get().filter(|_| self.hears_returns());
        is_pending
            || network.is_some_and(|network| {
                crate::runtime::return_waits(&network, self.program, self.instance)
            })
    }

    pub fn sync_visibility(&mut self) {
        let Some(visible) = self.visibility_change.take() else {
            return;
        };
        self.publish(super::Topic::Visible, wire::encode(&visible));
    }

    pub fn sync_placement(&mut self) {
        let Some(placement) = self.placement_change.take() else {
            return;
        };
        self.publish(super::Topic::Placement, wire::encode(&placement));
    }

    pub fn sync_over_all(&mut self) {
        let Some(over_all) = self.over_all_change.take() else {
            return;
        };
        self.publish(super::Topic::OverAll, wire::encode(&over_all));
    }

    pub fn sync_before(&mut self) {
        let Some(before) = self.before_change.take() else {
            return;
        };
        self.publish(super::Topic::Before, wire::encode(&before));
    }

    pub fn sync_debug(&mut self) {
        if !self.debug_mode.has_changed().unwrap_or(false) {
            return;
        }
        let on = *self.debug_mode.borrow_and_update();
        self.publish(super::Topic::Debug, wire::encode(&on));
    }

    pub fn sync_felt(&mut self) {
        for (haptic, is_felt) in self.haptics.turned(self.subscribers.felt()) {
            let is_felt = wire::methods::HostFelt::encode_reply(&is_felt);
            self.publish(super::Topic::Felt(haptic), is_felt);
        }
    }
}

/// How a view is named in logs and errors: its program and the first six
/// bytes of its hash.
fn shown_as(program: &str, hash: &[u8; 32]) -> String {
    format!(
        "{program} view @ {}",
        noded_client::hex::hex_encode(&hash[..6])
    )
}

/// The view `bytes`, prepared on `runner` as `hash` out of `blob` (held
/// by `hold`), with what their manifest says: what a pane starts it from.
fn view_code(
    runner: &Arc<dyn ViewRunner>,
    blob: Option<::abi::BlobId>,
    (hash, hold): ([u8; 32], Arc<dyn std::any::Any + Send + Sync>),
    (chain, bytes): (&str, &[u8]),
) -> ViewCode {
    ViewCode {
        runner: runner.clone(),
        blob,
        components: None,
        hash,
        held: Some(hold),
        listing: manifest_of(chain, bytes),
        from_file: None,
    }
}

/// The warn a replacement of `program`'s view (code `hash`) logs when it
/// starts without the drawn view's state, `reason` naming why and
/// `refusal` in the words that said so.
fn state_dropped(program: &str, hash: Option<&[u8; 32]>, reason: &str, refusal: &str) {
    tracing::warn!(
        target: "ducktape::app",
        program,
        hash = %noded_client::hex::hex_encode(hash.map_or(&[][..], |hash| hash)),
        reason,
        refusal = %refusal,
        "view_state_dropped"
    );
}

/// The drawn view in `locked` that `alive` names, or why it is gone: a
/// replacement is prepared against that very instance.
fn drawn<'a>(locked: &'a mut Mounted, alive: &Arc<()>) -> Result<&'a mut View, Failure> {
    match &mut locked.slot {
        Slot::Ready(old) if Arc::ptr_eq(alive, &old.alive) => Ok(old),
        Slot::Ready(_) => Err(Failure::changed()),
        _ => Err(Failure::left()),
    }
}

/// `call` taken at once, as a test takes it: the wasmtime runner lands
/// every answer before its call returns; a runner that answers later is
/// refused here, never waited for. Nothing else seats a view off the seat's
/// thread (`seat::start_in`).
#[cfg(any(test, feature = "test-support"))]
fn now<T>(call: impl std::future::Future<Output = Result<T, Phrase>>) -> Result<T, String> {
    use futures::FutureExt as _;
    call.now_or_never()
        .ok_or("the runner did not answer at once")?
        .map_err(|why| why.english().to_string())
}

/// What a call answered that is not its answer, as the sentence it fails
/// with: a fault's words, or the answer it got.
fn unexpected(landed: Landed) -> String {
    match landed {
        Landed::Fault(fault) => fault.to_string(),
        other => format!("the view answered {other:?}"),
    }
}
