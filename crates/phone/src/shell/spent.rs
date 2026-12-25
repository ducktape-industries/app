//! What the app takes of this phone, kept for when the phone runs hot: a line of JSON in `spent.log` each time the
//! screen on show, the heat, the battery, its cable, power saving or the app's place in front changes, saying how the
//! phone stood until then and what was spent meanwhile. It goes on over launches, and [`super::share_log`] hands it over.

use super::Phone;
use super::stack::{Stack, Tab};
use crate::os::Battery;
use ducktape_host::backend::app_log::Log;
use ducktape_host::perf::draws;
use ducktape_host::platform::{self, Frames};
use ducktape_host::runtime::Backgrounded;
use ducktape_host::spent::{self, Spent};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, Subscription, Task, ThermalState};
use rt::time::{Instant, SystemTime, UNIX_EPOCH};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Write as _;
use std::time::Duration;

struct Keeping {
    _record: Entity<Record>,
}

impl Global for Keeping {}

pub(super) fn keep(cx: &mut App) {
    let Some(launches) = crate::os::spent_log() else {
        return;
    };
    match launches.resume() {
        Ok(log) => {
            let stack = cx.global::<Phone>().stack.clone();
            let moves = crate::os::battery_moves();
            let record = cx.new(|cx| Record::new(log, moves, stack, cx));
            cx.set_global(Keeping { _record: record });
        }
        Err(error) => {
            tracing::error!(target: "ducktape::phone", %error, "what the app takes of this phone goes unwritten");
        }
    }
}

/// How the phone stands; a line is written as any of it changes.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Stands {
    screen: &'static str,
    in_front: bool,
    heat: &'static str,
    battery: Option<u8>,
    charging: Option<bool>,
    saves_power: Option<bool>,
}

impl Stands {
    fn now(stack: &Entity<Stack>, battery: Option<Battery>, cx: &App) -> Self {
        let behind = cx.try_global::<Backgrounded>().is_some_and(|it| it.0);
        Self {
            screen: on_show(stack.read(cx)),
            in_front: !behind,
            heat: match cx.thermal_state() {
                ThermalState::Nominal => "nominal",
                ThermalState::Fair => "fair",
                ThermalState::Serious => "serious",
                ThermalState::Critical => "critical",
            },
            battery: battery.map(|battery| battery.percent),
            charging: battery.map(|battery| battery.charging),
            saves_power: battery.map(|battery| battery.saves_power),
        }
    }
}

fn on_show(stack: &Stack) -> &'static str {
    let tab = || match stack.tab() {
        Tab::Main => stack.main().map_or("main", |(program, _)| program),
        Tab::Home => "home",
        Tab::Notifications => "notifications",
        Tab::Account => "account",
    };
    stack.top().unwrap_or_else(tab)
}

/// What the app has taken since it began.
#[derive(Clone, Debug)]
struct Taken {
    processor: Duration,
    main_thread: Duration,
    frames: Frames,
    views: BTreeMap<&'static str, Spent>,
}

impl Taken {
    fn now() -> Self {
        Self {
            processor: rt::process::processor_time().unwrap_or_default(),
            main_thread: rt::process::thread_processor_time().unwrap_or_default(),
            frames: platform::frames(),
            views: spent::by_program(),
        }
    }
}

/// How the phone stood `until` (Unix seconds) for `awake_ms`, and what the app took then.
#[derive(Serialize)]
struct Line<'a> {
    until: u64,
    awake_ms: u64,
    #[serde(flatten)]
    stood: &'a Stands,
    processor_ms: u64,
    main_thread_ms: u64,
    frames_drawn: u64,
    frames_shown: u64,
    views: BTreeMap<&'static str, ViewLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    draws: Option<serde_json::Value>,
}

/// What one program's views took then.
#[derive(Serialize)]
struct ViewLine {
    ticks: u64,
    ticking_ms: u64,
    fuel: u64,
    renders: u64,
}

impl<'a> Line<'a> {
    fn of(stood: &'a Stands, awake: Duration, before: &Taken, now: &Taken) -> Self {
        let ms = |time: Duration| time.as_millis() as u64;
        let views = now.views.iter().filter_map(|(program, spent)| {
            let spent = spent.since(before.views.get(program).copied().unwrap_or_default());
            let line = ViewLine {
                ticks: spent.ticks,
                ticking_ms: ms(spent.ticking),
                fuel: spent.fuel,
                renders: spent.renders,
            };
            (spent != Spent::default()).then_some((*program, line))
        });
        Self {
            until: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            awake_ms: ms(awake),
            stood,
            processor_ms: ms(now.processor.saturating_sub(before.processor)),
            main_thread_ms: ms(now.main_thread.saturating_sub(before.main_thread)),
            frames_drawn: now.frames.drawn - before.frames.drawn,
            frames_shown: now.frames.shown - before.frames.shown,
            views: views.collect(),
            draws: draws::so_far(),
        }
    }

    fn write_to(&self, log: &mut Log) -> std::io::Result<()> {
        let mut text = serde_json::to_vec(self)?;
        text.push(b'\n');
        log.write_all(&text)
    }
}

struct Record {
    log: Log,
    stack: Entity<Stack>,
    battery: Option<Battery>,
    stands: Stands,
    since: Instant,
    taken: Taken,
    _heard: [Subscription; 3],
    _battery_heard: Task<()>,
}

impl Record {
    fn new(
        log: Log,
        battery_moves: async_channel::Receiver<Battery>,
        stack: Entity<Stack>,
        cx: &mut Context<Self>,
    ) -> Self {
        let record = cx.weak_entity();
        let heat = cx.on_thermal_state_change(move |cx| {
            record.update(cx, |record, cx| record.look(cx)).ok();
        });
        let screen = cx.observe(&stack, |record, _, cx| record.look(cx));
        let place = cx.observe_global::<Backgrounded>(|record, cx| record.look(cx));
        let battery_heard = cx.spawn(async move |record, cx| {
            while let Ok(battery) = battery_moves.recv().await {
                let heard = record.update(cx, |record, cx| {
                    record.battery = Some(battery);
                    record.look(cx);
                });
                if heard.is_err() {
                    return;
                }
            }
        });
        Self {
            log,
            battery: None,
            stands: Stands::now(&stack, None, cx),
            since: cx.background_executor().now(),
            taken: Taken::now(),
            stack,
            _heard: [heat, screen, place],
            _battery_heard: battery_heard,
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let stands = Stands::now(&self.stack, self.battery, cx);
        if stands == self.stands {
            return;
        }
        let (now, taken) = (cx.background_executor().now(), Taken::now());
        let awake = now.saturating_duration_since(self.since);
        let line = Line::of(&self.stands, awake, &self.taken, &taken);
        if let Err(error) = line.write_to(&mut self.log) {
            tracing::warn!(target: "ducktape::phone", %error, "what the app took of this phone was not written");
        }
        (self.stands, self.since, self.taken) = (stands, now, taken);
    }
}

#[cfg(test)]
mod tests;
