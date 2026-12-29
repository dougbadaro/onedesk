use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use native_windows_gui::NoticeSender;
use velopack::sources::{GithubSource, HttpSource};
use velopack::{Error, HttpOptions, UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset};

const RELEASE_SOURCE: &str = "https://github.com/dougbadaro/onedesk";

fn direct(version: Option<&str>) -> Result<UpdateManager, Error> {
    let (url, timeout) = if let Some(version) = version {
        (
            format!("{RELEASE_SOURCE}/releases/download/v{version}"),
            180_000,
        )
    } else {
        (format!("{RELEASE_SOURCE}/releases/latest/download"), 12_000)
    };
    let source = HttpSource::new_with_options(
        url,
        HttpOptions {
            Headers: vec![],
            TimeoutMilliseconds: timeout,
        },
    );
    UpdateManager::new(source, None, None)
}

fn log(phase: &str, started: Instant, result: &str) {
    let _ = (|| -> io::Result<()> {
        let path = log_path()?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs();
        let mut log = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(
            log,
            "{now} v{} {phase} {}ms {result}",
            env!("CARGO_PKG_VERSION"),
            started.elapsed().as_millis()
        )
    })();
}

fn log_path() -> io::Result<PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::other("LOCALAPPDATA indisponível"))?;
    let directory = PathBuf::from(root)
        .join("OneDesk.DougBadaro-data")
        .join("diagnosticos");
    std::fs::create_dir_all(&directory)?;
    Ok(directory.join("OneDesk-atualizacoes.log"))
}

fn category(error: &Error) -> String {
    match error {
        Error::Network(network) => {
            // Keep proxy names, filesystem paths and redirected URLs out of exported logs.
            let detail = network.to_string().to_ascii_lowercase();
            for status in [401, 403, 404, 408, 429, 500, 502, 503, 504] {
                if detail.contains(&format!("status {status}"))
                    || detail.contains(&format!("status code {status}"))
                {
                    return format!("http_{status}");
                }
            }
            for (needle, label) in [
                ("timeout", "timeout"),
                ("timed out", "timeout"),
                ("dns", "dns"),
                ("certificate", "certificate"),
                ("tls", "tls"),
                ("connect", "connection"),
            ] {
                if detail.contains(needle) {
                    return label.to_owned();
                }
            }
            "network".to_owned()
        }
        Error::Json(_) => "invalid_feed".to_owned(),
        Error::ChecksumInvalid(..) => "checksum".to_owned(),
        Error::SizeInvalid(..) => "package_size".to_owned(),
        Error::NotInstalled(_) => "portable".to_owned(),
        Error::Io(error) => format!("io_{:?}", error.kind()),
        Error::Win32(_) => "win32".to_owned(),
        _ => "updater_error".to_owned(),
    }
}

fn check_source(
    phase: &str,
    source: impl FnOnce() -> Result<UpdateManager, Error>,
) -> Result<UpdateCheck, Error> {
    let started = Instant::now();
    let result = source().and_then(|manager| manager.check_for_updates());
    let summary = match &result {
        Ok(UpdateCheck::UpdateAvailable(update)) => {
            format!("available_v{}", update.TargetFullRelease.Version)
        }
        Ok(UpdateCheck::NoUpdateAvailable) => "current".to_owned(),
        Ok(UpdateCheck::RemoteIsEmpty) => "empty".to_owned(),
        Err(error) => category(error),
    };
    log(phase, started, &summary);
    result
}

pub fn diagnose() -> io::Result<()> {
    let path = log_path()?;
    log("manual_test", Instant::now(), "started");
    let parent = path.parent().unwrap().to_path_buf();
    thread::spawn(|| {
        let _ = check_source("test_direct", || direct(None));
        let _ = check_source("test_github_api", manager);
        log("manual_test", Instant::now(), "finished");
    });
    Command::new("explorer.exe").arg(parent).spawn()?;
    Ok(())
}

pub enum State {
    Checking,
    Current,
    Portable,
    Available(Box<UpdateInfo>),
    Downloading { version: String, percent: i16 },
    Ready(VelopackAsset),
    Failed(&'static str),
}

enum Event {
    State(State),
    Progress(i16),
}

pub struct Updates {
    pub state: State,
    events: Receiver<Event>,
    send: Sender<Event>,
    wake: NoticeSender,
}

impl Updates {
    pub fn new(wake: NoticeSender) -> Self {
        let (send, events) = mpsc::channel();
        let mut updates = Self {
            state: State::Checking,
            events,
            send,
            wake,
        };
        updates.check();
        updates
    }

    pub fn check(&mut self) {
        self.state = State::Checking;
        self.run(|_, _| match direct(None) {
            Ok(manager) => {
                if let Some(asset) = manager.get_update_pending_restart() {
                    return State::Ready(asset);
                }
                let primary = check_source("check_direct", || Ok(manager));
                let result = match primary {
                    Ok(UpdateCheck::RemoteIsEmpty) | Err(_) => {
                        check_source("check_github_api", self::manager)
                    }
                    result => result,
                };
                match result {
                    Ok(UpdateCheck::UpdateAvailable(update)) => State::Available(update),
                    Ok(UpdateCheck::NoUpdateAvailable) => State::Current,
                    Ok(UpdateCheck::RemoteIsEmpty) | Err(_) => {
                        State::Failed("Não foi possível consultar as atualizações.")
                    }
                }
            }
            Err(error) => {
                log("open_manager", Instant::now(), &category(&error));
                if matches!(error, Error::NotInstalled(_)) {
                    State::Portable
                } else {
                    State::Failed("Não foi possível abrir o atualizador.")
                }
            }
        });
    }

    pub fn download(&mut self, update: Box<UpdateInfo>) {
        self.state = State::Downloading {
            version: update.TargetFullRelease.Version.clone(),
            percent: 0,
        };
        self.run(move |send, wake| {
            let fetch = |phase, manager: Result<UpdateManager, Error>| {
                let started = Instant::now();
                let result = manager.and_then(|manager| {
                    let (progress, values) = mpsc::channel();
                    thread::scope(|scope| {
                        scope.spawn(move || {
                            for value in values {
                                if send.send(Event::Progress(value)).is_err() {
                                    break;
                                }
                                wake.notice();
                            }
                        });
                        manager.download_updates(&update, Some(progress))
                    })
                });
                log(
                    phase,
                    started,
                    &result
                        .as_ref()
                        .map_or_else(category, |()| "verified".to_owned()),
                );
                result
            };
            let result = fetch(
                "download_direct",
                direct(Some(&update.TargetFullRelease.Version)),
            )
            .or_else(|error| {
                if matches!(error, Error::Network(_)) {
                    fetch("download_github_api", manager())
                } else {
                    Err(error)
                }
            });
            match result {
                Ok(()) => State::Ready(update.TargetFullRelease),
                Err(_) => State::Failed("Falha ao baixar. Verifique a conexão e tente novamente."),
            }
        });
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        for event in self.events.try_iter() {
            match event {
                Event::State(state) => self.state = state,
                Event::Progress(value) => {
                    if let State::Downloading { percent, .. } = &mut self.state {
                        *percent = (*percent).max(value.clamp(0, 100));
                    }
                }
            }
            changed = true;
        }
        changed
    }

    fn run(&self, work: impl FnOnce(&Sender<Event>, &NoticeSender) -> State + Send + 'static) {
        let send = self.send.clone();
        let wake = self.wake;
        thread::spawn(move || {
            let state = work(&send, &wake);
            if send.send(Event::State(state)).is_ok() {
                wake.notice();
            }
        });
    }
}

pub fn install(asset: &VelopackAsset) -> Result<(), Error> {
    let started = Instant::now();
    let result = direct(None).and_then(|manager| {
        manager.wait_exit_then_apply_updates(asset, false, true, std::iter::empty::<&str>())
    });
    log(
        "install",
        started,
        &result
            .as_ref()
            .map_or_else(category, |()| "installer_started".to_owned()),
    );
    result
}

fn manager() -> Result<UpdateManager, Error> {
    UpdateManager::new(GithubSource::new(RELEASE_SOURCE, None, false), None, None)
}
