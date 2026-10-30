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
        assert_eq!(line.has_switch(Some(&"process-per-site".into())), 1);
    }
}
