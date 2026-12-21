// ducktape-app: the desktop binary; the app itself is the ducktape_app library. On macOS and Linux
// it first answers the verbs the halo it runs calls this program image with.
fn main() -> std::process::ExitCode {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if let Some(code) = halo_node::child_verb() {
        return code;
    }
    ducktape_app::main();
    std::process::ExitCode::SUCCESS
}
