// SPDX-License-Identifier: MIT OR Apache-2.0

//! `umicraft-launcher`: update the client, set up the Mojang assets, start the
//! client (ADR-0099).
//!
//! This is the text front end of phase 5; the egui window of phase 6 drives the
//! same library calls. See [`umicraft_launcher::options`] for the command line.

use std::future::Future;
use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use umicraft_assets::cache::AssetCache;
use umicraft_assets::progress::Progress;
use umicraft_launcher::assets::{ensure_assets, AssetsOutcome};
use umicraft_launcher::decision::Installed;
use umicraft_launcher::launch::launch_client;
use umicraft_launcher::options::{LaunchOptions, USAGE};
use umicraft_launcher::transport::HttpTransport;
use umicraft_launcher::update::{UpdateOutcome, Updater, UpdaterConfig};
use umicraft_launcher::LauncherError;

/// Where to get a newer launcher when a release requires one.
const RELEASES_URL: &str = "https://github.com/MATHIP6/umicraft/releases";

fn main() -> ExitCode {
    let options = match LaunchOptions::parse(std::env::args_os().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("umicraft-launcher: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("umicraft-launcher: cannot start the async runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(options)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("umicraft-launcher: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(options: LaunchOptions) -> Result<(), LauncherError> {
    let updater = Updater::new(UpdaterConfig::official()?, HttpTransport::new()?);
    let channel = options.channel.unwrap_or(updater.state().channel);
    println!(
        "Umicraft launcher {} — {channel} channel",
        env!("CARGO_PKG_VERSION")
    );

    let progress = Progress::new();
    let outcome = with_progress(&progress, "client", updater.update(channel, &progress)).await;
    let Some(installed) = settle(&updater, outcome, options.accept_downgrade, &progress).await?
    else {
        return Ok(());
    };

    let cache = Arc::new(AssetCache::in_data_dir()?);
    let setup = ensure_assets(cache, &progress, |step| println!("  assets: {step:?}"));
    match with_progress(&progress, "assets", setup).await {
        Ok(AssetsOutcome::AlreadyPresent) => println!("Mojang assets: present"),
        Ok(AssetsOutcome::Downloaded(report)) => {
            println!("Mojang assets: {} objects downloaded", report.downloaded);
        }
        // The client runs on its fallbacks without them; the next start retries.
        Err(error) => eprintln!("warning: {error}; starting without the missing assets"),
    }

    let binary = updater.client_binary(&installed);
    if options.no_launch {
        println!("Ready: {}", binary.display());
        return Ok(());
    }
    let working_dir = updater.config().dirs.client_working_dir();
    launch_client(&binary, working_dir, &options.client_args)?;
    println!("Started Umicraft {}", installed.version);
    Ok(())
}

/// Turns an update outcome into the version to launch, or `None` to stop.
async fn settle(
    updater: &Updater<HttpTransport>,
    outcome: UpdateOutcome,
    accept_downgrade: bool,
    progress: &Progress,
) -> Result<Option<Installed>, LauncherError> {
    match outcome {
        UpdateOutcome::Ready { installed, updated } => {
            let verb = if updated { "installed" } else { "up to date" };
            println!("Umicraft {}: {verb}", installed.version);
            Ok(Some(installed))
        }
        UpdateOutcome::Offline { installed, reason } => {
            eprintln!(
                "warning: update failed ({reason}); starting the installed {}",
                installed.version
            );
            Ok(Some(installed))
        }
        UpdateOutcome::NeedsDowngrade {
            installed,
            manifest,
        } if accept_downgrade => {
            println!(
                "Downgrading from {} to {}",
                installed.version, manifest.version
            );
            Ok(Some(
                with_progress(progress, "client", updater.install(&manifest, progress)).await?,
            ))
        }
        UpdateOutcome::NeedsDowngrade {
            installed,
            manifest,
        } => {
            println!(
                "The {} channel offers {}, older than the installed {}; keeping {} (pass --yes to switch).",
                manifest.channel, manifest.version, installed.version, installed.version
            );
            Ok(Some(installed))
        }
        UpdateOutcome::LauncherTooOld {
            installed,
            required,
        } => {
            eprintln!(
                "This release needs launcher {required} or newer: download it from {RELEASES_URL}"
            );
            Ok(installed)
        }
        UpdateOutcome::Unavailable(reason) => Err(reason),
    }
}

/// Runs `task`, printing the byte progress twice a second.
async fn with_progress<F: Future>(progress: &Progress, label: &str, task: F) -> F::Output {
    let mut task = std::pin::pin!(task);
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut printed = false;
    loop {
        tokio::select! {
            output = &mut task => {
                if printed {
                    println!();
                }
                return output;
            }
            _ = tick.tick() => {
                let snapshot = progress.snapshot();
                if snapshot.bytes_total > 0 {
                    print!("\r  {label}: {:5.1} % of {} MB", snapshot.fraction() * 100.0, snapshot.bytes_total / 1_000_000);
                    let _ = std::io::stdout().flush();
                    printed = true;
                }
            }
        }
    }
}
