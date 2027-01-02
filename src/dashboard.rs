use std::cell::{Cell, RefCell};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};

use native_windows_gui as nwg;
use onedesk::internet::Invitation;
use onedesk::session::Result;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    IsIconic, KillTimer, SetForegroundWindow, SetTimer, WM_ENDSESSION, WM_TIMER,
};

use crate::devices::{Device, Vault, remember};
use crate::startup;

mod layout;
mod menu;
mod style;
mod tray;
mod update_panel;
mod web;
use layout::{INITIAL_SIZE, Layout, Slot};
use style::{ButtonTone, LabelTone, LibrarySurface, Theme};
use update_panel::UpdatePanel;

const CREATE_NO_WINDOW: u32 = 0x08000000;
const SHARE_ERROR: &str = "Compartilhamento indisponível. Verifique sua conexão com a internet.";
const SHARE_RETRY_TIMER: usize = 0x4F44;
const SHARE_RETRY_MS: u32 = 30_000;

pub fn run(background: bool) -> Result<()> {
    let vault = Vault::open()?;
    let _lock = match vault.lock_dashboard() {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if background || tray::show_existing()? {
                return Ok(());
            }
            return Err(error.into());
        }
        Err(error) => return Err(error.into()),
    };
    nwg::init()?;
    nwg::Font::set_global_family("Segoe UI")?;
    let (dashboard, theme) = Dashboard::new(vault)?;
    let dashboard = Rc::new(dashboard);
    let theme_handler = theme.bind(&dashboard.window)?;
    let weak = Rc::downgrade(&dashboard);
    let handler =
        nwg::full_bind_event_handler(&dashboard.window.handle, move |event, data, handle| {
            if let Some(panel) = weak.upgrade() {
                panel.event(event, data, handle);
                if matches!(
                    event,
                    nwg::Event::OnNotice | nwg::Event::OnButtonClick | nwg::Event::OnWindowClose
                ) {
                    panel.sync_web();
                }
            }
        });
    let tray_target = Rc::downgrade(&dashboard);
    let tray_handler = nwg::bind_raw_event_handler(
        &dashboard.window.handle,
        0x10003,
        move |_, message, w, l| {
            let panel = tray_target.upgrade()?;
            if message == tray::CALLBACK {
                if let Some(action) = panel
                    .tray
                    .action(w, l, || startup::is_enabled().unwrap_or(false))
                {
                    panel.tray_action(action);
                }
            } else if message == panel.tray.taskbar_created {
                panel.tray.restore_icon();
            } else if message == panel.tray.show_message {
                panel.show_window();
            } else if message == WM_TIMER && w == SHARE_RETRY_TIMER {
                panel.start_sharing();
                panel.sync_web();
            } else if message == web::COMMAND {
                panel.process_web_commands();
            } else if message == windows_sys::Win32::UI::WindowsAndMessaging::WM_SIZE {
                panel.resize_web();
                return None;
            } else if message == WM_ENDSESSION && w != 0 {
                nwg::stop_thread_dispatch();
            } else {
                return None;
            }
            Some(0)
        },
    )?;
    let paste_target = Rc::downgrade(&dashboard);
    let enter_handlers = [
        style::bind_viewport(&dashboard.viewport.handle)?,
        style::bind_enter(&dashboard.entered.handle, &dashboard.connect)?,
        style::bind_enter(&dashboard.name.handle, &dashboard.connect)?,
        style::bind_enter(&dashboard.rename_field.handle, &dashboard.save_rename)?,
        style::bind_enter(&dashboard.list.handle, &dashboard.join)?,
        nwg::bind_raw_event_handler(
            &dashboard.entered.handle,
            0x10001,
            move |_, message, _, _| {
                if message != windows_sys::Win32::UI::WindowsAndMessaging::WM_PASTE {
                    return None;
                }
                let dashboard = paste_target.upgrade()?;
                if dashboard.viewer.borrow().is_some() {
                    return None;
                }
                let invitation =
                    nwg::Clipboard::data_text(&dashboard.window).and_then(extract_invite)?;
                dashboard.entered.set_text(&invitation);
                dashboard.start_view(invitation, Some(dashboard.name.text()));
                Some(0)
            },
        )?,
    ];
    let _ = startup::sync(&dashboard.vault);
    dashboard.tray.ensure_visible();
    if !background {
        dashboard.show_window();
    }
    dashboard.start_sharing();
    nwg::dispatch_thread_events();
    // Velopack waits for this process to exit. Stop both engines before it
    // replaces the executable, including when installation starts remotely.
    dashboard.viewer.borrow_mut().take();
    dashboard.host.borrow_mut().take();
    dashboard.web.borrow_mut().take();
    for handler in enter_handlers {
        nwg::unbind_raw_event_handler(&handler)?;
    }
    nwg::unbind_event_handler(&handler);
    nwg::unbind_raw_event_handler(&tray_handler)?;
    nwg::unbind_raw_event_handler(&theme_handler)?;
    Ok(())
}

struct Dashboard {
    web: RefCell<Option<web::Panel>>,
    web_attempted: Cell<bool>,
    web_ready: Rc<Cell<bool>>,
    legacy_controls: Vec<windows_sys::Win32::Foundation::HWND>,
    tray: tray::Tray,
    window: nwg::Window,
    opened: Cell<bool>,
    list: nwg::ListView,
    viewport: nwg::Frame,
    connecting: nwg::Label,
    viewer_connected: Cell<bool>,
    minimize: nwg::Button,
    maximize: nwg::Button,
    close: nwg::Button,
    home_tab: nwg::Button,
    new_tab: nwg::Button,
    session_tab: nwg::Button,
    session_address: nwg::Label,
    session_scale: nwg::Button,
    session_control: nwg::Button,
    stop_viewing: nwg::Button,
    session_zoom: Cell<bool>,
    session_caption: RefCell<String>,
    test_status: RefCell<String>,
    session_control_state: Cell<bool>,
    session_endpoint: Cell<Option<iroh::EndpointId>>,
    session_page: Rc<Cell<bool>>,
    _device_icons: [nwg::ImageList; 2],
    visible_devices: RefCell<Vec<usize>>,
    favorites_only: Rc<Cell<bool>>,
    recent: nwg::Button,
    favorites: nwg::Button,
    updates: UpdatePanel,
    empty_list: nwg::Label,
    empty_title: nwg::Label,
    library_surface: Rc<Cell<LibrarySurface>>,
    share_state: nwg::Label,
    share_availability: Rc<Cell<Option<bool>>>,
    join: nwg::Button,
    rename: nwg::Button,
    rename_field: nwg::TextInput,
    save_rename: nwg::Button,
    cancel_rename: nwg::Button,
    rename_target: RefCell<Option<String>>,
    forget: nwg::Button,
    entered: nwg::TextInput,
    name: nwg::TextInput,
    name_label: nwg::Label,
    edit_name: Cell<bool>,
    paste: nwg::Button,
    connect: nwg::Button,
    retry_share: nwg::Button,
    copy: nwg::Button,
    stop: nwg::Button,
    status: nwg::Label,
    notice: nwg::Notice,
    _chrome_labels: Vec<nwg::Label>,
    home_labels: Vec<nwg::Label>,
    _fonts: [nwg::Font; 7],
    vault: Vault,
    devices: RefCell<Vec<Device>>,
    outgoing: RefCell<Option<String>>,
    host: RefCell<Option<Job>>,
    viewer: RefCell<Option<Job>>,
    incoming: Cell<bool>,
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

        let heading = font("Segoe UI", 22, 600)?;
        let section = font("Segoe UI", 20, 600)?;
        let body = font("Segoe UI", 14, 400)?;
        let strong = font("Segoe UI", 14, 600)?;
        let glyph = font("Segoe UI Symbol", 16, 400)?;
        let category = font("Segoe UI", 14, 600)?;
        let brand = font("Segoe UI", 14, 600)?;
        let tray = tray::Tray::new(
            &window,
            icon(include_bytes!("../assets/windows/onedesk.ico"), 32)?,
        )?;
        let library_surface = Rc::new(Cell::new(LibrarySurface::Empty));
        let session_page = Rc::new(Cell::new(false));
        let share_availability = Rc::new(Cell::new(None));
        let favorites_only = Rc::new(Cell::new(false));
        let web_ready = Rc::new(Cell::new(false));
        let mut theme = Theme::new(
            icon(include_bytes!("../assets/windows/onedesk.ico"), 32)?,
            library_surface.clone(),
            session_page.clone(),
            share_availability.clone(),
            favorites_only.clone(),
            web_ready.clone(),
        );
        use ButtonTone::{Quiet, Secondary};
        use LabelTone::{FooterText, LocalMuted, LocalText, ToolbarText};
        use Slot::*;
        let mut label = |text, slot, font, tone| label(&window, &mut theme, text, slot, font, tone);
        let mut chrome_labels = vec![label("OneDesk", Brand, &brand, ToolbarText)?];
        let labels = vec![label("Este computador", LocalTitle, &heading, LocalText)?];
        let session_address = label("", SessionAddress, &body, LabelTone::ConnectionText)?;
        let share_state = label("", ShareStateText, &body, LocalMuted)?;
        let empty_title = label("", Slot::EmptyTitle, &strong, LocalText)?;
        let empty_list = label("", Slot::Empty, &body, LocalMuted)?;
        let status = label("", Status, &body, FooterText)?;

        // Win32 uses the preceding static label as the accessible name of each edit.
        let address_label = label("Convite remoto", InviteLabel, &strong, LocalMuted)?;
        address_label.set_visible(false);
        chrome_labels.push(address_label);
        let entered = input(
            &window,
            &mut theme,
            "Cole o convite do outro computador",
            Invite,
            512,
            &body,
        )?;
        let paste = button(
            &window,
            &mut theme,
            "Colar e conectar",
            Paste,
            &glyph,
            Quiet,
        )?;
        let name_label = self::label(
            &window,
            &mut theme,
            "Nome opcional",
            NameLabel,
            &body,
            LocalMuted,
        )?;
        let name = input(&window, &mut theme, "Ex.: PC da loja", Name, 60, &body)?;
        let rename_label = self::label(
            &window,
            &mut theme,
            "Novo nome do computador",
            RenameField,
            &body,
            LocalMuted,
        )?;
        rename_label.set_visible(false);
        chrome_labels.push(rename_label);
        let rename_field = input(
            &window,
            &mut theme,
            "Novo nome do computador",
            RenameField,
            60,
            &body,
        )?;

        let minimize = button(&window, &mut theme, "Minimizar", Minimize, &glyph, Quiet)?;
        let maximize = button(
            &window,
            &mut theme,
            "Maximizar ou restaurar",
            Maximize,
            &glyph,
            Quiet,
        )?;
        let close = button(
            &window,
            &mut theme,
            "Fechar",
            Close,
            &glyph,
            ButtonTone::Close,
        )?;
        let connect = button(
            &window,
            &mut theme,
            "Conectar",
            Connect,
            &glyph,
            ButtonTone::Primary,
        )?;
        let mut button = |text, slot, tone| button(&window, &mut theme, text, slot, &body, tone);
        let home_tab = button("Nova conexão", HomeTab, Secondary)?;
        let new_tab = button("Inserir novo endereço", NewTab, Quiet)?;
        let session_tab = button("Sessão", SessionTab, Quiet)?;
        let session_control = button("Alternar controle remoto (F6)", SessionControl, Quiet)?;
        let session_scale = button("Ajustar tela à janela", SessionScale, Quiet)?;
        let stop_viewing = button("Encerrar e fechar sessão", StopViewing, Quiet)?;
        let retry_share = button("Tentar de novo", Copy, Secondary)?;
        let join = button("Reconectar", Reconnect, Secondary)?;
        let rename = button("Renomear", Rename, Secondary)?;
        let save_rename = button("Salvar nome", SaveRename, ButtonTone::Primary)?;
        let cancel_rename = button("Cancelar", CancelRename, Quiet)?;
        let forget = button("Remover", Remove, Quiet)?;
        let stop = button("Encerrar sessão", Stop, Secondary)?;
        let recent = self::button(
            &window,
            &mut theme,
            "Computadores",
            Recent,
            &category,
            Quiet,
        )?;
        let favorites = self::button(
            &window,
            &mut theme,
            "Favoritos",
            Favorites,
            &category,
            Quiet,
        )?;
        let copy = self::button(
            &window,
            &mut theme,
            "Convidar",
            Copy,
            &body,
            ButtonTone::Primary,
        )?;
        let mut viewport = nwg::Frame::default();
        nwg::Frame::builder()
            .parent(&window)
            .flags(nwg::FrameFlags::NONE)
            .build(&mut viewport)?;
        theme.place(&viewport.handle, Viewport);
        let connecting = self::label(
            &window,
            &mut theme,
            "Conectando…",
            Connecting,
            &strong,
            LabelTone::SessionText,
        )?;

        let mut list = nwg::ListView::default();
        nwg::ListView::builder()
            .parent(&window)
            .list_style(nwg::ListViewStyle::Icon)
            .flags(
                nwg::ListViewFlags::VISIBLE
                    | nwg::ListViewFlags::TAB_STOP
                    | nwg::ListViewFlags::SINGLE_SELECTION
                    | nwg::ListViewFlags::NO_HEADER
                    | nwg::ListViewFlags::ALWAYS_SHOW_SELECTION,
            )
            .ex_flags(nwg::ListViewExFlags::FULL_ROW_SELECT)
            .build(&mut list)?;
        style::share_image_lists(&list);
        style::prepare_device_list(&list.handle);
        let device_icons = [device_tiles(&list.handle)?, device_icons(20)?];
        list.set_image_list(Some(&device_icons[0]), nwg::ListViewImageListType::Normal);
        list.set_image_list(Some(&device_icons[1]), nwg::ListViewImageListType::Small);
        style::space_device_tiles(&list);
        style::color_device_list(&list.handle);
        list.insert_column("Computador");
        theme.place(&list.handle, Devices);
        let mut notice = nwg::Notice::default();
        nwg::Notice::builder().parent(&window).build(&mut notice)?;
        let updates = UpdatePanel::new(
            &window,
            &mut theme,
            &section,
            &body,
            &strong,
            notice.sender(),
        )?;
        let devices = vault.devices()?;
        let dashboard = Self {
            web: RefCell::new(None),
            web_attempted: Cell::new(false),
            web_ready,
            legacy_controls: theme.legacy_controls(),
            tray,
            opened: Cell::new(false),
            join,
            rename,
            rename_field,
            save_rename,
            cancel_rename,
            rename_target: RefCell::new(None),
            forget,
            entered,
            paste,
            name,
            name_label,
            edit_name: Cell::new(false),
            connect,
            retry_share,
            copy,
            viewport,
            connecting,
            viewer_connected: Cell::new(false),
            minimize,
            maximize,
            close,
            home_tab,
            new_tab,
            session_tab,
            session_address,
            session_control,
            session_scale,
            stop_viewing,
            session_zoom: Cell::new(false),
            session_caption: RefCell::new(String::new()),
            test_status: RefCell::default(),
            session_control_state: Cell::new(false),
            session_endpoint: Cell::new(None),
            session_page,
            stop,
            window,
            list,
            _device_icons: device_icons,
            visible_devices: RefCell::new(Vec::new()),
            favorites_only,
            recent,
            favorites,
            updates,
            empty_list,
            empty_title,
            library_surface,
            share_state,
            share_availability,
            status,
            notice,
            _chrome_labels: chrome_labels,
            home_labels: labels,
            _fonts: [heading, section, body, strong, glyph, category, brand],
            vault,
            devices: RefCell::new(devices),
            outgoing: RefCell::new(None),
            host: RefCell::new(None),
            viewer: RefCell::new(None),
            incoming: Cell::new(false),
        };
        dashboard.refresh_list();
        Ok((dashboard, theme))
    }

    fn event(&self, event: nwg::Event, data: nwg::EventData, handle: nwg::ControlHandle) {
        use nwg::Event as E;
        if event == E::OnWindowClose && handle == self.window.handle {
            if let nwg::EventData::OnWindowClose(close) = data {
                close.close(false);
            }
            if self.tray.ensure_visible() {
                self.window.set_visible(false);
            } else {
                self.status.set_text(
                    "A bandeja do Windows não está disponível. O OneDesk continua aberto.",
                );
            }
        } else if event == E::OnNotice && handle == self.notice.handle {
            self.poll(SessionKind::Share);
            self.poll(SessionKind::View);
            self.updates.poll(self.session_active());
        } else if matches!(event, E::OnListViewItemChanged | E::OnListViewClick)
            && handle == self.list.handle
        {
            self.refresh_buttons();
        } else if (event == E::OnListViewDoubleClick && handle == self.list.handle)
            || (event == E::OnButtonClick && handle == self.join.handle)
        {
            if self.rename_target.borrow().is_some() {
                return;
            }
            let selected = self
                .selected_device()
                .and_then(|i| self.devices.borrow().get(i).cloned());
            if let Some(device) = selected {
                self.start_view(device.invitation, Some(device.name));
            }
        } else if event == E::OnButtonClick {
            self.button_event(handle);
        }
    }

    fn button_event(&self, handle: nwg::ControlHandle) {
        if handle == self.minimize.handle {
            self.window.minimize();
        } else if handle == self.maximize.handle {
            if unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::IsZoomed(
                    self.window.handle.hwnd().unwrap().cast(),
                )
            } != 0
            {
                self.window.restore();
            } else {
                self.window.maximize();
            }
        } else if handle == self.close.handle {
            self.window.close();
        } else if handle == self.updates.trigger().handle {
            self.open_menu();
        } else if self.updates.dismissed(handle) {
            self.refresh_library_visibility();
        } else if self.updates.action_clicked(handle, self.session_active()) {
            nwg::stop_thread_dispatch();
        } else if handle == self.home_tab.handle {
            self.set_session_page(false);
        } else if handle == self.new_tab.handle {
            self.updates.hide();
            self.set_session_page(false);
            self.entered.set_focus();
        } else if handle == self.session_tab.handle && self.viewer.borrow().is_some() {
            self.set_session_page(true);
        } else if handle == self.session_scale.handle {
            let enlarge = !self.session_zoom.get();
            if self.notify_viewer(
                crate::windows_app::RESIZE_REMOTE_IMAGE,
                usize::from(enlarge),
            ) {
                self.session_zoom.set(enlarge);
                self.session_scale.set_text(if enlarge {
                    "Restaurar tamanho original"
                } else {
                    "Ajustar tela à janela"
                });
            }
        } else if handle == self.session_control.handle {
            self.notify_viewer(
                windows_sys::Win32::UI::WindowsAndMessaging::WM_KEYDOWN,
                windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F6 as usize,
            );
        } else if handle == self.recent.handle || handle == self.favorites.handle {
            let favorites = handle == self.favorites.handle;
            if self.favorites_only.replace(favorites) != favorites {
                self.refresh_list();
            }
        } else if handle == self.paste.handle {
            let invitation = nwg::Clipboard::data_text(&self.window).and_then(extract_invite);
            match invitation {
                Some(invitation) => {
                    self.entered.set_text(&invitation);
                    self.start_view(invitation, Some(self.name.text()));
                }
                None => self.status.set_text(
                    "Copie o convite no painel do outro computador e tente colar novamente.",
                ),
            }
        } else if handle == self.connect.handle {
            self.start_view(self.entered.text(), Some(self.name.text()));
        } else if handle == self.retry_share.handle {
            self.start_sharing();
        } else if handle == self.copy.handle {
            if let Some(invite) = self.outgoing.borrow().as_deref() {
                nwg::Clipboard::set_data_text(&self.window, invite);
                self.status
                    .set_text("Convite copiado. Envie-o só a quem pode controlar este PC.");
            }
        } else if handle == self.stop_viewing.handle || handle == self.stop.handle {
            self.viewer.borrow_mut().take();
            self.set_session_page(false);
            self.status.set_text("Sessão encerrada.");
            if handle == self.stop.handle && self.incoming.get() {
                let sent = self
                    .host
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(|host| host.command("disconnect").is_ok());
                if sent {
                    self.status.set_text("Encerrando a conexão recebida…");
                } else {
                    self.restart_sharing();
                }
            }
            self.refresh_buttons();
        } else if handle == self.forget.handle {
            self.forget_device();
        } else if handle == self.rename.handle {
            if let Some(device) = self
                .selected_device()
                .and_then(|index| self.devices.borrow().get(index).cloned())
            {
                self.rename_target.replace(Some(device.invitation));
                self.rename_field.set_text(&device.name);
                self.refresh_buttons();
                self.rename_field.set_focus();
            }
        } else if handle == self.save_rename.handle {
            self.rename_device();
        } else if handle == self.cancel_rename.handle {
            self.rename_target.take();
            self.refresh_buttons();
            self.list.set_focus();
        }
    }

    fn show_window(&self) {
        let hwnd = self.window.handle.hwnd().unwrap().cast();
        if !self.opened.replace(true) {
            self.window.maximize();
        } else if unsafe { IsIconic(hwnd) } != 0 {
            self.window.restore();
        } else {
            self.window.set_visible(true);
        }
        unsafe { SetForegroundWindow(hwnd) };
        self.open_web(hwnd);
    }

    fn tray_action(&self, action: tray::Action) {
        match action {
            tray::Action::Show => self.show_window(),
            tray::Action::Exit => nwg::stop_thread_dispatch(),
            tray::Action::Startup => {
                let result = startup::is_enabled()
                    .map_err(Into::into)
                    .and_then(|enabled| startup::set_enabled(&self.vault, !enabled));
                if let Err(error) = result {
                    self.show_window();
                    nwg::modal_info_message(
                        &self.window,
                        "Iniciar com o Windows",
                        &format!("Não foi possível alterar a inicialização: {error}"),
                    );
                }
            }
        }
    }

    fn open_menu(&self) {
        use menu::Action;
        let favorite_device = if self.session_page.get() {
            self.session_device()
        } else if self.viewer.borrow().is_none() {
            self.selected_device()
        } else {
            None
        };
        let favorite = favorite_device.and_then(|index| {
            self.devices
                .borrow()
                .get(index)
                .map(|device| device.favorite)
        });
        let Some(action) = menu::choose(
            self.window.handle.hwnd().unwrap().cast(),
            self.updates.trigger().handle.hwnd().unwrap().cast(),
            self.outgoing.borrow().is_some() || self.host.borrow().is_none(),
            self.favorites_only.get(),
            favorite,
        ) else {
            return;
        };
        match action {
            Action::Updates => {
                self.set_session_page(false);
                self.updates.show(true);
                self.refresh_buttons();
                self.refresh_library_visibility();
            }
            Action::Revoke => self.revoke_invitations(),
            Action::LocalInfo => {
                let address = self.outgoing.borrow().as_deref().and_then(device_address);
                let message = address.map_or_else(
                    || "O endereço ainda não está disponível.".to_owned(),
                    |address| {
                        format!(
                            "Endereço deste computador: {address}\n\nPara autorizar o acesso, copie o convite completo em Convidar e envie-o em particular."
                        )
                    },
                );
                nwg::modal_info_message(&self.window, "Este computador", &message);
            }
            Action::Grid | Action::Compact | Action::Rows => {
                self.updates.hide();
                self.set_session_page(false);
                self.list.set_list_style(match action {
                    Action::Grid => nwg::ListViewStyle::Icon,
                    Action::Compact => nwg::ListViewStyle::SmallIcon,
                    _ => nwg::ListViewStyle::Detailed,
                });
                if matches!(action, Action::Grid) {
                    style::space_device_tiles(&self.list);
                }
                self.list.set_column_width(0, -2);
                self.refresh_library_visibility();
            }
            Action::Devices => {
                self.updates.hide();
                self.set_session_page(false);
                self.favorites_only.set(false);
                self.refresh_list();
            }
            Action::ShowFavorites | Action::ShowAll => {
                self.updates.hide();
                self.set_session_page(false);
                self.favorites_only
                    .set(matches!(action, Action::ShowFavorites));
                self.refresh_list();
            }
            Action::AddFavorite | Action::RemoveFavorite => {
                if let Some(index) = favorite_device {
                    self.toggle_favorite(index);
                }
            }
            Action::Name => {
                self.updates.hide();
                self.edit_name.set(true);
                self.set_session_page(false);
                self.name.set_focus();
            }
            Action::Help => {
                nwg::modal_info_message(
                    &self.window,
                    "Ajuda",
                    "Cole o convite completo na barra superior. Clique na imagem para enviar o teclado ao computador remoto. Para voltar ao teclado local, tire o foco da imagem.",
                );
            }
            Action::About => {
                nwg::modal_info_message(
                    &self.window,
                    "Sobre o OneDesk",
                    concat!("OneDesk ", env!("CARGO_PKG_VERSION")),
                );
            }
            Action::Exit => nwg::stop_thread_dispatch(),
        }
    }

    fn notify_viewer(&self, message: u32, parameter: usize) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, PostMessageW};
        unsafe {
            let child = FindWindowExW(
                self.viewport.handle.hwnd().unwrap().cast(),
                std::ptr::null_mut(),
                windows_sys::w!("STATIC"),
                windows_sys::w!("Tela remota"),
            );
            !child.is_null() && PostMessageW(child, message, parameter, 0) != 0
        }
    }

    fn session_active(&self) -> bool {
        self.viewer.borrow().is_some() || self.incoming.get()
    }

    fn start_sharing(&self) {
        let hwnd = self.window.handle.hwnd().unwrap().cast();
        unsafe { KillTimer(hwnd, SHARE_RETRY_TIMER) };
        self.start(SessionKind::Share, None, None, "");
        if self.host.borrow().is_none() {
            self.retry_sharing_later();
        }
    }

    fn retry_sharing_later(&self) {
        let hwnd = self.window.handle.hwnd().unwrap().cast();
        unsafe { SetTimer(hwnd, SHARE_RETRY_TIMER, SHARE_RETRY_MS, None) };
    }

    fn set_session_page(&self, session: bool) {
        if self.session_page.replace(session) && !session {
            self.notify_viewer(
                windows_sys::Win32::UI::WindowsAndMessaging::WM_CANCELMODE,
                0,
            );
        }
        if session {
            self.updates.hide();
        }
        self.refresh_buttons();
        self.refresh_library_visibility();
        style::relayout(&self.window);
    }

    fn restart_sharing(&self) {
        self.host.borrow_mut().take();
        self.outgoing.borrow_mut().take();
        self.incoming.set(false);
        self.start_sharing();
    }

    fn revoke_invitations(&self) {
        if self.confirm(
            "Revogar acessos anteriores",
            "Os computadores pareados com este PC precisarão de um novo convite. Revogar agora?",
        ) {
            match self.vault.reset_invitations() {
                Ok(()) => self.restart_sharing(),
                Err(error) => self
                    .status
                    .set_text(&format!("Não foi possível revogar: {error}")),
            }
        }
    }

    fn job(&self, kind: SessionKind) -> &RefCell<Option<Job>> {
        match kind {
            SessionKind::Share => &self.host,
            SessionKind::View => &self.viewer,
        }
    }

    fn start_view(&self, text: String, name: Option<String>) {
        let Some(invitation) = extract_invite(text) else {
            self.status
                .set_text("Cole o convite completo do outro OneDesk.");
            self.entered.set_focus();
            return;
        };
        if self.viewer.borrow().is_some() {
            return;
        }
        self.rename_target.take();
        let address = device_address(&invitation).unwrap_or_default();
        let title = name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(&address);
        self.session_caption.replace(title.to_owned());
        self.session_address.set_text(&address);
        self.session_endpoint.set(device_endpoint(&invitation));
        self.session_zoom.set(false);
        self.test_status.borrow_mut().clear();
        self.session_control_state.set(false);
        self.viewer_connected.set(false);
        self.session_scale.set_text("Ajustar tela à janela");
        let remember = name.map(|name| Device {
            name,
            invitation: invitation.clone(),
            favorite: false,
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
        let slot = self.job(kind);
        if slot.borrow().is_some() {
            return;
        }
        let parent =
            (kind == SessionKind::View).then(|| self.viewport.handle.hwnd().unwrap() as usize);
        match Job::start(kind, input, remember, parent, self.notice.sender()) {
            Ok(job) => {
                *slot.borrow_mut() = Some(job);
                if kind == SessionKind::View {
                    self.status.set_text(status);
                    self.set_session_page(true);
                }
            }
            Err(error) => {
                if kind == SessionKind::Share {
                    self.share_availability.set(Some(false));
                    self.status.set_text(SHARE_ERROR);
                } else {
                    self.status
                        .set_text(&format!("Não foi possível iniciar: {error}"));
                }
            }
        }
        self.refresh_buttons();
    }

    fn poll(&self, kind: SessionKind) {
        let (events, finished) = {
            let mut job = self.job(kind).borrow_mut();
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
                    self.share_availability.set(Some(true));
                    if self.status.text() == SHARE_ERROR {
                        self.status.set_text("");
                    }
                    self.refresh_buttons();
                    style::invalidate(&self.window);
                }
                EngineEvent::Viewing => {
                    self.incoming.set(true);
                    self.status
                        .set_text("O outro computador está visualizando sua tela.");
                    self.refresh_buttons();
                }
                EngineEvent::Waiting => {
                    self.incoming.set(false);
                    self.status.set_text("");
                    self.refresh_buttons();
                }
                EngineEvent::ControlActive => {
                    self.status
                        .set_text("Controle remoto ativo. Use Encerrar sessão para interromper.");
                }
                EngineEvent::ControlEnded => {
                    if self.incoming.get() {
                        self.status
                            .set_text("Controle encerrado. O visualizador continua conectado.");
                    }
                    self.refresh_buttons();
                }
                EngineEvent::Remember(device) => {
                    self.viewer_connected.set(true);
                    self.refresh_buttons();
                    self.status
                        .set_text("Conectado. Use a aba Sessão para voltar à tela remota.");
                    if let Some(device) = device {
                        let mut next = self.devices.borrow().clone();
                        let saved = remember(&mut next, &device.name, &device.invitation)
                            .and_then(|()| self.vault.save_devices(&next));
                        match saved {
                            Ok(()) => {
                                *self.devices.borrow_mut() = next;
                                self.entered.set_text("");
                                self.name.set_text("");
                                self.edit_name.set(false);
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
                EngineEvent::Error(error) => {
                    if kind == SessionKind::Share {
                        self.share_availability.set(Some(false));
                        self.status.set_text(SHARE_ERROR);
                        style::invalidate(&self.window);
                    } else {
                        self.status.set_text(&error);
                    }
                }
                EngineEvent::TestStatus(status) => *self.test_status.borrow_mut() = status,
                EngineEvent::ViewControl(active) => self.session_control_state.set(active),
                EngineEvent::Connected | EngineEvent::Closed => {}
            }
        }
        if let Some(failed) = finished {
            self.job(kind).borrow_mut().take();
            if kind == SessionKind::Share {
                self.outgoing.borrow_mut().take();
                self.incoming.set(false);
                self.share_availability.set(Some(false));
                self.status.set_text(SHARE_ERROR);
                self.retry_sharing_later();
            } else {
                self.set_session_page(false);
                if !failed {
                    self.status.set_text("Sessão encerrada.");
                }
            }
            self.refresh_buttons();
            style::invalidate(&self.window);
        }
    }

    fn forget_device(&self) {
        let Some(index) = self.selected_device() else {
            return;
        };
        self.forget_device_at(index);
    }

    fn forget_device_at(&self, index: usize) {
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

    fn rename_device(&self) {
        let mut devices = self.devices.borrow().clone();
        let target = self.rename_target.borrow();
        let Some(device) = devices
            .iter_mut()
            .find(|device| target.as_deref() == Some(device.invitation.as_str()))
        else {
            self.status.set_text("O computador não está mais na lista.");
            drop(target);
            self.rename_target.take();
            self.refresh_buttons();
            return;
        };
        drop(target);
        let text = self.rename_field.text();
        let name = text.trim();
        if name.is_empty() || name.chars().any(char::is_control) {
            self.status
                .set_text("Digite um nome válido para o computador.");
            self.rename_field.set_focus();
            return;
        }
        device.name = name.to_owned();
        match self.vault.save_devices(&devices) {
            Ok(()) => {
                *self.devices.borrow_mut() = devices;
                self.rename_target.take();
                self.refresh_list();
                if !self.web_ready.get() {
                    self.list.set_focus();
                }
                self.status.set_text("Computador renomeado.");
            }
            Err(error) => self
                .status
                .set_text(&format!("Não foi possível renomear: {error}")),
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

    fn selected_device(&self) -> Option<usize> {
        style::selected_device_row(&self.list)
            .and_then(|row| self.visible_devices.borrow().get(row).copied())
    }

    fn session_device(&self) -> Option<usize> {
        let endpoint = self.session_endpoint.get()?;
        self.devices
            .borrow()
            .iter()
            .position(|device| device_endpoint(&device.invitation) == Some(endpoint))
    }

    fn toggle_favorite(&self, index: usize) {
        let mut next = self.devices.borrow().clone();
        next[index].favorite = !next[index].favorite;
        match self.vault.save_devices(&next) {
            Ok(()) => {
                *self.devices.borrow_mut() = next;
                self.refresh_list();
            }
            Err(error) => self
                .status
                .set_text(&format!("Não foi possível salvar o favorito: {error}")),
        }
    }

    fn refresh_list(&self) {
        let devices = self.devices.borrow();
        let visible: Vec<_> = (0..devices.len())
            .rev()
            .filter(|&index| !self.favorites_only.get() || devices[index].favorite)
            .collect();
        self.visible_devices.borrow_mut().clear();
        self.list.clear();
        self.visible_devices
            .borrow_mut()
            .extend_from_slice(&visible);
        for index in visible {
            let device = &devices[index];
            let text = if device.favorite {
                format!("★ {}", device.name)
            } else {
                device.name.clone()
            };
            self.list.insert_item(nwg::InsertListViewItem {
                index: None,
                column_index: 0,
                text: Some(text),
                image: Some(0),
            });
        }
        self.list.set_column_width(0, -2);
        drop(devices);
        self.refresh_library_visibility();
        self.refresh_buttons();
    }

    fn refresh_library_visibility(&self) {
        let visible = !self.updates.open() && !self.session_page.get();
        let empty = self.visible_devices.borrow().is_empty();
        self.library_surface.set(if !visible {
            LibrarySurface::Updates
        } else if empty {
            LibrarySurface::Empty
        } else {
            LibrarySurface::Devices
        });
        self.recent.set_visible(visible);
        self.favorites.set_visible(visible);
        for button in [&self.recent, &self.favorites] {
            style::invalidate_control(&button.handle);
        }
        self.refresh_device_actions(visible);
        self.list.set_visible(visible && !empty);
        if visible && !empty {
            style::color_device_list(&self.list.handle);
        }
        self.empty_title.set_visible(visible && empty);
        self.empty_list.set_visible(visible && empty);
        let (title, hint) = if self.favorites_only.get() {
            (
                "Nenhum favorito",
                "Selecione um computador e favorite pelo menu.",
            )
        } else {
            (
                "Nenhum computador salvo",
                "Seu primeiro PC aparece aqui depois de conectar.",
            )
        };
        self.empty_title.set_text(title);
        self.empty_list.set_text(hint);
        style::invalidate(&self.window);
    }

    fn refresh_buttons(&self) {
        let viewing = self.viewer.borrow().is_some();
        let sharing = self.host.borrow().is_some();
        let invite_ready = self.outgoing.borrow().is_some();
        let selected = self.selected_device();
        let home = !self.session_page.get();
        self.refresh_device_actions(home && !self.updates.open());
        for label in &self.home_labels {
            label.set_visible(home);
        }
        self.share_state.set_visible(home);
        let naming = home && !self.updates.open() && self.edit_name.get();
        self.name.set_visible(naming);
        self.name_label.set_visible(naming);
        self.status.set_visible(home);
        self.viewport
            .set_visible(!home && self.viewer_connected.get());
        self.connecting
            .set_visible(!home && !self.viewer_connected.get());
        self.entered.set_visible(home);
        self.session_address.set_visible(!home);
        self.paste.set_visible(home);
        self.connect.set_visible(home);
        for button in [&self.session_scale, &self.session_control] {
            button.set_visible(!home);
        }
        self.new_tab.set_visible(!viewing);
        self.session_tab.set_visible(viewing);
        self.stop_viewing.set_visible(viewing);
        if viewing {
            self.session_tab.set_text(&self.session_caption.borrow());
        }
        self.session_tab.set_enabled(viewing);
        self.paste.set_enabled(!viewing);
        self.rename.set_enabled(!viewing && selected.is_some());
        self.forget.set_enabled(!viewing && selected.is_some());
        self.connect.set_enabled(!viewing);
        self.copy.set_visible(sharing && home);
        self.retry_share.set_visible(!sharing && home);
        self.stop.set_visible(home && self.incoming.get());
        self.copy.set_enabled(invite_ready);
        self.updates.refresh(self.session_active());
        let text = if self.incoming.get() {
            "Sessão recebida em andamento"
        } else if invite_ready {
            "Disponível para acesso"
        } else if sharing {
            "Preparando convite…"
        } else {
            "Indisponível para acesso"
        };
        if self.share_state.text() != text {
            self.share_state.set_text(text);
        }
    }

    fn refresh_device_actions(&self, visible: bool) {
        let editing = self.rename_target.borrow().is_some();
        let selected = visible && !editing && self.selected_device().is_some();
        for button in [&self.join, &self.rename, &self.forget] {
            button.set_visible(selected);
        }
        self.join
            .set_enabled(selected && self.viewer.borrow().is_none());
        self.rename_field.set_visible(visible && editing);
        for button in [&self.save_rename, &self.cancel_rename] {
            button.set_visible(visible && editing);
        }
    }
}

fn device_endpoint(invitation: &str) -> Option<iroh::EndpointId> {
    invitation.split('|').nth(1)?.parse().ok()
}

fn device_address(invitation: &str) -> Option<String> {
    let id = device_endpoint(invitation)?;
    let short = id.fmt_short().to_string().to_uppercase();
    Some(format!(
        "{} {} {}",
        short.get(..2)?,
        short.get(2..6)?,
        short.get(6..)?
    ))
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
    let alignment = if matches!(slot, Slot::Status | Slot::Connecting) {
        nwg::HTextAlign::Center
    } else {
        nwg::HTextAlign::Left
    };
    let builder = nwg::Label::builder()
        .parent(parent)
        .text(text)
        .position((x, y))
        .size((width, height))
        .h_align(alignment)
        .background_color(theme.label_padding(tone))
        .font(Some(font));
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
        .background_color(style::input_padding())
        .position((x, y))
        .size((width, height))
        .font(Some(font))
        .limit(limit)
        .build(&mut control)?;
    style::flatten_input(&control, placeholder);
    theme.place(&control.handle, slot);
    Ok(control)
}

fn icon(bytes: &[u8], size: u32) -> Result<nwg::Icon> {
    let mut icon = nwg::Icon::default();
    nwg::Icon::builder()
        .source_bin(Some(bytes))
        .strict(true)
        .size(Some((size, size)))
        .build(&mut icon)?;
    Ok(icon)
}

fn device_icons(size: i32) -> Result<nwg::ImageList> {
    let mut images = nwg::ImageList::default();
    nwg::ImageList::builder()
        .size((size, size))
        .initial(1)
        .build(&mut images)?;
    images.add_icon(&icon(
        include_bytes!("../mobile/assets/computador.png"),
        size as u32,
    )?);
    Ok(images)
}

fn device_tiles(handle: &nwg::ControlHandle) -> Result<nwg::ImageList> {
    let (width, height) = style::device_tile_size(handle);
    let decoder = nwg::ImageDecoder::new()?;
    let art = decoder.from_stream(include_bytes!("../assets/windows/device-tile.png"))?;
    let tile = decoder
        .resize_image(&art.frame(0)?, [width as u32, height as u32])?
        .as_bitmap()?;
    let mut images = nwg::ImageList::default();
    nwg::ImageList::builder()
        .size((width, height))
        .initial(1)
        .build(&mut images)?;
    if images.add_bitmap(&tile) < 0 {
        return Err(io::Error::other("Não foi possível criar o cartão de computador").into());
    }
    Ok(images)
}

fn initial_rect(slot: Slot) -> (i32, i32, i32, i32) {
    Layout::new(INITIAL_SIZE.0, INITIAL_SIZE.1).rect(slot)
}

fn font(family: &str, size: u32, weight: u32) -> Result<nwg::Font> {
    let mut font = nwg::Font::default();
    nwg::Font::builder()
        .family(family)
        .size_absolute(size)
        .weight(weight)
        .build(&mut font)?;
    Ok(font)
}

enum EngineEvent {
    Invite(String),
    Viewing,
    Waiting,
    ControlActive,
    ControlEnded,
    Connected,
    TestStatus(String),
    ViewControl(bool),
    Remember(Option<Device>),
    Error(String),
    Closed,
}

struct Job {
    process: Child,
    commands: Option<ChildStdin>,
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
        parent: Option<usize>,
        notice: nwg::NoticeSender,
    ) -> io::Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        command.arg(match kind {
            SessionKind::Share => "--dashboard-host",
            SessionKind::View => "--dashboard-view",
        });
        if let Some(parent) = parent {
            command.arg(parent.to_string());
        }
        let mut process = command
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
            commands: Some(stdin),
            events,
            remember,
            closed: 0,
            failed: false,
        })
    }

    fn command(&mut self, command: &str) -> io::Result<()> {
        let stdin = self
            .commands
            .as_mut()
            .ok_or_else(|| io::Error::other("Motor indisponível"))?;
        writeln!(stdin, "{command}")
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.commands.take();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(350);
        while self.process.try_wait().ok().flatten().is_none()
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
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
                "Controle remoto ativo." => EngineEvent::ControlActive,
                "Controle remoto encerrado." => EngineEvent::ControlEnded,
                "Tela conectada." => EngineEvent::Connected,
                _ if line.starts_with("Teste visual: ") => {
                    EngineEvent::TestStatus(line.trim_start_matches("Teste visual: ").to_owned())
                }
                _ if line.starts_with("Estado da aba: OneDesk · ") => EngineEvent::ViewControl(
                    line.starts_with("Estado da aba: OneDesk · Controle ativo"),
                ),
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
