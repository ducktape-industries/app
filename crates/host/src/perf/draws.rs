//! Each draw of the app's windows in the registry: what it was for, whether all of its window was
//! drawn, and what it took (docs/perf/draws.md).

use super::{Key, count, json_of, on, record, registry, rows_of, spread};
use crate::runtime::intern;
use gpui_kit::{App, DrawTeller, Drew, Showed, Whole};
use rt::time::Instant;

pub fn keep(cx: &mut App) {
    cx.tell_of_draws(DrawTeller {
        wants: on,
        drew,
        showed,
    });
}

pub fn so_far() -> Option<serde_json::Value> {
    let is_of_draws = |stage: &str| {
        let group = stage.split('.').next();
        matches!(group, Some("draw" | "draws" | "shows" | "page"))
    };
    on().then(|| {
        let registry = registry();
        (rows_of(&registry, Key::Shell))
            .filter(|(stage, _)| is_of_draws(stage))
            .map(|(stage, metric)| (stage.to_owned(), json_of(&[metric])))
            .collect::<serde_json::Map<_, _>>()
            .into()
    })
}

pub fn since(press: Instant, stage: &'static str) {
    spread(Key::Shell, stage, press.elapsed().as_micros() as u64);
}

fn extent(is_whole: bool) -> &'static str {
    match is_whole {
        true => "whole",
        false => "part",
    }
}

fn named(why: Whole) -> String {
    match why {
        Whole::Refreshed(_) => "refreshed".to_owned(),
        why => format!("{why:?}").to_lowercase(),
    }
}

fn drew(drew: Drew) {
    let took = drew.took.as_micros() as u64;
    let extent = extent(drew.whole.is_some());
    spread(Key::Shell, intern(&format!("draws.{extent}")), took);
    if let Some(why) = drew.whole {
        count(
            Key::Shell,
            intern(&format!("draws.whole.{}", named(why))),
            1,
        );
        if let Whole::Refreshed(by) = why {
            let by = format!("draws.whole.refreshed.{}:{}", by.file(), by.line());
            count(Key::Shell, intern(&by), 1);
        }
    }
    for tried in drew.given_up {
        let why = format!("draws.given_up.{:?}", tried.why).to_lowercase();
        spread(Key::Shell, intern(&why), tried.took.as_micros() as u64);
        let views = intern(&format!("{why}.views"));
        record(Key::Shell, views, tried.views as u64);
    }
    for asked in drew.asked_by {
        let stage = intern(&format!("draw.{asked}.{extent}"));
        spread(Key::Shell, stage, took);
        let views = intern(&format!("draw.{asked}.views"));
        record(Key::Shell, views, drew.views as u64);
    }
}

fn showed(showed: Showed) {
    let stage = intern(&format!("shows.{}", extent(showed.is_whole)));
    spread(Key::Shell, stage, showed.took.as_micros() as u64);
}

#[cfg(any(test, feature = "test-support"))]
pub mod told;

#[cfg(test)]
mod tests;
