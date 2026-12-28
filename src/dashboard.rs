use std::cell::RefCell;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};

use native_windows_gui as nwg;
use onedesk::internet::Invitation;
use onedesk::session::Result;

use crate::devices::{Device, Vault, remember};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const HOME_STATUS: &str = "Pronto para compartilhar ou conectar.";

pub fn run() -> Result<()> {
    nwg::init()?;
    nwg::Font::set_global_family("Segoe UI")?;
    let vault = Vault::open()?;
    let _lock = vault.lock_dashboard()?;
    let dashboard = Rc::new(Dashboard::new(vault)?);
    let weak = Rc::downgrade(&dashboard);
    let handler =
        nwg::full_bind_event_handler(&dashboard.window.handle, move |event, _, handle| {
            if let Some(panel) = weak.upgrade() {
                panel.event(event, handle);
            }
        });
    nwg::dispatch_thread_events();
    nwg::unbind_event_handler(&handler);
    Ok(())
}

struct Dashboard {
    window: nwg::Window,
    list: nwg::ListBox<String>,
    list_help: nwg::Label,
    join: nwg::Button,
    forget: nwg::Button,
    entered: nwg::TextInput,
    name: nwg::TextInput,
    paste: nwg::Button,
    connect: nwg::Button,
    share: nwg::Button,
    copy: nwg::Button,
    reset: nwg::Button,
    stop: nwg::Button,
    status: nwg::Label,
    notice: nwg::Notice,
    _labels: Vec<nwg::Label>,
    _fonts: [nwg::Font; 2],
    vault: Vault,
    devices: RefCell<Vec<Device>>,
    outgoing: RefCell<Option<String>>,
    job: RefCell<Option<Job>>,
}

impl Dashboard {
    fn new(vault: Vault) -> Result<Self> {
        let mut window = nwg::Window::default();
        nwg::Window::builder()
            .title(concat!("OneDesk ", env!("CARGO_PKG_VERSION")))
            .size((804, 514))
            .center(true)
            .flags(
                nwg::WindowFlags::WINDOW
                    | nwg::WindowFlags::MINIMIZE_BOX
                    | nwg::WindowFlags::VISIBLE,
            )
            .build(&mut window)?;
        let mut heading = nwg::Font::default();
        let mut section = nwg::Font::default();
        nwg::Font::builder()
            .family("Segoe UI")
            .size(32)
            .weight(700)
            .build(&mut heading)?;
        nwg::Font::builder()
            .family("Segoe UI")
            .size(18)
            .weight(600)
            .build(&mut section)?;

        let labels = vec![
            label(&window, "OneDesk", (24, 17), (750, 46), Some(&heading))?,
            label(
                &window,
                "Compartilhamento de tela pela internet",
                (26, 66),
                (740, 24),
                None,
            )?,
            label(
                &window,
                "Computadores salvos",
                (24, 112),
                (323, 30),
                Some(&section),
            )?,
            label(
                &window,
                "Conectar por convite",
                (374, 112),
                (404, 30),
                Some(&section),
            )?,
            label(
                &window,
                "Nome para salvar (opcional)",
                (374, 188),
                (400, 20),
                None,
            )?,
            label(
                &window,
                "Compartilhar esta tela",
                (374, 307),
                (404, 30),
                Some(&section),
            )?,
            label(
                &window,
                "O acesso fica disponível enquanto você mantiver o compartilhamento ativo.",
                (374, 339),
                (400, 43),
                None,
            )?,
        ];
        let mut list = nwg::ListBox::<String>::default();
        nwg::ListBox::builder()
            .parent(&window)
            .position((24, 153))
            .size((323, 231))
            .build(&mut list)?;
        let list_help = label(&window, "", (24, 393), (323, 26), None)?;
        let status = label(&window, HOME_STATUS, (24, 470), (630, 43), None)?;
        let mut notice = nwg::Notice::default();
        nwg::Notice::builder().parent(&window).build(&mut notice)?;
        let devices = vault.devices()?;
        let dashboard = Self {
            join: button(&window, "Conectar", (24, 421), (156, 34))?,
            forget: button(&window, "Esquecer", (190, 421), (157, 34))?,
            entered: input(&window, "Convite do outro computador", (374, 150), 323, 512)?,
            paste: button(&window, "Colar", (705, 149), (73, 31))?,
            name: input(&window, "Ex.: PC da loja", (374, 211), 404, 60)?,
            connect: button(&window, "Conectar e salvar", (374, 253), (404, 35))?,
            share: button(&window, "Iniciar compartilhamento", (374, 386), (235, 35))?,
            copy: button(&window, "Copiar convite", (618, 386), (160, 35))?,
            reset: button(
                &window,
                "Revogar convites anteriores",
                (374, 429),
                (240, 29),
            )?,
            stop: button(&window, "Encerrar", (666, 469), (112, 32))?,
            window,
            list,
            list_help,
            status,
            notice,
            _labels: labels,
            _fonts: [heading, section],
            vault,
            devices: RefCell::new(devices),
            outgoing: RefCell::new(None),
            job: RefCell::new(None),
        };
        dashboard.refresh_list();
        dashboard.refresh_buttons();
        Ok(dashboard)
    }

    fn event(&self, event: nwg::Event, handle: nwg::ControlHandle) {
        use nwg::Event as E;
        if event == E::OnWindowClose && handle == self.window.handle {
            self.job.borrow_mut().take();
            nwg::stop_thread_dispatch();
        } else if event == E::OnNotice && handle == self.notice.handle {
            self.poll();
        } else if event == E::OnListBoxSelect && handle == self.list.handle {
            self.refresh_buttons();
        } else if (event == E::OnListBoxDoubleClick && handle == self.list.handle)
            || (event == E::OnButtonClick && handle == self.join.handle)
        {
            let selected = self
                .list
                .selection()
                .and_then(|i| self.devices.borrow().get(i).cloned());
            if let Some(device) = selected {
                self.start_view(device.invitation, None);
            }
        } else if event == E::OnButtonClick {
            self.button_event(handle);
        }
    }

    fn button_event(&self, handle: nwg::ControlHandle) {
        if handle == self.paste.handle {
            let invitation = nwg::Clipboard::data_text(&self.window).and_then(extract_invite);
            match invitation {
                Some(invitation) => {
                    self.entered.set_text(&invitation);
                    self.name.set_focus();
                    self.status
                        .set_text("Convite colado. Escolha um nome ou conecte para salvar.");
                }
                None => self.status.set_text(
                    "Copie o convite no painel do outro computador e tente colar novamente.",
                ),
            }
        } else if handle == self.connect.handle {
            self.start_view(self.entered.text(), Some(self.name.text()));
        } else if handle == self.share.handle {
            self.start(
                "--dashboard-host",
                None,
                None,
                "Preparando compartilhamento pela internet…",
            );
        } else if handle == self.copy.handle {
            if let Some(invite) = self.outgoing.borrow().as_deref() {
                nwg::Clipboard::set_data_text(&self.window, invite);
                self.status
                    .set_text("Convite copiado. Envie-o em particular a quem vai visualizar.");
            }
        } else if handle == self.stop.handle {
            self.job.borrow_mut().take();
            self.outgoing.borrow_mut().take();
            self.status.set_text("Sessão encerrada.");
            self.refresh_buttons();
        } else if handle == self.forget.handle {
            self.forget_device();
        } else if handle == self.reset.handle {
            let yes = self.confirm("Revogar acessos anteriores", "Os computadores pareados com este PC precisarão de um novo convite. Revogar agora?");
            if yes {
                match self.vault.reset_invitations() {
                    Ok(()) => self.status.set_text("Convites anteriores revogados. Inicie o compartilhamento para gerar outro."),
                    Err(error) => self.status.set_text(&format!("Não foi possível revogar: {error}")),
                }
            }
        }
    }

    fn start_view(&self, text: String, name: Option<String>) {
        let Some(invitation) = extract_invite(text) else {
            self.status
                .set_text("Cole o convite completo do outro OneDesk.");
            self.entered.set_focus();
            return;
        };
        let remember = name.map(|name| Device {
            name,
            invitation: invitation.clone(),
        });
        self.start(
            "--dashboard-view",
            Some(&invitation),
            remember,
            "Conectando ao outro computador…",
        );
    }

    fn start(&self, mode: &str, input: Option<&str>, remember: Option<Device>, status: &str) {
        if self.job.borrow().is_some() {
            return;
        }
        match Job::start(mode, input, remember, self.notice.sender()) {
            Ok(job) => {
                *self.job.borrow_mut() = Some(job);
                self.status.set_text(status);
            }
            Err(error) => self
                .status
                .set_text(&format!("Não foi possível iniciar: {error}")),
        }
        self.refresh_buttons();
    }

    fn poll(&self) {
        let (events, finished) = {
            let mut job = self.job.borrow_mut();
            let Some(job) = job.as_mut() else { return };
            let mut events = Vec::new();
            for message in job.events.try_iter() {
                match message {
                    EngineEvent::Closed => job.closed += 1,
                    EngineEvent::Error(error) => {
                        job.failed = true;
                        events.push(EngineEvent::Error(error));
                    }
                    EngineEvent::Connected => {
                        events.push(EngineEvent::Remember(job.remember.take()))
                    }
                    other => events.push(other),
                }
            }
            let finished = (job.closed == 2).then_some(job.failed);
            (events, finished)
        };
        for event in events {
            match event {
                EngineEvent::Invite(invite) => {
                    *self.outgoing.borrow_mut() = Some(invite);
                    self.status.set_text(
                        "Compartilhamento ativo. Copie o convite ou aguarde um computador salvo.",
                    );
                    self.refresh_buttons();
                }
                EngineEvent::Viewing => self
                    .status
                    .set_text("O outro computador está visualizando sua tela."),
                EngineEvent::Remember(device) => {
                    self.status
                        .set_text("Conectado. A transmissão abriu em uma janela separada.");
                    if let Some(device) = device {
                        let mut next = self.devices.borrow().clone();
                        let saved = remember(&mut next, &device.name, &device.invitation)
                            .and_then(|()| self.vault.save_devices(&next));
                        match saved {
                            Ok(()) => {
                                *self.devices.borrow_mut() = next;
                                self.entered.set_text("");
                                self.name.set_text("");
                                self.refresh_list();
                                self.status
                                    .set_text("Conectado. O computador foi salvo na lista.");
                            }
                            Err(error) => self
                                .status
                                .set_text(&format!("Conectado. Não foi possível salvar: {error}")),
                        }
                    }
                }
                EngineEvent::Error(error) => self.status.set_text(&error),
                EngineEvent::Connected | EngineEvent::Closed => {}
            }
        }
        if let Some(failed) = finished {
            self.job.borrow_mut().take();
            self.outgoing.borrow_mut().take();
            if !failed {
                self.status.set_text("Sessão encerrada.");
            }
            self.refresh_buttons();
        }
    }

    fn forget_device(&self) {
        let Some(index) = self.list.selection() else {
            return;
        };
        if !self.confirm(
            "Esquecer computador",
            "Remover este computador da lista de conexões salvas?",
        ) {
            return;
        }
        let mut next = self.devices.borrow().clone();
        if index >= next.len() {
            return;
        }
        next.remove(index);
        match self.vault.save_devices(&next) {
            Ok(()) => {
                *self.devices.borrow_mut() = next;
                self.refresh_list();
                self.status.set_text("Computador removido da lista.");
            }
            Err(error) => self
                .status
                .set_text(&format!("Não foi possível remover: {error}")),
        }
    }

    fn confirm(&self, title: &str, message: &str) -> bool {
        nwg::modal_message(
            &self.window,
            &nwg::MessageParams {
                title,
                content: message,
                buttons: nwg::MessageButtons::YesNo,
                icons: nwg::MessageIcons::Question,
            },
        ) == nwg::MessageChoice::Yes
    }

    fn refresh_list(&self) {
        let devices = self.devices.borrow();
        self.list
            .set_collection(devices.iter().map(|device| device.name.clone()).collect());
        self.list_help.set_text(if devices.is_empty() {
            "Os computadores aparecem após a primeira conexão."
        } else {
            "Dê dois cliques em um computador para conectar."
        });
        drop(devices);
        self.refresh_buttons();
    }

    fn refresh_buttons(&self) {
        let busy = self.job.borrow().is_some();
        let selected = self.list.selection().is_some();
        self.join.set_enabled(!busy && selected);
        self.forget.set_enabled(!busy && selected);
        self.connect.set_enabled(!busy);
        self.share.set_enabled(!busy);
        self.reset.set_enabled(!busy);
        self.stop.set_enabled(busy);
        self.copy.set_enabled(self.outgoing.borrow().is_some());
    }
}

fn extract_invite(text: String) -> Option<String> {
    if text.len() > 512 {
        return None;
    }
    let compact: String = text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    compact.parse::<Invitation>().ok().map(|_| compact)
}

fn label(
    parent: &nwg::Window,
    text: &str,
    position: (i32, i32),
    size: (i32, i32),
    font: Option<&nwg::Font>,
) -> Result<nwg::Label> {
    let mut control = nwg::Label::default();
    nwg::Label::builder()
        .parent(parent)
        .text(text)
        .position(position)
        .size(size)
        .font(font)
        .build(&mut control)?;
    Ok(control)
}

fn button(
    parent: &nwg::Window,
    text: &str,
    position: (i32, i32),
    size: (i32, i32),
) -> Result<nwg::Button> {
    let mut control = nwg::Button::default();
    nwg::Button::builder()
        .parent(parent)
        .text(text)
        .position(position)
        .size(size)
        .build(&mut control)?;
    Ok(control)
}

fn input(
    parent: &nwg::Window,
    placeholder: &str,
    position: (i32, i32),
    width: i32,
    limit: usize,
) -> Result<nwg::TextInput> {
    let mut control = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(parent)
        .placeholder_text(Some(placeholder))
        .position(position)
        .size((width, 27))
        .limit(limit)
        .build(&mut control)?;
    Ok(control)
}

enum EngineEvent {
    Invite(String),
    Viewing,
    Connected,
    Remember(Option<Device>),
    Error(String),
    Closed,
}

struct Job {
    process: Child,
    _lifetime: ChildStdin,
    events: Receiver<EngineEvent>,
    remember: Option<Device>,
    closed: u8,
    failed: bool,
}

impl Job {
    fn start(
        mode: &str,
        input: Option<&str>,
        remember: Option<Device>,
        notice: nwg::NoticeSender,
    ) -> io::Result<Self> {
        let mut process = Command::new(std::env::current_exe()?)
            .arg(mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let mut stdin = process.stdin.take().expect("The engine uses piped input");
        if let Some(invite) = input
            && let Err(error) = writeln!(stdin, "{invite}")
        {
            let _ = process.kill();
            let _ = process.wait();
            return Err(error);
        }
        let (send, events) = mpsc::channel();
        read_engine(
            process.stdout.take().expect("The engine uses piped output"),
            send.clone(),
            notice,
            false,
        );
        read_engine(
            process.stderr.take().expect("The engine uses piped errors"),
            send,
            notice,
            true,
        );
        Ok(Self {
            process,
            _lifetime: stdin,
            events,
            remember,
            closed: 0,
            failed: false,
        })
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if self.process.try_wait().ok().flatten().is_none() {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}

fn read_engine(
    pipe: impl Read + Send + 'static,
    send: Sender<EngineEvent>,
    notice: nwg::NoticeSender,
    errors: bool,
) {
    std::thread::spawn(move || {
        for line in BufReader::new(pipe)
            .lines()
            .map_while(std::result::Result::ok)
        {
            let event = match line.as_str() {
                "Visualizador autorizado." => EngineEvent::Viewing,
                "Tela conectada." => EngineEvent::Connected,
                _ if line.starts_with("onedesk1|") => EngineEvent::Invite(line),
                _ if errors && !line.is_empty() => {
                    EngineEvent::Error(line.chars().take(250).collect())
                }
                _ => continue,
            };
            if send.send(event).is_err() {
                return;
            }
            notice.notice();
        }
        let _ = send.send(EngineEvent::Closed);
        notice.notice();
    });
}
