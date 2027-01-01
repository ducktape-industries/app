use super::*;
use ducktape_host::backend::app_log::Launches;
use gpui_kit::TestAppContext;
use serde_json::{Value, json};
use std::path::Path;

fn lines(dir: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(dir.join("spent.log")).unwrap();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn stood(line: &Value) -> Value {
    json!([line["screen"], line["battery"], line["in_front"]])
}

fn is_a_launch(line: &Value) -> bool {
    line["began"].is_u64() && line["build"].is_string()
}

#[gpui_kit::test]
fn a_line_says_how_the_phone_stood_and_what_was_spent_as_it_stands_otherwise(
    cx: &mut TestAppContext,
) {
    const NOW: &str = "spent/now";
    let dir = tempfile::tempdir().unwrap();
    let launches = Launches::of(dir.path(), "spent");
    let (moves, heard) = async_channel::unbounded();
    let stack = cx.new(|_| Stack::default());
    let kept = |cx: &mut TestAppContext| {
        let (log, stack, heard) = (launches.resume().unwrap(), stack.clone(), heard.clone());
        cx.new(|cx| Record::new(log, heard, stack, cx))
    };
    let battery = |percent, cx: &mut TestAppContext| {
        let told = Battery {
            percent,
            charging: false,
            saves_power: false,
        };
        moves.try_send(told).unwrap();
        cx.run_until_parked();
    };

    let record = kept(cx);
    cx.update(|cx| cx.set_global(Backgrounded(false)));
    cx.run_until_parked();
    stack.update(cx, |stack, cx| {
        stack.push(NOW);
        cx.notify();
    });
    cx.run_until_parked();
    stack.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    battery(83, cx);
    spent::ticked(NOW, Duration::from_millis(7), 90);
    cx.executor().advance_clock(Duration::from_secs(60));
    battery(83, cx);
    battery(82, cx);
    cx.update(|cx| cx.set_global(Backgrounded(true)));
    cx.run_until_parked();
    let mut written = lines(dir.path());
    let began = written.remove(0);
    assert!(is_a_launch(&began), "{began}");
    assert_eq!(stood(&began["stands"]), json!(["home", null, false]));
    let expected = [
        json!(["home", null, false]),
        json!(["home", null, true]),
        json!([NOW, null, true]),
        json!([NOW, 83, true]),
        json!([NOW, 82, true]),
    ];
    assert_eq!(written.iter().map(stood).collect::<Vec<_>>(), expected);
    let stands = written.iter().map(|line| stood(&line["stands"]));
    let from_there = [&expected[1..], &[json!([NOW, 82, false])]].concat();
    assert_eq!(stands.collect::<Vec<_>>(), from_there);
    assert_eq!(written[3]["awake_ms"], 60_000);
    let took = json!({ "ticks": 1, "ticking_ms": 7, "fuel": 90, "renders": 0 });
    assert_eq!(written[3]["views"][NOW], took);
    assert_eq!(written[4]["views"][NOW], Value::Null);

    drop(record);
    let _next_launch = kept(cx);
    cx.update(|cx| cx.set_global(Backgrounded(false)));
    cx.run_until_parked();
    let written = lines(dir.path());
    assert_eq!(written.len(), 8, "the launch before's lines went");
    assert!(is_a_launch(&written[6]));
}
