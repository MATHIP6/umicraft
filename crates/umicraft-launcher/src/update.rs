// SPDX-License-Identifier: MIT OR Apache-2.0

//! The automatic update of the client (ADR-0099).
//!
//! [`Updater::update`] is what the launcher runs at every start: fetch the
//! selected channel's manifest and its signature, verify, decide, install when
//! needed, and always end with something to launch when anything is installed:
//! a network failure, a refused manifest or a broken download fall back to the
//! installed version ([`UpdateOutcome::Offline`]).

use semver::Version;
use umicraft_assets::progress::Progress;

use crate::channel::Channel;
use crate::decision::{decide, Installed, UpdateDecision};
use crate::dirs::LauncherDirs;
use crate::error::{LauncherError, LauncherResult};
use crate::install;
use crate::manifest::{Platform, ReleaseManifest};
use crate::signature::ReleaseKey;
use crate::state::LauncherState;
use crate::transport::{fetch_limited, Transport};

/// Where the signed channel manifests are published (GitHub Pages).
pub const CHANNEL_BASE_URL: &str = "https://mathip6.github.io/umicraft/channels";

/// The public release key, as committed next to this crate.
const RELEASE_KEY_HEX: &str = include_str!("../release-key.pub");

/// A manifest is a few hundred bytes; anything far larger is not one.
const MANIFEST_LIMIT: u64 = 64 * 1024;

/// A signature file is 128 hex digits and a newline.
const SIGNATURE_LIMIT: u64 = 1024;

/// The official release key.
///
/// # Errors
///
/// [`LauncherError::InvalidHex`] or [`LauncherError::InvalidPublicKey`] if the
/// committed key file is broken, which a unit test catches before any release.
pub fn official_release_key() -> LauncherResult<ReleaseKey> {
    ReleaseKey::from_hex(RELEASE_KEY_HEX)
}

/// Everything the updater needs besides the network.
#[derive(Debug, Clone)]
pub struct UpdaterConfig {
    /// The launcher's directories.
    pub dirs: LauncherDirs,
    /// The platform to install builds for.
    pub platform: Platform,
    /// The key manifests must be signed with.
    pub key: ReleaseKey,
    /// The URL the `<channel>.json` manifests are under, without a final `/`.
    pub channel_base: String,
    /// The version of the running launcher, checked against `min_launcher`.
    pub launcher_version: Version,
}

impl UpdaterConfig {
    /// The configuration of the shipped launcher.
    ///
    /// # Errors
    ///
    /// [`LauncherError::UnsupportedPlatform`], [`LauncherError::NoDataDir`], or a
    /// broken embedded key.
    pub fn official() -> LauncherResult<Self> {
        Ok(Self {
            dirs: LauncherDirs::in_data_dir()?,
            platform: Platform::current().ok_or(LauncherError::UnsupportedPlatform)?,
            key: official_release_key()?,
            channel_base: CHANNEL_BASE_URL.to_owned(),
            // Cargo only accepts semver package versions, so this never falls back.
            launcher_version: Version::parse(env!("CARGO_PKG_VERSION"))
                .unwrap_or_else(|_| Version::new(0, 0, 0)),
        })
    }
}

/// How an update attempt ended.
#[derive(Debug)]
pub enum UpdateOutcome {
    /// `installed` is ready to launch; `updated` tells whether it was just
    /// installed.
    Ready {
        /// The version to launch.
        installed: Installed,
        /// Whether this run installed it.
        updated: bool,
        /// The verified release the channel offers now (newer, equal, or older
        /// than `installed` when the channel was replayed).
        release: Box<ReleaseManifest>,
    },
    /// The update failed, but an installed version can still be launched.
    Offline {
        /// The version to launch.
        installed: Installed,
        /// Why the update failed.
        reason: LauncherError,
    },
    /// The selected channel's release is older than the installed one; install it
    /// only after the user confirms, with [`Updater::install`].
    NeedsDowngrade {
        /// The version currently installed.
        installed: Installed,
        /// The verified release of the selected channel.
        manifest: Box<ReleaseManifest>,
    },
    /// The release needs a newer launcher.
    LauncherTooOld {
        /// The version that can still be launched, if any.
        installed: Option<Installed>,
        /// The launcher version the release requires.
        required: Version,
    },
    /// Nothing is installed and nothing could be installed.
    Unavailable(LauncherError),
}

/// Keeps the client installed and up to date.
#[derive(Debug)]
pub struct Updater<T> {
    config: UpdaterConfig,
    transport: T,
}

impl<T: Transport> Updater<T> {
    /// An updater over `transport`.
    pub fn new(config: UpdaterConfig, transport: T) -> Self {
        Self { config, transport }
    }

    /// The configuration in use.
    #[must_use]
    pub fn config(&self) -> &UpdaterConfig {
        &self.config
    }

    /// The saved state. A missing or unreadable state is a fresh one: every
    /// version can be downloaded again, and a damaged file must not lock the
    /// player out.
    #[must_use]
    pub fn state(&self) -> LauncherState {
        LauncherState::load(&self.config.dirs.state_file()).unwrap_or_default()
    }

    /// The executable of `installed`.
    #[must_use]
    pub fn client_binary(&self, installed: &Installed) -> std::path::PathBuf {
        self.config
            .dirs
            .client_binary(&installed.version, self.config.platform)
    }

    /// Fetches and verifies the manifest of `channel`.
    ///
    /// # Errors
    ///
    /// Transport errors, [`LauncherError::TooLarge`], and every refusal of
    /// [`ReleaseKey::verify_manifest`].
    pub async fn fetch_manifest(&self, channel: Channel) -> LauncherResult<ReleaseManifest> {
        let url = format!("{}/{}.json", self.config.channel_base, channel.name());
        let bytes = fetch_limited(&self.transport, &url, MANIFEST_LIMIT).await?;
        let signature =
            fetch_limited(&self.transport, &format!("{url}.sig"), SIGNATURE_LIMIT).await?;
        let signature = String::from_utf8_lossy(&signature);
        self.config.key.verify_manifest(&bytes, &signature, channel)
    }

    /// Selects `channel`, then installs its release if it is newer (see
    /// [`crate::decision`]).
    pub async fn update(&self, channel: Channel, progress: &Progress) -> UpdateOutcome {
        let mut state = self.state();
        if state.channel != channel {
            state.channel = channel;
            // Failing to remember the choice must not stop the update.
            let _ = state.save(&self.config.dirs.state_file());
        }
        let installed = state
            .launchable(&self.config.dirs, self.config.platform)
            .cloned();
        let fallback = |reason| match installed.clone() {
            Some(installed) => UpdateOutcome::Offline { installed, reason },
            None => UpdateOutcome::Unavailable(reason),
        };

        let manifest = match self.fetch_manifest(channel).await {
            Ok(manifest) => manifest,
            Err(reason) => return fallback(reason),
        };
        let decision = decide(installed.as_ref(), &manifest, &self.config.launcher_version);
        match (decision, installed.clone()) {
            (UpdateDecision::UpToDate | UpdateDecision::Stale, Some(installed)) => {
                UpdateOutcome::Ready {
                    installed,
                    updated: false,
                    release: Box::new(manifest),
                }
            }
            (UpdateDecision::Downgrade, Some(installed)) => UpdateOutcome::NeedsDowngrade {
                installed,
                manifest: Box::new(manifest),
            },
            (UpdateDecision::LauncherTooOld { required }, installed) => {
                UpdateOutcome::LauncherTooOld {
                    installed,
                    required,
                }
            }
            // Install, and the answers `decide` never gives without an install.
            _ => match self.install(&manifest, progress).await {
                Ok(installed) => UpdateOutcome::Ready {
                    installed,
                    updated: true,
                    release: Box::new(manifest),
                },
                Err(reason) => fallback(reason),
            },
        }
    }

    /// Downloads, verifies and installs `manifest`'s build, makes it the current
    /// version, and prunes the versions no longer kept.
    ///
    /// # Errors
    ///
    /// [`LauncherError::NoArchiveForPlatform`], the errors of
    /// [`install::download_archive`] and [`install::extract_archive`], and
    /// [`LauncherError::Io`] when the state cannot be saved.
    pub async fn install(
        &self,
        manifest: &ReleaseManifest,
        progress: &Progress,
    ) -> LauncherResult<Installed> {
        let dirs = &self.config.dirs;
        let platform = self.config.platform;
        let archive =
            manifest
                .archive(platform)
                .ok_or_else(|| LauncherError::NoArchiveForPlatform {
                    version: manifest.version.clone(),
                    platform: platform.key(),
                })?;
        progress.reset();
        let part =
            dirs.downloads_dir()
                .join(format!("{}-{}.zip.part", manifest.version, platform.key()));
        install::download_archive(&self.transport, archive, &part, progress).await?;
        let extracted = install::extract_archive(&part, dirs, &manifest.version, platform);
        let _ = std::fs::remove_file(&part);
        extracted?;

        let installed = Installed {
            channel: manifest.channel,
            version: manifest.version.clone(),
        };
        let mut state = self.state();
        state.record_install(installed.clone());
        state.save(&dirs.state_file())?;
        install::prune(dirs, |name| state.keeps(name));
        Ok(installed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_release_key_is_valid() {
        assert!(official_release_key().is_ok());
    }
}
