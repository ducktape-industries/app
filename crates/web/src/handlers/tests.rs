use super::*;

#[test]
fn chromium_processes_keep_gpu_available() {
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    for process in ["", "renderer", "gpu-process"] {
        let mut line = command_line_create().expect("a Chromium command line");
        line.append_switch(Some(&"existing-switch".into()));
        app().on_before_command_line_processing(Some(&process.into()), Some(&mut line));
        assert_eq!(line.has_switch(Some(&"disable-gpu".into())), 0);
        assert_eq!(line.has_switch(Some(&"disable-gpu-compositing".into())), 0);
        assert_eq!(line.has_switch(Some(&"existing-switch".into())), 1);
        assert_eq!(line.has_switch(Some(&"noerrdialogs".into())), 1);
    }
}

#[test]
fn only_the_gpu_helper_starting_is_heard_as_one() {
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    let starts = |process: Option<&str>| {
        let line = command_line_create().expect("a Chromium command line");
        if let Some(process) = process {
            line.append_switch_with_value(Some(&"type".into()), Some(&process.into()));
        }
        starts_the_gpu_helper(&line)
    };
    assert!(starts(Some("gpu-process")));
    for other in [None, Some("renderer"), Some("utility"), Some("zygote")] {
        assert!(!starts(other), "{other:?}");
    }
}

#[test]
fn chromium_runs_on_x11_where_a_display_exists() {
    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    let platform: CefString = "ozone-platform".into();
    let chosen = |display: bool, given: Option<&str>| {
        let mut line = command_line_create().expect("a Chromium command line");
        if let Some(given) = given {
            line.append_switch_with_value(Some(&platform), Some(&given.into()));
        }
        ozone(&mut line, display);
        match line.has_switch(Some(&platform)) {
            0 => None,
            _ => Some(CefString::from(&line.switch_value(Some(&platform))).to_string()),
        }
    };
    assert_eq!(chosen(true, None).as_deref(), Some("x11"));
    assert_eq!(chosen(false, None), None);
    assert_eq!(chosen(true, Some("headless")).as_deref(), Some("headless"));
}

#[test]
fn only_the_page_with_the_keys_can_accept_browser_focus() {
    let shared = Rc::new(Shared::new(Default::default(), "about:blank", false, 1.));
    let focus = page_client(&shared).focus_handler().unwrap();
    for source in [FocusSource::NAVIGATION, FocusSource::SYSTEM] {
        assert_eq!(focus.on_set_focus(None, source), 1);
        shared.set_focus(true);
        assert_eq!(focus.on_set_focus(None, source), 0);
        shared.set_focus(false);
        assert_eq!(focus.on_set_focus(None, source), 1);
    }
    assert_eq!(shared.take_focus.get(), None);
    shared.set_focus(true);
    for next in [true, false] {
        focus.on_take_focus(None, c_int::from(next));
        assert_eq!(shared.take_focus.take(), Some(next));
    }
}
