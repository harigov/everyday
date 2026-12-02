// Windows release builds must not spawn a console window behind the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    // The app starts itself again, as `__infer`, to read documents in a
    // process of their own (`jatayu_service::infer::parse`): a file that
    // breaks a parser must not take the window, and the vault open in it,
    // down with it. That child runs the worker and nothing of the app, so
    // this is checked before anything else starts.
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("__infer")) {
        return jatayu_service::infer::worker::main();
    }
    #[cfg(unix)]
    jatayu_service::infer::enable_parse();
    jatayu_app_lib::run();
    std::process::ExitCode::SUCCESS
}
