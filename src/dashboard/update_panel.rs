use std::cell::{Cell, RefCell};

use native_windows_gui as nwg;
use onedesk::session::Result;

use super::style::{self, ButtonTone, LabelTone, Theme};
use super::{Slot, button, label};
use crate::updates::{self, State, Updates};

pub(super) struct UpdatePanel {
    heading: nwg::Label,
    versions: nwg::Label,
    status: nwg::Label,
    hint: nwg::Label,
    progress: nwg::ProgressBar,
    trigger: nwg::Button,
    later: nwg::Button,
    action: nwg::Button,
    diagnostic: nwg::Button,
    open: Cell<bool>,
    install_failed: Cell<bool>,
    updates: RefCell<Updates>,
}

impl UpdatePanel {
    pub(super) fn new(
        window: &nwg::Window,
        theme: &mut Theme,
        section: &nwg::Font,
        body: &nwg::Font,
        strong: &nwg::Font,
        notice: nwg::NoticeSender,
    ) -> Result<Self> {
        let trigger = button(
            window,
            theme,
            "Menu",
            Slot::Updates,
            strong,
            ButtonTone::Quiet,
        )?;
        let heading = label(
            window,
            theme,
            "Atualizações",
            Slot::UpdateTitle,
            section,
            LabelTone::PanelText,
        )?;
        let versions = label(
            window,
            theme,
            "",
            Slot::UpdateVersions,
            body,
            LabelTone::PanelMuted,
        )?;
        let status = label(
            window,
            theme,
            "",
            Slot::UpdateState,
            strong,
            LabelTone::PanelText,
        )?;
        let hint = label(
            window,
            theme,
            "",
            Slot::UpdateHint,
            body,
            LabelTone::PanelMuted,
        )?;
        let later = button(
            window,
            theme,
            "Mais tarde",
            Slot::UpdateLater,
            strong,
            ButtonTone::Secondary,
        )?;
        let action = button(
            window,
            theme,
            "",
            Slot::UpdateAction,
            strong,
            ButtonTone::Primary,
        )?;
        let diagnostic = button(
            window,
            theme,
            "Diagnóstico",
            Slot::UpdateDiagnostic,
            strong,
            ButtonTone::Secondary,
        )?;
        let mut progress = nwg::ProgressBar::default();
        nwg::ProgressBar::builder()
            .parent(window)
            .range(0..100)
            .build(&mut progress)?;
        theme.place(&progress.handle, Slot::UpdateProgress);
        style::color_update_progress(&progress.handle);
        let panel = Self {
            heading,
            versions,
            status,
            hint,
            progress,
            trigger,
            later,
            action,
            diagnostic,
            open: Cell::new(false),
            install_failed: Cell::new(false),
            updates: RefCell::new(Updates::new(notice)),
        };
        panel.show(false);
        panel.refresh(false);
        Ok(panel)
    }

    pub(super) fn open(&self) -> bool {
        self.open.get()
    }

    pub(super) fn hide(&self) {
        self.show(false);
    }

    pub(super) fn trigger(&self) -> &nwg::Button {
        &self.trigger
    }

    pub(super) fn dismissed(&self, handle: nwg::ControlHandle) -> bool {
        if handle == self.later.handle {
            self.show(false);
            self.trigger.set_focus();
        } else {
            return false;
        }
        true
    }

    pub(super) fn show(&self, visible: bool) {
        self.open.set(visible);
        for label in [&self.heading, &self.versions, &self.status, &self.hint] {
            label.set_visible(visible);
        }
        self.later.set_visible(visible);
        self.action.set_visible(visible);
        self.diagnostic.set_visible(visible);
        if !visible {
            self.progress.set_visible(false);
        }
    }

    pub(super) fn action_clicked(&self, handle: nwg::ControlHandle, session_active: bool) -> bool {
        if handle == self.diagnostic.handle {
            self.diagnose();
            return false;
        }
        if handle != self.action.handle {
            return false;
        }

        let mut updates = self.updates.borrow_mut();
        self.install_failed.set(false);
        match &updates.state {
            State::Available(update) => {
                let update = update.clone();
                updates.download(update);
            }
            State::Ready(asset) => {
                if updates::install(asset).is_ok() {
                    return true;
                }
                self.install_failed.set(true);
            }
            State::Current | State::Failed(_) => updates.check(),
            _ => {}
        }
        drop(updates);
        self.refresh(session_active);
        false
    }

    pub(super) fn diagnose(&self) {
        self.hint.set_text(if updates::diagnose().is_ok() {
            "Consultando as duas fontes. A pasta do relatório foi aberta."
        } else {
            "Não foi possível abrir o relatório."
        });
    }

    pub(super) fn poll(&self, session_active: bool) {
        if self.updates.borrow_mut().poll() {
            self.refresh(session_active);
        }
    }

    pub(super) fn refresh(&self, session_active: bool) {
        let updates = self.updates.borrow();
        let mut version = "—";
        let (trigger, state, hint, action, enabled) = match &updates.state {
            State::Checking => (
                "Menu",
                "Consultando versões…",
                "Aguarde a consulta ao GitHub.",
                "Verificando…",
                false,
            ),
            State::Current => {
                version = env!("CARGO_PKG_VERSION");
                (
                    "Menu",
                    "O OneDesk está em dia.",
                    "",
                    "Verificar de novo",
                    true,
                )
            }
            State::Portable => (
                "Menu",
                "Versão portátil",
                "Use o OneDesk instalado pelo menu Iniciar para atualizar pelo painel.",
                "Verificar",
                false,
            ),
            State::Available(update) => {
                version = &update.TargetFullRelease.Version;
                (
                    "Menu · atualização disponível",
                    "Nova versão disponível",
                    "Baixe quando quiser. A instalação exige outro toque.",
                    "Baixar atualização",
                    true,
                )
            }
            State::Downloading {
                version: target,
                percent,
            } => {
                self.trigger.set_text("Menu · baixando atualização");
                self.versions.set_text(&versions(target));
                self.status
                    .set_text(&format!("Baixando atualização… {percent}%"));
                self.hint.set_text("");
                self.progress.set_pos(*percent as u32);
                self.progress.set_visible(self.open());
                self.action.set_text("Baixando…");
                self.action.set_enabled(false);
                return;
            }
            State::Ready(asset) => {
                version = &asset.Version;
                let hint = if self.install_failed.get() {
                    "O instalador não abriu. Tente novamente."
                } else if session_active {
                    "A sessão será encerrada. Reconecte após o OneDesk reabrir."
                } else {
                    "O OneDesk vai fechar e reabrir após instalar."
                };
                (
                    "Menu · atualização pronta",
                    "Atualização baixada",
                    hint,
                    "Instalar e reiniciar",
                    true,
                )
            }
            State::Failed(message) => ("Menu", *message, "", "Tentar novamente", true),
        };
        self.trigger.set_text(trigger);
        self.progress.set_visible(false);
        self.versions.set_text(&versions(version));
        self.status.set_text(state);
        self.hint.set_text(hint);
        self.action.set_text(action);
        self.action.set_enabled(enabled);
    }
}

fn versions(latest: &str) -> String {
    format!(
        "Instalada {}     ·     Disponível {latest}",
        env!("CARGO_PKG_VERSION")
    )
}
