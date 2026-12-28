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

mod layout;
mod style;
use layout::{INITIAL_SIZE, Layout, Slot};
use style::{ButtonTone, LabelTone, Theme};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const HOME_STATUS: &str = "Pronto para conectar ou compartilhar.";

pub fn run() -> Result<()> {
    nwg::init()?;
    nwg::Font::set_global_family("Segoe UI")?;
    let vault = Vault::open()?;
    let _lock = vault.lock_dashboard()?;
    let (dashboard, theme) = Dashboard::new(vault)?;
    let dashboard = Rc::new(dashboard);
    let theme_handler = theme.bind(&dashboard.window)?;
    let weak = Rc::downgrade(&dashboard);
    let handler =
        nwg::full_bind_event_handler(&dashboard.window.handle, move |event, _, handle| {
            if let Some(panel) = weak.upgrade() {
                panel.event(event, handle);
            }
        });
    let enter_handlers = [
        style::bind_enter(&dashboard.entered.handle, &dashboard.connect)?,
        style::bind_enter(&dashboard.name.handle, &dashboard.connect)?,
        style::bind_enter(&dashboard.list.handle, &dashboard.join)?,
    ];
    dashboard.window.set_visible(true);
    dashboard.entered.set_focus();
    nwg::dispatch_thread_events();
    for handler in enter_handlers {
        nwg::unbind_raw_event_handler(&handler)?;
    }
    nwg::unbind_event_handler(&handler);
    nwg::unbind_raw_event_handler(&theme_handler)?;
    Ok(())
}

struct Dashboard {
    window: nwg::Window,
    list: nwg::ListBox<String>,
    list_help: nwg::Label,
    empty_list: nwg::Label,
    share_state: nwg::Label,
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
    _fonts: [nwg::Font; 4],
    vault: Vault,
    devices: RefCell<Vec<Device>>,
    outgoing: RefCell<Option<String>>,
    job: RefCell<Option<Job>>,
}

impl Dashboard {
    fn new(vault: Vault) -> Result<(Self, Theme)> {
        let mut window = nwg::Window::default();
        nwg::Window::builder()
            .title("OneDesk")
            .size(INITIAL_SIZE)
            .center(true)
            .flags(nwg::WindowFlags::MAIN_WINDOW)
            .build(&mut window)?;

        let heading = font("Segoe UI", 32, 700)?;
        let section = font("Segoe UI", 23, 600)?;
        let body = font("Segoe UI", 16, 400)?;
        let strong = font("Segoe UI", 16, 600)?;
        let mut theme = Theme::new();
        use ButtonTone::{Primary, Quiet, Secondary};
        use LabelTone::{
            Accent, ConnectionText, Empty, FooterText, LocalText, Logo, Muted, Text, ToolbarText,
        };
        use Slot::*;
        let mut label = |text, slot, font, tone| label(&window, &mut theme, text, slot, font, tone);
        let mut labels = vec![
            label("OD", MarkText, &strong, Logo)?,
            label("OneDesk", Brand, &section, ToolbarText)?,
            label("Este computador", LocalTitle, &section, LocalText)?,
            label("Computadores salvos", DevicesTitle, &section, Text)?,
        ];
        let share_state = label("", ShareStateText, &heading, Accent)?;
        let list_help = label("", DevicesHint, &body, Muted)?;
        let empty_list = label("Nenhum computador salvo", Slot::Empty, &strong, Empty)?;
        let status = label(HOME_STATUS, Status, &body, FooterText)?;

        // Win32 uses the preceding static label as the accessible name of each edit.
        labels.push(label(
            "Convite remoto",
            InviteLabel,
            &strong,
            ConnectionText,
        )?);
        let entered = input(
            &window,
            &mut theme,
            "Cole o convite completo",
            Invite,
            512,
            &body,
        )?;
        let paste = button(&window, &mut theme, "Colar", Paste, &strong, Secondary)?;
        labels.push(self::label(
            &window,
            &mut theme,
            "Nome (opcional)",
            NameLabel,
            &strong,
            ToolbarText,
        )?);
        let name = input(&window, &mut theme, "Ex.: PC da loja", Name, 60, &body)?;

        let mut button = |text, slot, tone| button(&window, &mut theme, text, slot, &strong, tone);
        let connect = button("Conectar e salvar", Connect, Primary)?;
        let share = button("Iniciar compartilhamento", Share, Secondary)?;
        let copy = button("Copiar convite", Copy, Secondary)?;
        let reset = button("Revogar convites anteriores", Revoke, Quiet)?;
        let join = button("Reconectar", Reconnect, Secondary)?;
        let forget = button("Remover", Remove, Quiet)?;
        let stop = button("Encerrar sessão", Stop, Secondary)?;

        let mut list = nwg::ListBox::<String>::default();
        nwg::ListBox::builder()
            .parent(&window)
            .font(Some(&body))
            .build(&mut list)?;
        theme.place(&list.handle, Devices);
        let mut notice = nwg::Notice::default();
        nwg::Notice::builder().parent(&window).build(&mut notice)?;
        let devices = vault.devices()?;
        let dashboard = Self {
            join,
            forget,
            entered,
            paste,
            name,
            connect,
            share,
            copy,
            reset,
            stop,
            window,
            list,
            list_help,
            empty_list,
            share_state,
            status,
            notice,
            _labels: labels,
            _fonts: [heading, section, body, strong],
            vault,
            devices: RefCell::new(devices),
            outgoing: RefCell::new(None),
            job: RefCell::new(None),
        };
        dashboard.refresh_list();
        Ok((dashboard, theme))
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
                SessionKind::Share,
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
            SessionKind::View,
            Some(&invitation),
            remember,
            "Conectando ao outro computador…",
        );
    }

    fn start(
        &self,
        kind: SessionKind,
        input: Option<&str>,
        remember: Option<Device>,
        status: &str,
    ) {
        if self.job.borrow().is_some() {
            return;
        }
        match Job::start(kind, input, remember, self.notice.sender()) {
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
                EngineEvent::Waiting => self
                    .status
                    .set_text("Visualizador desconectado. O compartilhamento continua ativo."),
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
            "Remover computador",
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
        self.list.set_visible(!devices.is_empty());
        self.empty_list.set_visible(devices.is_empty());
        self.list_help.set_text(if devices.is_empty() {
            "Conecte por convite para salvar o primeiro computador."
        } else {
            "Selecione um computador e pressione Enter para reconectar."
        });
        drop(devices);
        self.refresh_buttons();
    }

    fn refresh_buttons(&self) {
        let job = self.job.borrow();
        let busy = job.is_some();
        let sharing = job
            .as_ref()
            .is_some_and(|job| job.kind == SessionKind::Share);
        let invite_ready = self.outgoing.borrow().is_some();
        let selected = self.list.selection().is_some();
        self.join.set_enabled(!busy && selected);
        self.forget.set_enabled(!busy && selected);
        self.connect.set_enabled(!busy);
        self.share.set_enabled(!busy);
        self.reset.set_enabled(!busy);
        self.stop.set_enabled(busy);
        self.copy.set_enabled(invite_ready);
        self.share_state.set_text(if invite_ready {
            "Convite pronto"
        } else if sharing {
            "Preparando convite…"
        } else {
            "Sem convite ativo"
        });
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
    theme: &mut Theme,
    text: &str,
    slot: Slot,
    font: &nwg::Font,
    tone: LabelTone,
) -> Result<nwg::Label> {
    let (x, y, width, height) = initial_rect(slot);
    let mut control = nwg::Label::default();
    let mut builder = nwg::Label::builder()
        .parent(parent)
        .text(text)
        .position((x, y))
        .size((width, height))
        .background_color(theme.label_padding(tone))
        .font(Some(font));
    if matches!(tone, LabelTone::Logo | LabelTone::Empty) {
        builder = builder
            .h_align(nwg::HTextAlign::Center)
            .v_align(nwg::VTextAlign::Center);
    }
    builder.build(&mut control)?;
    theme.label(&control, tone);
    theme.place(&control.handle, slot);
    Ok(control)
}

fn button(
    parent: &nwg::Window,
    theme: &mut Theme,
    text: &str,
    slot: Slot,
    font: &nwg::Font,
    tone: ButtonTone,
) -> Result<nwg::Button> {
    let (x, y, width, height) = initial_rect(slot);
    let mut control = nwg::Button::default();
    nwg::Button::builder()
        .parent(parent)
        .text(text)
        .position((x, y))
        .size((width, height))
        .font(Some(font))
        .build(&mut control)?;
    theme.button(&control, tone);
    theme.place(&control.handle, slot);
    Ok(control)
}

fn input(
    parent: &nwg::Window,
    theme: &mut Theme,
    placeholder: &str,
    slot: Slot,
    limit: usize,
    font: &nwg::Font,
) -> Result<nwg::TextInput> {
    let (x, y, width, height) = initial_rect(slot);
    let mut control = nwg::TextInput::default();
    nwg::TextInput::builder()
        .parent(parent)
        .placeholder_text(Some(placeholder))
        .position((x, y))
        .size((width, height))
        .background_color(style::input_padding())
        .font(Some(font))
        .limit(limit)
        .build(&mut control)?;
    theme.place(&control.handle, slot);
    Ok(control)
}

fn initial_rect(slot: Slot) -> (i32, i32, i32, i32) {
    Layout::new(INITIAL_SIZE.0, INITIAL_SIZE.1).rect(slot)
}

fn font(family: &str, size: u32, weight: u32) -> Result<nwg::Font> {
    let mut font = nwg::Font::default();
    nwg::Font::builder()
        .family(family)
        .size(size)
        .weight(weight)
        .build(&mut font)?;
    Ok(font)
}

enum EngineEvent {
    Invite(String),
    Viewing,
    Waiting,
    Connected,
    Remember(Option<Device>),
    Error(String),
    Closed,
}

struct Job {
    kind: SessionKind,
    process: Child,
    _lifetime: ChildStdin,
    events: Receiver<EngineEvent>,
    remember: Option<Device>,
    closed: u8,
    failed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SessionKind {
    Share,
    View,
}

impl Job {
    fn start(
        kind: SessionKind,
        input: Option<&str>,
        remember: Option<Device>,
        notice: nwg::NoticeSender,
    ) -> io::Result<Self> {
        let mut process = Command::new(std::env::current_exe()?)
            .arg(match kind {
                SessionKind::Share => "--dashboard-host",
                SessionKind::View => "--dashboard-view",
            })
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
            kind,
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
                "Aguardando nova conexão." => EngineEvent::Waiting,
                "Tela conectada." => EngineEvent::Connected,
                _ if Invitation::recognizes(&line) => EngineEvent::Invite(line),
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
