// SPDX-License-Identifier: MIT OR Apache-2.0

//! Where the launcher keeps its files (spec §9, ADR-0099).
//!
//! ```text
//! <data dir>/umicraft/launcher/
//!   launcher.toml            selected channel, current and previous install
//!   downloads/<file>.part    archive being downloaded
//!   versions/<version>/      one extracted client per kept version
//! ```
//!
//! The Mojang asset cache next to it (`<data dir>/umicraft/assets`) is shared by
//! every version and channel.

use std::path::{Path, PathBuf};

use semver::Version;

use crate::error::{LauncherError, LauncherResult};
use crate::manifest::Platform;

/// The launcher's directory layout below one root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherDirs {
    root: PathBuf,
}

impl LauncherDirs {
    /// A layout rooted at `root`; tests use a temporary directory.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The layout in the platform data directory, shared with the client's data.
    ///
    /// # Errors
    ///
    /// [`LauncherError::NoDataDir`] when the platform data directory is unknown
    /// (no `HOME`, `XDG_DATA_HOME` or `APPDATA`).
    pub fn in_data_dir() -> LauncherResult<Self> {
        umicraft_assets::cache::data_dir()
            .map(|data| Self::new(data.join("launcher")))
            .ok_or(LauncherError::NoDataDir)
    }

    /// The root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The directory the client runs from: the Umicraft data directory, the
    /// parent of the launcher's, which no update touches.
    #[must_use]
    pub fn client_working_dir(&self) -> &Path {
        self.root.parent().unwrap_or(&self.root)
    }

    /// The state file.
    #[must_use]
    pub fn state_file(&self) -> PathBuf {
        self.root.join("launcher.toml")
    }

    /// The directory of in-progress downloads.
    #[must_use]
    pub fn downloads_dir(&self) -> PathBuf {
        self.root.join("downloads")
    }

    /// The directory holding every kept version.
    #[must_use]
    pub fn versions_dir(&self) -> PathBuf {
        self.root.join("versions")
    }

    /// The directory of one extracted version.
    #[must_use]
    pub fn version_dir(&self, version: &Version) -> PathBuf {
        self.versions_dir().join(version.to_string())
    }

    /// The client executable of one version on `platform`.
    #[must_use]
    pub fn client_binary(&self, version: &Version, platform: Platform) -> PathBuf {
        self.version_dir(version).join(platform.client_binary())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_versions_out_by_full_version() {
        let dirs = LauncherDirs::new("/data/umicraft/launcher");
        let version =
            Version::parse("0.4.0-nightly.20261128+g1a2b3c4").unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            dirs.client_binary(&version, Platform::WindowsX86_64),
            Path::new("/data/umicraft/launcher/versions/0.4.0-nightly.20261128+g1a2b3c4/umicraft-client.exe")
        );
        assert_eq!(
            dirs.state_file(),
            Path::new("/data/umicraft/launcher/launcher.toml")
        );
    }
}
