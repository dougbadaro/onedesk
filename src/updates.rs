use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use native_windows_gui::NoticeSender;
use velopack::sources::GithubSource;
use velopack::{Error, UpdateCheck, UpdateInfo, UpdateManager, VelopackAsset};

const RELEASE_SOURCE: &str = "https://github.com/dougbadaro/onedesk";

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
        self.run(|_, _| match manager() {
            Ok(manager) => {
                if let Some(asset) = manager.get_update_pending_restart() {
                    return State::Ready(asset);
                }
                match manager.check_for_updates() {
                    Ok(UpdateCheck::UpdateAvailable(update)) => State::Available(update),
                    Ok(UpdateCheck::NoUpdateAvailable) => State::Current,
                    Ok(UpdateCheck::RemoteIsEmpty) | Err(_) => {
                        State::Failed("Não foi possível consultar as atualizações.")
                    }
                }
            }
            Err(Error::NotInstalled(_)) => State::Portable,
            Err(_) => State::Failed("Não foi possível abrir o atualizador."),
        });
    }

    pub fn download(&mut self, update: Box<UpdateInfo>) {
        self.state = State::Downloading {
            version: update.TargetFullRelease.Version.clone(),
            percent: 0,
        };
        self.run(move |send, wake| {
            let result = (|| {
                let manager = manager()?;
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
            })();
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
    manager()?.wait_exit_then_apply_updates(asset, false, true, std::iter::empty::<&str>())
}

fn manager() -> Result<UpdateManager, Error> {
    UpdateManager::new(GithubSource::new(RELEASE_SOURCE, None, false), None, None)
}
