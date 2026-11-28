// SPDX-License-Identifier: MIT OR Apache-2.0

//! `umicraft-launcher`: the window that updates the client, sets up the Mojang
//! assets and starts the client (ADR-0099). See
//! [`umicraft_launcher::options`] for the command line.

// A release build on Windows opens no console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use std::process::ExitCode;

use eframe::egui::{IconData, ViewportBuilder};
use umicraft_launcher::options::{LaunchOptions, USAGE};
use umicraft_launcher::worker::OfficialBackend;

use crate::app::{LauncherApp, StartupError};

fn main() -> ExitCode {
    let options = match LaunchOptions::parse(std::env::args_os().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("umicraft-launcher: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let backend = OfficialBackend::new(options.client_args);

    let title = format!("Umicraft launcher {}", env!("CARGO_PKG_VERSION"));
    let native = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([460.0, 300.0])
            .with_resizable(false)
            // No icon rather than egui's own.
            .with_icon(IconData::default()),
        ..eframe::NativeOptions::default()
    };
    let result = eframe::run_native(
        "umicraft-launcher",
        native,
        Box::new(move |cc| -> Result<Box<dyn eframe::App>, _> {
            match backend {
                Ok(backend) => {
                    let channel = options.channel.unwrap_or_else(|| backend.saved_channel());
                    Ok(Box::new(LauncherApp::new(cc, backend, channel)?))
                }
                Err(error) => {
                    app::install_brand_font(&cc.egui_ctx);
                    Ok(Box::new(StartupError(format!(
                        "The launcher cannot start: {error}"
                    ))))
                }
            }
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("umicraft-launcher: cannot open the window: {error}");
            ExitCode::FAILURE
        }
    }
}
