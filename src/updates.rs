use velopack::sources::GithubSource;
use velopack::{UpdateCheck, UpdateManager};

const RELEASE_SOURCE: &str = "https://github.com/dougbadaro/onedesk";

pub fn check_in_background() {
    std::thread::spawn(|| {
        let source = GithubSource::new(RELEASE_SOURCE, None, false);
        let Ok(manager) = UpdateManager::new(source, None, None) else {
            return;
        };
        if let Ok(UpdateCheck::UpdateAvailable(update)) = manager.check_for_updates() {
            match manager.download_updates(&update, None) {
                Ok(()) => println!(
                    "Atualização baixada. Ela será instalada na próxima abertura do OneDesk."
                ),
                Err(error) => eprintln!(
                    "OneDesk: o download da atualização será tentado novamente na próxima abertura ({error})."
                ),
            }
        }
    });
}
