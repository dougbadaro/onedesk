#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod updates;
#[cfg(windows)]
mod windows_app;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    velopack::VelopackApp::build().run();
    updates::check_in_background();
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
