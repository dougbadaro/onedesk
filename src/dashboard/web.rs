use std::borrow::Cow;
use std::cell::Cell;
use std::num::NonZeroIsize;
use std::sync::mpsc::{Receiver, sync_channel};

use native_windows_gui as nwg;
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use serde::Deserialize;
use serde_json::json;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, IsWindowVisible, PostMessageW, SW_HIDE, ShowWindow, WM_APP,
};
use wry::dpi::{PhysicalPosition, PhysicalSize};

use super::{Dashboard, device_endpoint, layout, style};

pub(super) const COMMAND: u32 = WM_APP + 14;
const PAGE: &str = "onedesk://localhost/";
const WEBVIEW_ORIGIN: &str = "http://onedesk.localhost/";

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Action {
    Ready,
    Home,
    Session,
    Connect { invite: String, name: String },
    Paste,
    CopyInvite,
    Retry,
    Reconnect { id: String },
    Rename { id: String, name: String },
    Favorite { id: String },
    Remove { id: String },
    Measure,
    Control,
    Scale,
    EndSession,
    EndIncoming,
    Revoke,
    Updates,
    ApplyUpdate,
    About,
    Exit,
}

struct NativeWindow(HWND);

impl HasWindowHandle for NativeWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0 as isize).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
        // The NWG dashboard owns the HWND and outlives the child WebView.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

pub(super) struct Panel {
    webview: wry::WebView,
    commands: Receiver<Action>,
    bounds: Cell<Option<wry::Rect>>,
    last: String,
}

impl Panel {
    fn new(hwnd: HWND) -> wry::Result<Self> {
        let (send, commands) = sync_channel(32);
        let webview = wry::WebViewBuilder::new()
            .with_incognito(true)
            .with_background_color((32, 32, 37, 255))
            .with_visible(false)
            .with_hotkeys_zoom(false)
            .with_custom_protocol("onedesk".into(), |_, request| {
                if request.uri() == PAGE && request.method() == wry::http::Method::GET {
                    wry::http::Response::builder()
                        .header("Content-Type", "text/html; charset=utf-8")
                        .body(Cow::Borrowed(include_bytes!("web.html").as_slice()))
                        .expect("response uses fixed headers")
                } else {
                    wry::http::Response::builder()
                        .status(404)
                        .body(Cow::Borrowed([].as_slice()))
                        .expect("response uses fixed status")
                }
            })
            .with_url(PAGE)
            .with_navigation_handler(|url| url == WEBVIEW_ORIGIN)
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_ipc_handler(move |request: wry::http::Request<String>| {
                if request.uri() != WEBVIEW_ORIGIN || request.body().len() > 4096 {
                    return;
                }
                if let Ok(action) = serde_json::from_str::<Action>(request.body())
                    && send.try_send(action).is_ok()
                {
                    unsafe { PostMessageW(hwnd, COMMAND, 0, 0) };
                }
            })
            .build_as_child(&NativeWindow(hwnd))?;
        Ok(Self {
            webview,
            commands,
            bounds: Cell::new(None),
            last: String::new(),
        })
    }

    fn resize(&self, hwnd: HWND, session: bool) {
        let mut client = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut client) } == 0 {
            return;
        }
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
        let height = if session {
            (layout::WEB_SESSION_HEIGHT * dpi + 48) / 96
        } else {
            client.bottom
        };
        let bounds = wry::Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: PhysicalSize::new(client.right.max(1) as u32, height.max(1) as u32).into(),
        };
        if self.bounds.get() != Some(bounds) && self.webview.set_bounds(bounds).is_ok() {
            self.bounds.set(Some(bounds));
        }
    }
}

impl Dashboard {
    pub(super) fn open_web(&self, hwnd: HWND) {
        if self.web_attempted.replace(true) {
            return;
        }
        match Panel::new(hwnd) {
            Ok(web) => {
                web.resize(hwnd, self.session_page.get());
                self.web.replace(Some(web));
                // NavigateToString can dispatch messages while creating the controller.
                self.process_web_commands();
            }
            Err(error) => {
                self.status.set_text(&format!(
                    "Interface compacta indisponível. Verifique o Microsoft Edge WebView2. ({error})"
                ));
            }
        }
    }

    pub(super) fn resize_web(&self) {
        if let Ok(web) = self.web.try_borrow()
            && let Some(web) = web.as_ref()
        {
            web.resize(
                self.window.handle.hwnd().unwrap().cast(),
                self.session_page.get(),
            );
        }
    }

    pub(super) fn process_web_commands(&self) {
        let actions: Vec<_> = match self.web.try_borrow() {
            Ok(web) => match web.as_ref() {
                Some(web) => web.commands.try_iter().collect(),
                None => return,
            },
            Err(_) => return,
        };
        for action in actions {
            if matches!(action, Action::Ready) {
                if !self.web_ready.replace(true) {
                    style::refresh_caption(self.window.handle.hwnd().unwrap().cast());
                    style::relayout(&self.window);
                }
            } else if self.web_ready.get() {
                self.web_action(action);
            }
        }
        self.sync_web();
    }

    pub(super) fn sync_web(&self) {
        if !self.web_ready.get() {
            return;
        }
        let Ok(mut web) = self.web.try_borrow_mut() else {
            return;
        };
        let Some(web) = web.as_mut() else {
            return;
        };
        for &control in &self.legacy_controls {
            if unsafe { IsWindowVisible(control) } != 0 {
                unsafe { ShowWindow(control, SW_HIDE) };
            }
        }
        let session = self.session_page.get();
        web.resize(self.window.handle.hwnd().unwrap().cast(), session);
        let devices: Vec<_> = self
            .devices
            .borrow()
            .iter()
            .rev()
            .filter_map(|device| {
                Some(json!({
                    "id": device_endpoint(&device.invitation)?.to_string(),
                    "name": device.name,
                    "favorite": device.favorite,
                }))
            })
            .collect();
        let state = json!({
            "session": session,
            "viewing": self.viewer.borrow().is_some(),
            "connected": self.viewer_connected.get() && self.viewer.borrow().is_some(),
            "caption": *self.session_caption.borrow(),
            "address": self.session_address.text(),
            "enlarged": self.session_zoom.get(),
            "testStatus": self.test_status.borrow().as_str(),
            "controlActive": self.session_control_state.get(),
            "status": self.status.text(),
            "sharing": self.share_state.text(),
            "inviteReady": self.outgoing.borrow().is_some(),
            "retry": self.host.borrow().is_none(),
            "incoming": self.incoming.get(),
            "devices": devices,
            "updatesOpen": self.updates.open(),
            "updates": self.updates.web_state(),
        })
        .to_string();
        if state != web.last
            && web
                .webview
                .evaluate_script(&format!("window.renderOneDesk({state});"))
                .is_ok()
        {
            if web.last.is_empty() {
                let _ = web.webview.set_visible(true);
            }
            web.last = state;
        }
    }

    fn web_action(&self, action: Action) {
        match action {
            Action::Ready => {}
            Action::Home => {
                self.updates.hide();
                self.set_session_page(false);
            }
            Action::Session if self.viewer.borrow().is_some() => self.set_session_page(true),
            Action::Connect { invite, name } if self.viewer.borrow().is_none() => {
                self.start_view(invite, Some(name.chars().take(60).collect()));
            }
            Action::Paste if self.viewer.borrow().is_none() => self.button_event(self.paste.handle),
            Action::CopyInvite => self.button_event(self.copy.handle),
            Action::Retry if self.host.borrow().is_none() => self.start_sharing(),
            Action::Reconnect { id } if self.viewer.borrow().is_none() => {
                if let Some((_, device)) = self.web_device(&id) {
                    self.start_view(device.invitation, Some(device.name));
                }
            }
            Action::Rename { id, name } => {
                if let Some((_, device)) = self.web_device(&id) {
                    self.rename_target.replace(Some(device.invitation));
                    self.rename_field
                        .set_text(&name.chars().take(60).collect::<String>());
                    self.rename_device();
                    self.rename_target.take();
                }
            }
            Action::Favorite { id } => {
                if let Some((index, _)) = self.web_device(&id) {
                    self.toggle_favorite(index);
                }
            }
            Action::Remove { id } => {
                if let Some((index, _)) = self.web_device(&id) {
                    self.forget_device_at(index);
                }
            }
            Action::Measure if self.session_page.get() && self.session_control_state.get() => {
                self.notify_viewer(crate::windows_app::TEST_LATENCY, 0);
            }
            Action::Control if self.session_page.get() => {
                self.button_event(self.session_control.handle)
            }
            Action::Scale if self.session_page.get() => {
                self.button_event(self.session_scale.handle)
            }
            Action::EndSession if self.viewer.borrow().is_some() => {
                self.button_event(self.stop_viewing.handle)
            }
            Action::EndIncoming if self.incoming.get() => {
                let sent = self
                    .host
                    .borrow_mut()
                    .as_mut()
                    .is_some_and(|host| host.command("disconnect").is_ok());
                if !sent {
                    self.restart_sharing();
                }
            }
            Action::Revoke => self.revoke_invitations(),
            Action::Updates => {
                self.set_session_page(false);
                self.updates.show(true);
                self.updates.refresh(self.session_active());
            }
            Action::ApplyUpdate if self.updates.open() => {
                if self.updates.run_action(self.session_active()) {
                    nwg::stop_thread_dispatch();
                }
            }
            Action::About => {
                nwg::modal_info_message(
                    &self.window,
                    "Sobre o OneDesk",
                    concat!("OneDesk ", env!("CARGO_PKG_VERSION")),
                );
            }
            Action::Exit => nwg::stop_thread_dispatch(),
            _ => {}
        }
    }

    fn web_device(&self, id: &str) -> Option<(usize, crate::devices::Device)> {
        let endpoint = id.parse::<iroh::EndpointId>().ok()?;
        self.devices
            .borrow()
            .iter()
            .enumerate()
            .find(|(_, device)| device_endpoint(&device.invitation) == Some(endpoint))
            .map(|(index, device)| (index, device.clone()))
    }
}
