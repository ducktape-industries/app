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
