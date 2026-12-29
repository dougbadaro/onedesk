#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod dashboard;
#[cfg(windows)]
mod devices;
#[cfg(windows)]
mod updates;
#[cfg(windows)]
mod windows_app;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
    };

    let mode = std::env::args_os().nth(1);
    let engine = mode
        .as_deref()
        .is_some_and(|mode| mode == "--dashboard-host" || mode == "--dashboard-view");
    if !engine {
        velopack::VelopackApp::build()
            .set_auto_apply_on_startup(false)
            .run();
    }
    if mode.is_none() {
        if let Err(error) = dashboard::run() {
            native_windows_gui::simple_message("OneDesk", &error.to_string());
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    if !engine {
        // CLI launches with redirected streams must keep the handles supplied by the caller.
        unsafe {
            if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
    match windows_app::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("OneDesk: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("O protótipo do OneDesk requer Windows.");
    std::process::ExitCode::FAILURE
}
