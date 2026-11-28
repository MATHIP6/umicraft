// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Mojang assets the client needs (spec AST-1/2/3, ADR-0099).
//!
//! The client does not download them itself: without them it starts on its
//! built-in fallback textures and without sounds. The launcher therefore runs
//! the existing first-run setup of `umicraft-assets` before the first launch,
//! and after any interrupted one, so the player never has to run
//! `umicraft-client --setup-assets`. The files come from Mojang's endpoints to
//! the player's machine (spec §3 rule 4); an official installation is reused
//! when it has them (AST-2).

use std::sync::Arc;

use umicraft_assets::cache::AssetCache;
use umicraft_assets::http::Endpoints;
use umicraft_assets::install::OfficialInstall;
use umicraft_assets::objects::FetchReport;
use umicraft_assets::progress::Progress;
use umicraft_assets::setup::{find_existing_jar, objects_complete, run_setup, SetupStep};

use crate::error::LauncherResult;

/// Parallel object downloads, as the client's own `--setup-assets` uses.
const CONCURRENCY: usize = 8;

/// What [`ensure_assets`] did.
#[derive(Debug)]
pub enum AssetsOutcome {
    /// Everything was already on this machine; nothing was downloaded.
    AlreadyPresent,
    /// The setup ran; the report counts what it transferred.
    Downloaded(FetchReport),
}

/// Whether the client jar and every asset object are already here, in the
/// Umicraft cache or in the official installation. No network access.
#[must_use]
pub fn assets_ready(cache: &AssetCache) -> bool {
    find_existing_jar(cache).is_some()
        && objects_complete(cache, OfficialInstall::from_env().as_ref())
}

/// Downloads whatever the client is missing; `on_step` reports each phase.
///
/// An interrupted run is resumed by the next one: objects already in the cache
/// are verified and kept.
///
/// # Errors
///
/// [`crate::LauncherError::Assets`] on any network, hash or file error of the
/// setup. The client still starts without the assets, on its fallbacks.
pub async fn ensure_assets<F>(
    cache: Arc<AssetCache>,
    progress: &Progress,
    on_step: F,
) -> LauncherResult<AssetsOutcome>
where
    F: FnMut(SetupStep),
{
    if assets_ready(&cache) {
        return Ok(AssetsOutcome::AlreadyPresent);
    }
    progress.reset();
    let (_jar, report) =
        run_setup(Endpoints::official(), cache, CONCURRENCY, progress, on_step).await?;
    Ok(AssetsOutcome::Downloaded(report))
}
