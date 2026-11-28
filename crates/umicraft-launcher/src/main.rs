// SPDX-License-Identifier: MIT OR Apache-2.0

//! `umicraft-launcher`: the window that updates the client, sets up the Mojang
//! assets and starts the client (ADR-0099). See
//! [`umicraft_launcher::options`] for the command line.

// A release build on Windows opens no console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use std::process::ExitCode;

use umicraft_launcher::i18n::Language;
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

    let native = eframe::NativeOptions {
        viewport: app::viewport(),
        ..eframe::NativeOptions::default()
    };
    let result = eframe::run_native(
        "umicraft-launcher",
        native,
        Box::new(move |cc| -> Result<Box<dyn eframe::App>, _> {
            app::setup(&cc.egui_ctx);
            match backend {
                Ok(backend) => {
                    let channel = options.channel.unwrap_or_else(|| backend.saved_channel());
                    let language = Language::detect(
                        options.language,
                        &backend.client_options(),
                        sys_locale::get_locale().as_deref(),
                    );
                    let app = LauncherApp::new(&cc.egui_ctx, backend, channel, language)?;
                    Ok(Box::new(app))
                }
                Err(error) => {
                    // Without a data directory there is no game setting to read.
                    let language = Language::detect(
                        options.language,
                        std::path::Path::new(""),
                        sys_locale::get_locale().as_deref(),
                    );
                    let message = language.startup_error(&error.to_string());
                    Ok(Box::new(StartupError(message)))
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
