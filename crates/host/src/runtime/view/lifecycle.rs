use super::*;

/// The host's facts a drawn view holds for its replacement (`View::ambient`).
pub struct Ambient {
    pub theme: Option<(bool, design::Look)>,
    pub touch: Option<bool>,
    pub viewport: Option<(f32, f32, f32)>,
}

impl View {
    /// Reusing identical code over a new connection: the node subscriptions
    /// go on, opened on it, and the rest of the work started on the old one
    /// is retired (`kernel::reconnected`).
    pub fn reconnect(&mut self, connection: &Connection) {
        if self.connection.rev == connection.rev {
            return;
        }
        self.connection = connection.clone();
        self.clipboard = Default::default();
        kernel::reconnected(self, connection);
    }

    /// A view comes from the roster's `code` for `program` on the connected
    /// node — nothing else, so with no node there is nothing to load yet,
    /// and no file is ever opened for it unless the developer's override
    /// ([`override_views_from`]) supplies one, or the app ships it
    /// (`OsServices::bundled_view`, read in place of a fetch). A seat no
    /// pane holds yet (instance 0) stops at the compiled code under
    /// `Preload::Compile`: `Compiled`, its manifest read, nothing
    /// instantiated or run; the pane that claims it starts that code
    /// ([`Self::start`]). Over an empty seat a pane holds (or any seat,
    /// under `Preload::Seat`) the prepared code is parked on the seat, whose
    /// own thread seats and `init`s it (`Loaded::Seat`, `seat::start_in`):
    /// no loader seats a view or begins a call into one. With a view of the
    /// program already drawn, the same code is `Unchanged`, and different
    /// code is prepared and parked on the seat, whose own thread swaps it in
    /// (`seat::swap_in`): instantiated without `init`, restored from the
    /// drawn view's snapshot, its first tree verified. Overridden, Missing,
    /// Compiled and Failed each log one `view_source` line here (the seat's
    /// thread logs a start's `Ready` or `Failed`, and `Swapped`); every load
    /// that got past the roster fills `timing`, which is logged as one
    /// `view_load` line once the load is installed. Each stage is also a
    /// sample under the seat's perf key.
    pub async fn load(
        program: &'static str,
        code: Option<(::abi::BlobId, bool)>,
        asked_of: &Connection,
        generation: u64,
        mounted: &Arc<Mutex<Mounted>>,
        timing: &mut LoadTiming,
    ) -> Result<Loaded, Unloaded> {
        let before_any_candidate = |failure: Failure| Unloaded {
            hash: None,
            failure,
        };
        let logged = |hash: Option<&[u8; 32]>, state: &str, reason: &str| {
            log_source(program, hash, state, generation, reason);
        };
        let instance = lock(mounted).instance;
        if let Some(path) = view_override(program) {
            let reason = format!("DUCKTAPE_VIEWS_DIR developer override: {}", path.display());
            logged(None, "Overridden", &reason);
            let shown = path.display().to_string();
            let bytes = std::fs::read(&path).map_err(|error| {
                before_any_candidate(Failure::Refused(format!("{shown}: {error}")))
            })?;
            let runner = crate::contract::runner();
            // a compile apart reads the developer's file itself
            let code = Code {
                bytes: &bytes,
                file: Some((&path, 0)),
            };
            let (hash, prepared) =
                Self::prepare(&**runner, code, &shown).map_err(before_any_candidate)?;
            let view = Box::new(ViewCode {
                from_file: Some(path.clone()),
                ..view_code(
                    program,
                    &asked_of.chain,
                    runner,
                    None,
                    (hash, prepared.hold),
                    &bytes,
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
        }
        let startable = instance != 0 && lock(mounted).slot.startable(code, &asked_of.components);
        if startable {
            return Self::start(program, code, mounted, asked_of, timing);
        }
        let Some(client) = asked_of.client.as_ref() else {
            let reason = "not connected to a node yet";
            logged(None, "Failed", reason);
            return Err(before_any_candidate(Failure::Unreachable(
                reason.to_owned(),
            )));
        };
        let Some((blob, bare)) = code else {
            let reason = format!("this network's roster does not list {program}");
            logged(None, "Failed", &reason);
            return Err(before_any_candidate(Failure::NotListed(reason)));
        };
        timing.started = Some(Instant::now());
        timing.path = "first";
        let key = crate::perf::Key::View { program, instance };
        let show = |stage: Slot| lock(mounted).show(generation, stage);
        let fetched = Instant::now();
        let bundled = crate::contract::os().bundled_view(&blob);
        let bytes = match bundled {
            // the app ships the view section this blob holds: no fetch
            Some(view_bytes) => Ok(Some((view_bytes.into(), "bundle"))),
            None => {
                let fetching = || {
                    show(Slot::Fetching {
                        received: 0,
                        total: None,
                    })
                };
                match &asked_of.components {
                    Some(components) => {
                        let view = crate::backend::views::Component::View;
                        components.one(blob, bare, view, |_| fetching()).await
                    }
                    None => crate::backend::views::view_of(client, &blob, bare, fetching).await,
                }
            }
        };
        timing.fetch = fetched.elapsed();
        crate::perf::record(key, "fetch", timing.fetch.as_micros() as u64);
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(error) => {
                let failure = Failure::of(error);
                logged(None, "Failed", &failure.to_string());
                timing.outcome = "Failed";
                return Err(before_any_candidate(failure));
            }
        };
        let Some((view_bytes, from)) = bytes else {
            let hash = code_digest(&blob);
            logged(Some(&hash), "Missing", "");
            timing.hash = Some(hash);
            timing.outcome = "Missing";
            return Ok(Loaded::Empty);
        };
        timing.blob = from;
        crate::perf::count(
            key,
            match from {
                "bundle" => "fetch.bundle",
                "disk" => "fetch.disk",
                _ => "fetch.node",
            },
            1,
        );
        crate::perf::gauge(key, "view_bytes", view_bytes.len() as u64);
        let hash: [u8; 32] = {
            use sha2::Digest as _;
            sha2::Sha256::digest(&*view_bytes).into()
        };
        let shown = shown_as(program, &hash);
        // the bytes are here: the rail and Home list the program by its
        // manifest before any of its code is compiled
        let listing = manifest_of(&view_bytes);
        show(Slot::Listed(Box::new(listing.clone())));
        let outcome = (|| -> Result<Loaded, Failure> {
            // a view drawn of other code: this deployment replaces it, on
            // the seat's own thread once the code is prepared (`Mounted::swap`)
            let swap = {
                let locked = lock(mounted);
                match &locked.slot {
                    Slot::Ready(old) if old.hash == Some(hash) => return Ok(Loaded::Unchanged),
                    Slot::Ready(_) => true,
                    _ => false,
                }
            };
            if swap {
                timing.path = "swap";
            }
            show(Slot::Compiling(Box::new(listing)));
            let compiled = Instant::now();
            let runner = crate::contract::runner();
            let code = Self::prepare(&**runner, view_bytes.code(), &shown);
            timing.compile = compiled.elapsed();
            crate::perf::record(key, "compile", timing.compile.as_micros() as u64);
            let (_, prepared) = code?;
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
                program,
                &asked_of.chain,
                runner,
                Some(blob),
                (hash, prepared.hold),
                &view_bytes,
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
        })();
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
                        failure: Failure::Refused(
                            "the seat moved on before its view started".into(),
                        ),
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
            program,
            instance,
            &view.runner,
            view.hash,
            shown,
            connection.clone(),
            None,
        )
        .await
        .map_err(Failure::Refused)?;
        timing.instantiate = instantiated.elapsed();
        let key = fresh.perf_key();
        crate::perf::record(key, "instantiate", timing.instantiate.as_micros() as u64);
        crate::perf::record(key, "fuel.instantiate", fresh.fuel_used());
        fresh.name = view.name.clone();
        fresh.icon = view.icon.clone();
        fresh.tint = view.tint;
        fresh.group = view.group.clone();
        fresh.order = view.order;
        fresh.description = view.description.clone();
        fresh.capabilities = view.capabilities.clone();
        fresh.hosts = view.hosts.clone();
        fresh.min_width = view.min_width;
        fresh.width = view.width;
        fresh.height = view.height;
        fresh.wire = view.wire.clone();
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
    /// drawn view meanwhile (`Mounted::owned`).
    pub async fn replacement(
        program: &'static str,
        code: &ViewCode,
        alive: &Arc<()>,
        mounted: &Arc<Mutex<Mounted>>,
        shown: &str,
        timing: &mut LoadTiming,
    ) -> Result<Self, Failure> {
        let (asked, ambient, connection, instance) = {
            let mut locked = lock(mounted);
            let instance = locked.instance;
            let old = drawn(&mut locked, alive)?;
            let connection = old.connection.current();
            let asked = old.handover(&code.hash);
            (asked, old.ambient(), connection, instance)
        };
        let state = match asked {
            None => None,
            Some(landing) => {
                let taken = Instant::now();
                let landed = next(&landing).await;
                let mut locked = lock(mounted);
                let old = drawn(&mut locked, alive)?;
                // the drawn view's page died under the snapshot: no fault of
                // the view's; the seat's turn the swap's end wakes takes it
                // up (`View::parked`), and the replacement waits
                if let Landed::Fault(Fault::Runner(death)) = &landed {
                    let refused = Failure::Refused(format!(
                        "the view's instance died before it handed its state over ({death}); its replacement waits"
                    ));
                    old.parked = Some(landed);
                    return Err(refused);
                }
                old.handed_over(landed, instance, &code.hash, taken, timing)
            }
        };
        let fresh = Self::seated_from(program, instance, code, shown, &connection, timing).await?;
        Self::prepared(fresh, (state, ambient), shown, timing).await
    }

    pub async fn revived(mounted: &Arc<Mutex<Mounted>>, alive: &Arc<()>) -> Result<Self, Failure> {
        let shown;
        let (sibling, state, ambient) = {
            let mut locked = lock(mounted);
            let dead = drawn(&mut locked, alive)?;
            shown = shown_as(dead.program, &dead.running.code_hash());
            let state = dead.kept.as_ref().and_then(|kept| kept.snapshot.clone());
            (dead.sibling(&shown), state, dead.ambient())
        };
        let fresh = sibling.await.map_err(Failure::Refused)?;
        Self::prepared(fresh, (state, ambient), &shown, &mut LoadTiming::default()).await
    }

    pub fn died_in_its_tick(&mut self, death: Landed) {
        drop(self.tick_call.take());
        self.ticking = false;
        self.parked = Some(death);
    }

    pub fn keep_due(&self) -> bool {
        let Some(kept) = &self.kept else {
            return false;
        };
        let ticked_since_it_was_taken = self.ticks > kept.taken_at_tick;
        let asked_this_tick = kept.asked == Some(self.ticks);
        let older_than_its_period = crate::contract::os()
            .limits()
            .snapshot_every
            .is_some_and(|every| kept.at.elapsed() >= every);
        ticked_since_it_was_taken
            && !self.ticking
            && !asked_this_tick
            && self.fault.is_none()
            && older_than_its_period
    }

    pub fn begin_keep(&mut self) -> async_channel::Receiver<Landed> {
        if let Some(kept) = &mut self.kept {
            kept.asked = Some(self.ticks);
        }
        self.begin_state()
    }

    pub fn begin_state(&mut self) -> async_channel::Receiver<Landed> {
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
        drop(self.tick_call.take());
        self.ticking = false;
        let faulted = matches!(landed, Landed::Fault(_));
        if faulted {
            self.fault = Some(unexpected(landed));
        }
    }

    pub fn kept_landed(&mut self, landed: Landed) {
        let ticks = self.ticks;
        if let Ok(Snapshot::Taken(state)) = self.snapshot_landed(landed)
            && let Some(kept) = &mut self.kept
        {
            kept.snapshot = Some(state);
            kept.at = Instant::now();
            kept.taken_at_tick = ticks;
        }
    }

    /// The host's facts this drawn view holds, for its replacement to draw
    /// its first tree by: the theme, the pointer and the body it is laid
    /// out in, as the seat last told them. The offset is the host's to read at any time.
    fn ambient(&self) -> Ambient {
        Ambient {
            theme: self.theme_sent,
            touch: self.touch_sent,
            viewport: self
                .viewport_sent
                .zip(self.rem_sent)
                .map(|((width, height), rem)| (width, height, rem)),
        }
    }

    /// A replacement hears the host's facts before its first frame, so the
    /// tree it draws is themed, laid out to its pane and in the reader's
    /// zone, and the seat's first turn finds nothing to tell it.
    fn seed(&mut self, ambient: Ambient) {
        if let Some((dark, look)) = ambient.theme {
            self.sync_theme(dark, look);
        }
        if let Some(touch) = ambient.touch {
            self.sync_pointer(touch);
        }
        if let Some((width, height, rem)) = ambient.viewport {
            self.sync_viewport(width, height, rem);
        }
        self.sync_offset(kernel::offset_minutes());
        self.sync_keys();
    }

    fn handover(&mut self, to: &[u8; 32]) -> Option<async_channel::Receiver<Landed>> {
        if self.ticks == 0 {
            return None;
        }
        if let Some(fault) = self.fault.clone() {
            state_dropped(self.program, Some(to), "view_stopped", &fault);
            return None;
        }
        self.running.begin_snapshot();
        Some(self.landing())
    }

    /// The handover [`Self::handover`] asked for, landed (`taken` when it
    /// was asked): the snapshot, or none when it traps (`to` starts clean).
    /// A death is not one of these: [`Self::replacement`] parks it.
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
    ) -> Result<Self, Failure> {
        let mut fresh = fresh.started_from(state, shown, timing).await?;
        fresh.seed(ambient);
        let framed = Instant::now();
        let frame = fresh.first_frame(shown).await;
        let first_frame = framed.elapsed();
        timing.first_frame = Some(first_frame);
        crate::perf::record(
            fresh.perf_key(),
            "first_frame",
            first_frame.as_micros() as u64,
        );
        frame.map_err(|reason| fresh.failure(reason))?;
        Ok(fresh)
    }

    pub async fn started_from(
        self,
        state: Option<Vec<u8>>,
        shown: &str,
        timing: &mut LoadTiming,
    ) -> Result<Self, Failure> {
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
                        return Err(Failure::Refused(format!(
                            "{shown}: the replacement's instance died before it took the state up ({death}); its replacement waits"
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
        Ok(fresh)
    }

    /// A new instance of this one's code, named and manifested as `load` made this
    /// one, nothing run in it yet. Every field is named here, so one added
    /// to `View` is a compile error until it says whether a sibling
    /// carries it: what `load` set (the seat, the manifest, the deployment)
    /// is carried, and what the instance ran into starts fresh.
    fn sibling<'s>(&self, shown: &'s str) -> impl Future<Output = Result<Self, String>> + use<'s> {
        let Self {
            program,
            instance,
            name,
            icon,
            tint,
            group,
            order,
            description,
            capabilities,
            hosts,
            min_width,
            width,
            height,
            wire,
            code,
            hash,
            connection,
            activation: _,
            held: _,
            undeclared_logged: _,
            unknown_logged: _,
            lent: _,
            running,
            runner,
            landing: _,
            tick_call: _,
            ticking: _,
            kept: _,
            parked: _,
            pending: _,
            theme_sent: _,
            touch_sent: _,
            viewport_sent: _,
            rem_sent: _,
            offset_sent: _,
            keys_sent: _,
            #[cfg(any(test, feature = "test-support"))]
                ticked_with: _,
            widget_commands: _,
            frame: _,
            styles: _,
            frame_reports: _,
            display_diagnostics: _,
            installed_generation: _,
            frame_rev: _,
            touched: _,
            list_commands: _,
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
            on_screen: _,
            presented: _,
            in_front: _,
            placement: _,
            placement_change: _,
            debug_mode: _,
            record_holds: _,
            keeps_above: _,
            floats: _,
            intents: _,
            replies: _,
            joints: _,
            carried: _,
            tracks: _,
            #[cfg(feature = "sockets")]
                sockets: _,
            #[cfg(feature = "call")]
                voice_calls: _,
            allowed: _,
            tasks: _,
            clipboard: _,
            code_texts: _,
            picker: _,
            clocks: _,
            fault: _,
            past_memory: _,
            alive: _,
            staged: _,
            notifier,
            showing: _,
            asked_items: _,
            framed: _,
            frame_asks: _,
            heard_asks: _,
            recipient,
            fanout,
        } = self;
        let (program, instance, runner) = (*program, *instance, runner.clone());
        let (code_hash, connection) = (running.code_hash(), connection.clone());
        let (name, icon, tint, description) =
            (name.clone(), icon.clone(), *tint, description.clone());
        let (group, order) = (group.clone(), *order);
        let (capabilities, hosts) = (capabilities.clone(), hosts.clone());
        let (min_width, width, height, wire) = (*min_width, *width, *height, wire.clone());
        let (code, hash, notifier, recipient) = (code.clone(), *hash, *notifier, recipient.clone());
        let fanout = fanout.as_ref().map(|seat| seat.fanout());
        async move {
            let mut sibling = Self::seated(
                program, instance, &runner, code_hash, shown, connection, notifier,
            )
            .await?;
            sibling.name = name;
            sibling.icon = icon;
            sibling.tint = tint;
            sibling.group = group;
            sibling.order = order;
            sibling.description = description;
            sibling.capabilities = capabilities;
            sibling.hosts = hosts;
            sibling.min_width = min_width;
            sibling.width = width;
            sibling.height = height;
            sibling.wire = wire;
            sibling.code = code;
            sibling.hash = hash;
            sibling.recipient = recipient;
            sibling.fanout = fanout.map(crate::runtime::notifier::FanoutSeat::new);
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

    /// Why the view stopped, as its seat shows it: one built against
    /// another wire than this app's says so beside the reason.
    pub fn failure(&self, reason: String) -> Failure {
        let vm_dump = self.debug_dump();
        match foreign_wire(&self.wire).filter(|_| !self.past_memory) {
            Some(wire) => Failure::Wire(super::super::seat::Stopped {
                reason: format!("{reason} ({wire})"),
                vm_dump,
            }),
            None => Failure::Trapped(super::super::seat::Stopped { reason, vm_dump }),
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
    ) -> impl Future<Output = Result<Self, String>> + use<'s> {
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

    pub fn heard_input_since_its_tick(&self) -> bool {
        self.pending
            .iter()
            .any(|event| !matches!(event, wire::Event::Response { .. }))
    }

    /// The view's state, or why it does not hand it over now. A trap ends
    /// the instance as one in `tick` does: the fault keeps it from being
    /// entered again.
    #[cfg(test)]
    pub fn snapshot(&mut self) -> Result<Snapshot, String> {
        self.running.begin_snapshot();
        let landed = self.at_once();
        self.snapshot_landed(landed)
    }

    /// What a `snapshot` answered, as [`Self::snapshot`] reads it.
    fn snapshot_landed(&mut self, landed: Landed) -> Result<Snapshot, String> {
        match landed {
            Landed::Snapshot(state) => Ok(Snapshot::Taken(state)),
            Landed::SnapshotRefused(refusal) => Ok(Snapshot::Refused(refusal)),
            other => {
                let reason = unexpected(other);
                self.fault = Some(reason.clone());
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
    pub async fn inited(&mut self, shown: &str) -> Result<(), String> {
        self.running.begin_init();
        match self.landed().await {
            Landed::Inited => Ok(()),
            // the view's own words, as its panic hook handed them over
            Landed::Fault(Fault::Panicked(words)) => Err(words),
            other => Err(format!("{shown}: init trapped: {}", unexpected(other))),
        }
    }

    /// A restored instance's first ticks, until one leaves nothing owed
    /// (the resync a picture it names by hash alone may cost it,
    /// `Pictures::adopt`): its whole tree, or it is no replacement. Its
    /// requests wait for the first redraw.
    pub async fn first_frame(&mut self, shown: &str) -> Result<(), String> {
        let mut requests = Vec::new();
        let mut cancels = Vec::new();
        loop {
            self.begin_tick();
            let landed = self.landed().await;
            self.tick_landed(landed);
            if let Some(fault) = &self.fault {
                return Err(format!("{shown}: {fault}"));
            }
            if self.frame.root.is_none() {
                return Err(format!(
                    "{shown}: the replacement did not publish a complete tree"
                ));
            }
            requests.append(&mut self.frame.requests);
            cancels.append(&mut self.frame.cancels);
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
    /// test's, on the wasmtime runner, which answers at once.
    #[cfg(test)]
    pub fn from_bytes(
        network: &Network,
        program: &'static str,
        bytes: &[u8],
        shown: &str,
    ) -> Result<Self, String> {
        let runner = crate::contract::runner();
        // held until the instance holds the code itself
        let (code, _held) = Self::prepare(&**runner, Code::of(bytes), shown)
            .map_err(|failure| failure.to_string())?;
        let mut view = Self::instantiate(network, program, runner, code, shown)?;
        let listing = manifest_of(bytes);
        view.name = listing.name;
        view.icon = listing.icon;
        view.tint = listing.tint;
        view.group = listing.group;
        view.order = listing.order;
        view.description = listing.description;
        view.capabilities = listing.capabilities;
        view.hosts = listing.hosts;
        view.min_width = listing.min_width;
        view.width = listing.width;
        view.height = listing.height;
        view.wire = listing.wire;
        super::opens::seen(
            program,
            view_wire::manifest::read_opens(bytes),
            view_wire::manifest::read_stills(bytes),
        );
        super::opens::takes(
            &view.connection.chain,
            program,
            view_wire::manifest::read_takes(bytes),
            super::level(&view.wire),
        );
        crate::runtime::create::seen(
            &view.connection.chain,
            program,
            view_wire::manifest::read_creates(bytes),
        );
        view.init(shown)?;
        Ok(view)
    }

    /// The view's code checked (its manifest read; a wire other than this
    /// app's only warned of) and prepared on `runner` — the compile stage
    /// of a load, measured on its own: its sha256, which instances are
    /// seated by, and the runner's answer (`ViewRunner::prepare`), whose
    /// hold keeps the code prepared.
    pub fn prepare(
        runner: &dyn ViewRunner,
        code: Code<'_>,
        shown: &str,
    ) -> Result<([u8; 32], Prepared), Failure> {
        let bytes = code.bytes;
        // refused here, a manifest `manifest_of` would read as empty never
        // reaches a seat
        let (manifest, unknown) =
            view_wire::manifest::read_manifest_noting(bytes).ok_or_else(|| {
                Failure::Refused(format!("{shown}: the view's manifest cannot be read"))
            })?;
        if !unknown.is_empty() {
            // a later build's capability grants nothing here: the view runs
            // without it, and its methods answer `unknown_request`
            tracing::warn!(target: "ducktape::app", reason = "capability_unknown",
                "{shown}: the view declares {unknown:?}, which this app does not know");
        }
        if let Some(wire) = foreign_wire(&manifest.wire_id) {
            // run all the same: what fails names the wire and the node
            tracing::warn!(target: "ducktape::app", reason = "view_wire_differs", "{shown}: {wire}");
        }
        let hash = {
            use sha2::Digest as _;
            sha2::Sha256::digest(bytes).into()
        };
        let prepared = runner
            .prepare(hash, code, Self::view_bytes())
            .map_err(|failure| Failure::Refused(format!("{shown}: {failure}")))?;
        Ok((hash, prepared))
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
        now(Self::seated(
            program, 0, runner, code, shown, connection, None,
        ))
    }

    /// An instance of the prepared `code` seated by `runner`, its exports
    /// bound, nothing run yet: a fresh view is `init`ed, a replacement
    /// `restore`d. Its answers land on a channel of its own.
    pub async fn seated(
        program: &'static str,
        instance: u64,
        runner: &Arc<dyn ViewRunner>,
        code: [u8; 32],
        shown: &str,
        connection: Connection,
        notifier: Option<crate::contract::Entries>,
    ) -> Result<Self, String> {
        let (land, landing) = match notifier {
            Some(_) => Landing::channel(),
            None => Landing::reading_frames(),
        };
        let entries = notifier.unwrap_or(crate::contract::Entries::View);
        runner.instantiate(code, SeatId(program, instance), entries, land);
        let running = match landing.recv().await {
            Ok(Landed::Seated(running)) => running,
            Ok(other) => return Err(format!("{shown}: {}", unexpected(other))),
            Err(_) => {
                return Err(format!(
                    "{shown}: the runner stopped before it seated the view"
                ));
            }
        };
        Ok(Self {
            connection,
            activation: None,
            held: Default::default(),
            program,
            instance,
            name: String::new(),
            icon: String::new(),
            tint: Tint::None,
            group: None,
            order: None,
            description: String::new(),
            capabilities: Vec::new(),
            hosts: Vec::new(),
            min_width: 0,
            width: None,
            height: None,
            // the manifest's, once `load` reads it
            wire: wire::WIRE_LEVEL.to_string(),
            code: None,
            undeclared_logged: Vec::new(),
            unknown_logged: Vec::new(),
            lent: None,
            running,
            runner: runner.clone(),
            landing,
            tick_call: None,
            ticking: false,
            kept: Kept::if_kept(),
            parked: None,
            pending: Vec::new(),
            theme_sent: None,
            touch_sent: None,
            viewport_sent: None,
            rem_sent: None,
            offset_sent: None,
            keys_sent: None,
            #[cfg(any(test, feature = "test-support"))]
            ticked_with: Vec::new(),
            widget_commands: Vec::new(),
            frame: wire::Frame::default(),
            styles: wire::Styles::default(),
            frame_reports: Default::default(),
            display_diagnostics: Default::default(),
            installed_generation: None,
            frame_rev: 0,
            touched: Touched::Whole,
            list_commands: Default::default(),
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
            on_screen: tokio::sync::watch::channel(false).0,
            presented: tokio::sync::watch::channel(true).0,
            in_front: kernel::in_front(),
            placement: Default::default(),
            placement_change: None,
            debug_mode: kernel::debug(),
            record_holds: Vec::new(),
            keeps_above: false,
            floats: crate::contract::os().facts().floats,
            intents: Vec::new(),
            replies: Arc::default(),
            joints: Default::default(),
            carried: Default::default(),
            tracks: Default::default(),
            #[cfg(feature = "sockets")]
            sockets: Default::default(),
            #[cfg(feature = "call")]
            voice_calls: Default::default(),
            allowed: Default::default(),
            tasks: Vec::new(),
            clipboard: Default::default(),
            code_texts: Default::default(),
            picker: Default::default(),
            clocks: Vec::new(),
            fault: None,
            past_memory: false,
            hash: None,
            alive: Arc::new(()),
            staged: false,
            notifier,
            showing: None,
            asked_items: Default::default(),
            framed: Default::default(),
            frame_asks: Default::default(),
            heard_asks: Default::default(),
            recipient: None,
            fanout: None,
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

    pub fn sync_session(&mut self, props: &Option<Vec<u8>>) {
        self.sync_key();
        self.sync_props(props);
    }

    pub fn sync_props(&mut self, props: &Option<Vec<u8>>) {
        if *props == self.props_followed {
            return;
        }
        crate::runtime::store::follow(self, props);
        self.props_followed.clone_from(props);
        if let Some(props) = props {
            self.publish(super::Topic::Session, props.clone());
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.on_screen
            .send_if_modified(|shown| std::mem::replace(shown, visible) != visible);
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.visibility_change = Some(visible);
        self.screen_moved();
    }

    pub fn set_presented(&mut self, presented: bool) {
        self.presented
            .send_if_modified(|was| std::mem::replace(was, presented) != presented);
    }

    /// What this view shows, on screen or not, to `host.screen`.
    pub(crate) fn screen_moved(&mut self) {
        let route = self
            .showing
            .clone()
            .filter(|route| self.visible && !route.is_empty());
        kernel::screen::shown(&self.connection.chain, self.program, self.instance, route);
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

    /// A route a link left for this seat goes to its first route
    /// subscriber, once; with no subscriber it waits.
    pub fn sync_route(&mut self) {
        let Some(id) = self.subscribers.first(super::Topic::Route) else {
            return;
        };
        let Some(network) = self.connection.on.get() else {
            return;
        };
        if let Some(route) = crate::runtime::take_route(&network, self.program, self.instance) {
            tracing::info!(target: "ducktape::app", program = self.program, instance = self.instance, %route, "a seat's view is handed its route");
            self.stream_item(id, wire::methods::encode(&route));
        }
    }

    pub fn sync_answer(&mut self) {
        let Some(id) = self.subscribers.first(super::Topic::Answered) else {
            return;
        };
        let Some(network) = self.connection.on.get() else {
            return;
        };
        if let Some(answered) = crate::runtime::take_answer(&network, self.program, self.instance) {
            tracing::info!(target: "ducktape::app", program = self.program, instance = self.instance, tag = %answered.tag, "a seat's view is handed an answer on its notice");
            self.stream_item(id, wire::methods::encode(&answered));
        }
    }

    pub fn sync_visibility(&mut self) {
        let Some(visible) = self.visibility_change.take() else {
            return;
        };
        self.publish(super::Topic::Visible, wire::methods::encode(&visible));
    }

    pub fn sync_placement(&mut self) {
        let Some(placement) = self.placement_change.take() else {
            return;
        };
        self.publish(super::Topic::Placement, wire::methods::encode(&placement));
    }

    pub fn sync_debug(&mut self) {
        if !self.debug_mode.has_changed().unwrap_or(false) {
            return;
        }
        let on = *self.debug_mode.borrow_and_update();
        self.publish(super::Topic::Debug, wire::methods::encode(&on));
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
    program: &'static str,
    chain: &str,
    runner: &Arc<dyn ViewRunner>,
    blob: Option<::abi::BlobId>,
    (hash, hold): ([u8; 32], Arc<dyn std::any::Any + Send + Sync>),
    bytes: &[u8],
) -> ViewCode {
    let listing = manifest_of(bytes);
    super::opens::seen(
        program,
        view_wire::manifest::read_opens(bytes),
        view_wire::manifest::read_stills(bytes),
    );
    super::opens::takes(
        chain,
        program,
        view_wire::manifest::read_takes(bytes),
        super::level(&listing.wire),
    );
    crate::runtime::create::seen(chain, program, view_wire::manifest::read_creates(bytes));
    ViewCode {
        runner: runner.clone(),
        blob,
        components: None,
        hash,
        held: Some(hold),
        name: listing.name,
        icon: listing.icon,
        tint: listing.tint,
        group: listing.group,
        order: listing.order,
        description: listing.description,
        min_width: listing.min_width,
        width: listing.width,
        height: listing.height,
        capabilities: listing.capabilities,
        hosts: listing.hosts,
        wire: listing.wire,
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
        Slot::Ready(_) => Err(Failure::Refused(
            "the view changed while its replacement was prepared".into(),
        )),
        _ => Err(Failure::Refused(
            "the view left while its replacement was prepared".into(),
        )),
    }
}

/// `call` taken at once, as a test takes it: the wasmtime runner lands
/// every answer before its call returns; a runner that answers later is
/// refused here, never waited for. Nothing else seats a view off the seat's
/// thread (`seat::start_in`).
#[cfg(any(test, feature = "test-support"))]
fn now<T>(call: impl std::future::Future<Output = Result<T, String>>) -> Result<T, String> {
    use futures::FutureExt as _;
    call.now_or_never()
        .unwrap_or_else(|| Err("the runner did not answer at once".into()))
}

/// Whether a seat no pane holds stops at its compiled code (the
/// desktop's `Preload::Compile`) rather than being seated and inited.
fn preload_compiles() -> bool {
    crate::contract::os().limits().preload == crate::contract::Preload::Compile
}

/// What a call answered that is not its answer, as the sentence it fails
/// with: a fault's words, or the answer it got.
fn unexpected(landed: Landed) -> String {
    match landed {
        Landed::Fault(fault) => fault.to_string(),
        other => format!("the view answered {other:?}"),
    }
}
