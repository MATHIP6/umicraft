// SPDX-License-Identifier: MIT OR Apache-2.0

//! The launcher window (ADR-0099): channel, versions, progress, Play.
//!
//! Each frame drains the worker's events into the [`LauncherView`], draws it,
//! and sends the command a click produced. The window stays drawn by egui only;
//! every decision lives in the view and the worker.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, ProgressBar, RichText, ViewportCommand,
};
use umicraft_assets::progress::ProgressSnapshot;
use umicraft_assets::setup::SetupStep;
use umicraft_launcher::channel::Channel;
use umicraft_launcher::view::{LauncherView, Stage};
use umicraft_launcher::worker::{Backend, Command, WorkerHandle};
use umicraft_launcher::LauncherResult;

/// How often a busy window redraws to move the progress bar.
const PROGRESS_REFRESH: Duration = Duration::from_millis(100);

const WARNING: Color32 = Color32::from_rgb(230, 170, 60);
const ERROR: Color32 = Color32::from_rgb(230, 90, 80);

/// The launcher window.
pub struct LauncherApp {
    view: LauncherView,
    worker: WorkerHandle,
}

impl LauncherApp {
    /// Sets up the fonts, starts the worker on `backend` and the update of
    /// `channel`.
    ///
    /// # Errors
    ///
    /// When the worker cannot be started.
    pub fn new<B: Backend>(
        cc: &eframe::CreationContext<'_>,
        backend: B,
        channel: Channel,
    ) -> LauncherResult<Self> {
        install_brand_font(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let worker = WorkerHandle::spawn(backend, move || ctx.request_repaint())?;
        let (view, command) = LauncherView::start(channel);
        worker.send(command);
        Ok(Self { view, worker })
    }

    fn channel_row(&mut self, ui: &mut egui::Ui) -> Option<Command> {
        let mut selected = self.view.channel();
        ui.horizontal(|ui| {
            ui.label("Channel");
            ui.add_enabled_ui(!self.view.is_busy(), |ui| {
                egui::ComboBox::from_id_salt("channel")
                    .selected_text(channel_label(selected))
                    .show_ui(ui, |ui| {
                        for channel in Channel::ALL {
                            ui.selectable_value(&mut selected, channel, channel_label(channel));
                        }
                    });
            });
        });
        self.view.select(selected)
    }

    fn versions(&self, ui: &mut egui::Ui) {
        egui::Grid::new("versions").num_columns(3).show(ui, |ui| {
            ui.label("Installed");
            match self.view.installed() {
                Some(installed) => ui.label(installed.version.to_string()),
                None => ui.weak("none"),
            };
            ui.end_row();

            ui.label("Available");
            match self.view.release() {
                Some(release) => {
                    ui.label(release.version.to_string());
                    ui.hyperlink_to("Release notes", &release.notes_url);
                }
                None => {
                    ui.weak("checking…");
                }
            }
            ui.end_row();
        });
        if let Some(warning) = channel_warning(self.view.channel()) {
            ui.colored_label(WARNING, warning);
        }
    }

    fn status(&mut self, ui: &mut egui::Ui) -> Option<Command> {
        let snapshot = self.worker.progress().snapshot();
        match self.view.stage().clone() {
            Stage::Updating => {
                if snapshot.bytes_total > 0 {
                    ui.label("Downloading Umicraft");
                    progress_bar(ui, &snapshot);
                } else {
                    ui.label(format!(
                        "Checking the {} channel…",
                        self.view.channel().name()
                    ));
                }
                None
            }
            Stage::Assets(step) => {
                ui.label(assets_label(step, &snapshot));
                if step == SetupStep::DownloadingObjects || step == SetupStep::DownloadingClientJar
                {
                    progress_bar(ui, &snapshot);
                }
                None
            }
            Stage::Downgrade { offered } => self.downgrade_prompt(ui, &offered),
            Stage::Ready => {
                ui.label("Ready to play.");
                None
            }
            Stage::Launching | Stage::Launched => {
                ui.label("Starting Umicraft…");
                None
            }
            Stage::Failed(reason) => {
                ui.colored_label(ERROR, reason);
                let channel = self.view.channel();
                if ui.button("Retry").clicked() {
                    return self.view.select(channel);
                }
                None
            }
        }
    }

    fn downgrade_prompt(
        &mut self,
        ui: &mut egui::Ui,
        offered: &semver::Version,
    ) -> Option<Command> {
        let installed = self
            .view
            .installed()
            .map_or_else(String::new, |installed| installed.version.to_string());
        ui.label(format!(
            "The {} channel offers {offered}, older than the installed {installed}.",
            self.view.channel().name()
        ));
        let mut answer = None;
        ui.horizontal(|ui| {
            if ui.button(format!("Install {offered}")).clicked() {
                answer = Some(true);
            }
            if ui.button(format!("Keep {installed}")).clicked() {
                answer = Some(false);
            }
        });
        answer.and_then(|accept| self.view.resolve_downgrade(accept))
    }

    fn play_button(&mut self, ui: &mut egui::Ui) -> Option<Command> {
        let play =
            egui::Button::new(RichText::new("Play").size(20.0)).min_size([140.0, 40.0].into());
        let clicked = ui.add_enabled(self.view.can_play(), play).clicked();
        clicked.then(|| self.view.play()).flatten()
    }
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

        let panel = egui::CentralPanel::default_margins().show(ui, |ui| {
            ui.heading("Umicraft");
            ui.add_space(6.0);
            // Every part is drawn; at most one click happens in a frame.
            let channel = self.channel_row(ui);
            ui.add_space(4.0);
            self.versions(ui);
            ui.separator();
            let status = self.status(ui);
            for warning in self.view.warnings() {
                ui.colored_label(WARNING, warning);
            }
            let play = ui
                .with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                    self.play_button(ui)
                })
                .inner;
            channel.or(status).or(play)
        });
        if let Some(command) = panel.inner {
            self.worker.send(command);
        }
    }
}

/// A window that only shows why the launcher cannot start.
pub struct StartupError(pub String);

impl eframe::App for StartupError {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default_margins().show(ui, |ui| {
            ui.heading("Umicraft");
            ui.colored_label(ERROR, &self.0);
        });
    }
}

/// Replaces egui's fonts with the project's brand font: `epaint`'s own fonts
/// are turned off (ADR-0099).
pub fn install_brand_font(ctx: &egui::Context) {
    const BRAND: &str = "umicraft-brand";
    let mut fonts = FontDefinitions::empty();
    fonts.font_data.insert(
        BRAND.to_owned(),
        Arc::new(FontData::from_static(
            umicraft_assets::client_pack::brand_font_ttf(),
        )),
    );
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.insert(family, vec![BRAND.to_owned()]);
    }
    ctx.set_fonts(fonts);
}

fn progress_bar(ui: &mut egui::Ui, snapshot: &ProgressSnapshot) {
    let megabytes = |bytes: u64| bytes as f64 / 1_000_000.0;
    let text = format!(
        "{:.1} / {:.1} MB",
        megabytes(snapshot.bytes_done),
        megabytes(snapshot.bytes_total)
    );
    let fraction = snapshot.fraction() as f32;
    ui.add(ProgressBar::new(fraction).text(text));
}

fn channel_label(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "Stable",
        Channel::Beta => "Beta",
        Channel::Nightly => "Nightly",
    }
}

fn channel_warning(channel: Channel) -> Option<&'static str> {
    match channel {
        Channel::Stable => None,
        Channel::Beta => Some("Beta builds preview the next release and may have bugs."),
        Channel::Nightly => Some(
            "Nightly builds are made from the latest code every night. They are untested and may not work.",
        ),
    }
}

fn assets_label(step: SetupStep, snapshot: &ProgressSnapshot) -> String {
    match step {
        SetupStep::CheckingLocalInstall | SetupStep::CheckingCache => {
            "Checking the Minecraft 1.8.8 assets…".to_owned()
        }
        SetupStep::ResolvingManifest => "Finding the Minecraft 1.8.8 files…".to_owned(),
        SetupStep::DownloadingClientJar => "Downloading the Minecraft 1.8.8 client".to_owned(),
        SetupStep::FetchingAssetIndex => "Downloading the asset index…".to_owned(),
        SetupStep::DownloadingObjects => format!(
            "Downloading the Minecraft assets ({} / {})",
            snapshot.objects_done, snapshot.objects_total
        ),
        SetupStep::Completed => "Assets ready.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unstable_channels_warn() {
        assert_eq!(channel_warning(Channel::Stable), None);
        assert!(channel_warning(Channel::Beta).is_some());
        assert!(channel_warning(Channel::Nightly).is_some());
    }

    #[test]
    fn the_brand_font_covers_every_text_the_window_draws() {
        let ctx = egui::Context::default();
        install_brand_font(&ctx);
        let snapshot = ProgressSnapshot::default();
        let mut texts: Vec<String> = Channel::ALL
            .iter()
            .flat_map(|&channel| {
                [
                    channel_label(channel),
                    channel_warning(channel).unwrap_or(""),
                ]
            })
            .map(str::to_owned)
            .collect();
        texts.extend(
            [
                SetupStep::CheckingCache,
                SetupStep::ResolvingManifest,
                SetupStep::DownloadingClientJar,
                SetupStep::FetchingAssetIndex,
                SetupStep::DownloadingObjects,
                SetupStep::Completed,
            ]
            .map(|step| assets_label(step, &snapshot)),
        );
        texts.push("checking… Starting Umicraft… 1.5 / 16.3 MB".to_owned());
        let font = egui::FontId::proportional(14.0);
        // A first pass lets egui load the fonts.
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        // No renderer takes the font atlas here.
        output.textures_delta.clear();
        // The check itself sees a missing glyph: Inter has no CJK.
        assert!(!ctx.fonts_mut(|fonts| fonts.has_glyph(&font, '\u{6f22}')));
        for text in &texts {
            for c in text.chars() {
                assert!(
                    ctx.fonts_mut(|fonts| fonts.has_glyph(&font, c)),
                    "no glyph for {c:?} in {text:?}"
                );
            }
        }
    }
}
