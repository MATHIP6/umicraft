// SPDX-License-Identifier: MIT OR Apache-2.0

//! The launcher window (ADR-0099), drawn to the launcher design
//! (`docs/tasks/launcher/design-implementation.md`).
//!
//! Each frame drains the worker's events into the [`LauncherView`], draws it
//! with [`screen::draw`], and sends the command a click produced. Every
//! decision lives in the view and the worker; this module only draws.

mod assets;
mod screen;
mod theme;
mod widgets;

#[cfg(test)]
mod tests;

use std::time::Duration;

use eframe::egui::{self, Frame, ViewportBuilder, ViewportCommand};
use umicraft_launcher::channel::Channel;
use umicraft_launcher::i18n::Language;
use umicraft_launcher::view::{LauncherView, Stage};
use umicraft_launcher::worker::{Backend, WorkerHandle};
use umicraft_launcher::LauncherResult;

/// How often a busy window redraws to move the progress bar.
const PROGRESS_REFRESH: Duration = Duration::from_millis(100);

/// The native window: fixed size, system title bar, the Umicraft icon.
pub fn viewport() -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title("Umicraft launcher")
        // The Wayland app id and the X11 WM_CLASS: desktop environments match
        // them to `linux/io.github.MATHIP6.Umicraft.desktop` (its name and its
        // StartupWMClass) for the taskbar icon. Also the Flatpak id.
        .with_app_id("io.github.MATHIP6.Umicraft")
        .with_inner_size(theme::WINDOW_SIZE)
        .with_min_inner_size(theme::WINDOW_SIZE)
        .with_max_inner_size(theme::WINDOW_SIZE)
        .with_resizable(false)
        .with_icon(assets::window_icon())
}

/// Installs the fonts and the image loaders on a new window's context.
pub fn setup(ctx: &egui::Context) {
    assets::install(ctx);
}

/// The launcher window.
pub struct LauncherApp {
    view: LauncherView,
    worker: WorkerHandle,
    state: screen::UiState,
}

impl LauncherApp {
    /// Starts the worker on `backend` and the update of `channel`, in
    /// `language`.
    ///
    /// # Errors
    ///
    /// When the worker cannot be started.
    pub fn new<B: Backend>(
        ctx: &egui::Context,
        backend: B,
        channel: Channel,
        language: Language,
    ) -> LauncherResult<Self> {
        let repaint = ctx.clone();
        let worker = WorkerHandle::spawn(backend, move || repaint.request_repaint())?;
        let (view, command) = LauncherView::start(channel);
        worker.send(command);
        Ok(Self {
            view,
            worker,
            state: screen::UiState::new(language),
        })
    }
}

/// The window's background panel, without margins.
fn panel() -> egui::CentralPanel {
    egui::CentralPanel::no_frame().frame(Frame::new().fill(theme::BG_WINDOW))
}

impl eframe::App for LauncherApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        for event in self.worker.events() {
            self.view.apply(event);
        }
        if self.view.stage() == &Stage::Launched {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        if self.view.is_busy() {
            ui.ctx().request_repaint_after(PROGRESS_REFRESH);
        }
        let progress = self.worker.progress().snapshot();
        let command = panel()
            .show(ui, |ui| {
                screen::draw(ui, &mut self.view, &progress, &mut self.state)
            })
            .inner;
        if let Some(command) = command {
            self.worker.send(command);
        }
    }
}

/// A window that only shows why the launcher cannot start.
pub struct StartupError(pub String);

impl eframe::App for StartupError {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        panel().show(ui, |ui| screen::startup_error(ui, &self.0));
    }
}
