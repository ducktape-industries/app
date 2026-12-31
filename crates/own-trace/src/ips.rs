//! macOS's crash reports: a line of JSON that says which build ended, then the report itself in JSON, each in a file of
//! its own among those of every app, in the person's `~/Library/Logs/DiagnosticReports`.

use crate::Ended;
use serde_json::Value;

/// A report's id is spelled with dashes, in either case.
fn is_id(spelled: Option<&Value>, id: &str) -> bool {
    let spelled = spelled.and_then(Value::as_str).unwrap_or_default();
    spelled.replace('-', "").eq_ignore_ascii_case(id)
}

fn read(report: &str, process: u32, binary: &str, most: usize) -> Option<Ended> {
    let (head, body) = report.split_once('\n')?;
    let head: Value = serde_json::from_str(head).ok()?;
    if !is_id(head.get("slice_uuid"), binary) {
        return None;
    }
    let body: Value = serde_json::from_str(body).ok()?;
    if body.get("pid").and_then(Value::as_u64) != Some(process.into()) {
        return None;
    }
    let signal = body.pointer("/exception/signal")?.as_str()?.to_owned();
    let images = body.get("usedImages")?.as_array()?;
    let is_own = |frame: &&Value| {
        let image = frame.get("imageIndex").and_then(Value::as_u64);
        let image = image.and_then(|at| images.get(usize::try_from(at).ok()?));
        is_id(image.and_then(|image| image.get("uuid")), binary)
    };
    let thread = body.get("faultingThread")?.as_u64()?;
    let frames = body.pointer(&format!("/threads/{thread}/frames"))?;
    let own = frames.as_array()?.iter().filter(is_own);
    let steps = own.filter_map(|frame| frame.get("imageOffset")?.as_u64());
    let stack = steps.take(most).collect();
    Some(Ended { signal, stack })
}

/// Where macOS moves a report it has sent on to Apple.
#[cfg(target_os = "macos")]
const SENT_ON: &str = "Retired";

#[cfg(target_os = "macos")]
pub(crate) fn ended(process: u32, binary: &str, most: usize) -> Option<Ended> {
    let reports = std::env::home_dir()?.join("Library/Logs/DiagnosticReports");
    let own = std::env::current_exe().ok()?;
    let own = own.file_name()?.to_str()?.to_owned();
    [reports.join(SENT_ON), reports]
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| is_named(path, &own))
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .find_map(|report| read(&report, process, binary, most))
}

/// A report's file is named for the app it is of, then the moment.
#[cfg(target_os = "macos")]
fn is_named(report: &std::path::Path, app: &str) -> bool {
    let name = report.file_name().and_then(|name| name.to_str());
    let after = name.and_then(|name| name.strip_prefix(app)?.strip_prefix('-'));
    after.is_some_and(|after| after.ends_with(".ips"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "0f3b2c1d4e5f60718293a4b5c6d7e8f9";
    const REPORT: &str = r#"{"app_name":"ducktape","timestamp":"2026-12-24 10:12:01.00 +1300","slice_uuid":"0f3b2c1d-4e5f-6071-8293-a4b5c6d7e8f9","bug_type":"309","name":"ducktape"}
{
  "pid" : 4021,
  "exception" : {"codes":"0x0, 0x0","type":"EXC_CRASH","signal":"SIGABRT"},
  "faultingThread" : 1,
  "threads" : [
    {"id":1,"frames":[{"imageOffset":5,"imageIndex":1}]},
    {"triggered":true,"id":2,"frames":[
      {"imageOffset":35580,"symbol":"__pthread_kill","imageIndex":0},
      {"imageOffset":184220,"imageIndex":1},
      {"imageOffset":4096,"imageIndex":2},
      {"imageOffset":90114,"imageIndex":1}
    ]}
  ],
  "usedImages" : [
    {"source":"P","uuid":"aaaaaaaa-0000-0000-0000-000000000000","name":"libsystem_kernel.dylib"},
    {"source":"P","uuid":"0F3B2C1D-4E5F-6071-8293-A4B5C6D7E8F9","name":"ducktape"},
    {"source":"A"}
  ]
}
"#;

    #[test]
    fn a_report_says_the_signal_and_the_steps_in_our_own_binary_alone() {
        let ended = Ended {
            signal: "SIGABRT".into(),
            stack: vec![184_220, 90_114],
        };
        assert_eq!(read(REPORT, 4021, OWN, 64), Some(ended.clone()));
        let first = Ended {
            stack: vec![184_220],
            ..ended
        };
        assert_eq!(read(REPORT, 4021, OWN, 1), Some(first));
    }

    #[test]
    fn a_report_of_another_run_another_app_or_no_report_is_not_ours() {
        assert_eq!(read(REPORT, 4022, OWN, 64), None);
        assert_eq!(read(REPORT, 4021, &OWN.replace('0', "1"), 64), None);
        for torn in ["", "{}", "{}\n{}", &REPORT[..REPORT.len() / 2]] {
            assert_eq!(read(torn, 4021, OWN, 64), None, "{torn}");
        }
    }
}
