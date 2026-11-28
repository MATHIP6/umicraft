// SPDX-License-Identifier: MIT OR Apache-2.0

//! The launcher's persistent state, `launcher.toml` (ADR-0099).
//!
//! ```toml
//! channel = "beta"
//!
//! [current]
//! channel = "beta"
//! version = "0.4.0-beta.2"
//!
//! [previous]
//! channel = "beta"
//! version = "0.4.0-beta.1"
//! ```
//!
//! The previous version is kept on disk so that a damaged current install still
//! leaves something to launch ([`LauncherState::launchable`]).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::channel::Channel;
use crate::decision::Installed;
use crate::dirs::LauncherDirs;
use crate::error::{LauncherError, LauncherResult};
use crate::manifest::Platform;

/// What the launcher remembers between runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherState {
    /// The channel the user follows.
    pub channel: Channel,
    /// The version launched by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<Installed>,
    /// The version installed before it, kept as a fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Installed>,
}

impl Default for LauncherState {
    fn default() -> Self {
        Self {
            channel: Channel::Stable,
            current: None,
            previous: None,
        }
    }
}

impl LauncherState {
    /// Reads the state file; a missing file is a fresh state.
    ///
    /// # Errors
    ///
    /// [`LauncherError::Io`] when the file exists but cannot be read, and
    /// [`LauncherError::State`] when it is not a valid state.
    pub fn load(path: &Path) -> LauncherResult<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default())
            }
            Err(source) => {
                return Err(LauncherError::Io {
                    path: path.to_owned(),
                    source,
                })
            }
        };
        toml::from_str(&text).map_err(|error| LauncherError::State {
            path: path.to_owned(),
            message: error.to_string(),
        })
    }

    /// Writes the state file atomically: a crash mid-write leaves the old file.
    ///
    /// # Errors
    ///
    /// [`LauncherError::State`] if encoding fails and [`LauncherError::Io`] if the
    /// file cannot be written.
    pub fn save(&self, path: &Path) -> LauncherResult<()> {
        let text = toml::to_string(self).map_err(|error| LauncherError::State {
            path: path.to_owned(),
            message: error.to_string(),
        })?;
        let io_error = |source| LauncherError::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_error)?;
        }
        let temp = path.with_extension("toml.tmp");
        std::fs::write(&temp, text).map_err(io_error)?;
        std::fs::rename(&temp, path).map_err(io_error)
    }

    /// Makes `installed` the current version; the old current one becomes the
    /// previous one. Recording the current version again changes nothing.
    pub fn record_install(&mut self, installed: Installed) {
        if self.current.as_ref() == Some(&installed) {
            return;
        }
        self.previous = self.current.replace(installed);
    }

    /// The version to launch: the current one if its executable is on disk,
    /// otherwise the previous one if its executable is.
    #[must_use]
    pub fn launchable(&self, dirs: &LauncherDirs, platform: Platform) -> Option<&Installed> {
        [self.current.as_ref(), self.previous.as_ref()]
            .into_iter()
            .flatten()
            .find(|installed| dirs.client_binary(&installed.version, platform).is_file())
    }

    /// Whether the directory named `name` under `versions/` belongs to a kept
    /// version.
    #[must_use]
    pub fn keeps(&self, name: &str) -> bool {
        [self.current.as_ref(), self.previous.as_ref()]
            .into_iter()
            .flatten()
            .any(|installed| installed.version.to_string() == name)
    }
}

#[cfg(test)]
mod tests {
    use semver::Version;

    use super::*;

    fn installed(version: &str) -> Installed {
        Installed {
            channel: Channel::Beta,
            version: Version::parse(version).unwrap_or_else(|e| panic!("{e}")),
        }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "umicraft-launcher-state-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_missing_file_is_a_fresh_stable_state() {
        let state = LauncherState::load(Path::new("/nonexistent/launcher.toml"));
        assert_eq!(state.ok(), Some(LauncherState::default()));
    }

    #[test]
    fn saves_and_loads_back() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("launcher.toml");
        let mut state = LauncherState {
            channel: Channel::Beta,
            ..LauncherState::default()
        };
        state.record_install(installed("0.4.0-beta.1"));
        state.record_install(installed("0.4.0-beta.2"));
        state.save(&path).unwrap_or_else(|e| panic!("{e}"));
        let loaded = LauncherState::load(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(loaded.ok(), Some(state));
    }

    #[test]
    fn a_corrupt_file_is_a_state_error() {
        let dir = temp_dir("corrupt");
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let path = dir.join("launcher.toml");
        std::fs::write(&path, "channel = \"alpha\"").unwrap_or_else(|e| panic!("{e}"));
        let result = LauncherState::load(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(result, Err(LauncherError::State { .. })));
    }

    #[test]
    fn record_install_shifts_current_to_previous_once() {
        let mut state = LauncherState::default();
        state.record_install(installed("0.4.0-beta.1"));
        state.record_install(installed("0.4.0-beta.2"));
        state.record_install(installed("0.4.0-beta.2"));
        assert_eq!(state.current, Some(installed("0.4.0-beta.2")));
        assert_eq!(state.previous, Some(installed("0.4.0-beta.1")));
        assert!(state.keeps("0.4.0-beta.1") && state.keeps("0.4.0-beta.2"));
        assert!(!state.keeps("0.3.0"));
    }

    #[test]
    fn launchable_falls_back_to_the_previous_version() {
        let dir = temp_dir("fallback");
        let dirs = LauncherDirs::new(&dir);
        let mut state = LauncherState::default();
        state.record_install(installed("0.4.0-beta.1"));
        state.record_install(installed("0.4.0-beta.2"));
        assert_eq!(state.launchable(&dirs, Platform::LinuxX86_64), None);

        let old = dirs.client_binary(&installed("0.4.0-beta.1").version, Platform::LinuxX86_64);
        std::fs::create_dir_all(old.parent().unwrap_or(&dir)).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(&old, b"client").unwrap_or_else(|e| panic!("{e}"));
        let launchable = state.launchable(&dirs, Platform::LinuxX86_64).cloned();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(launchable, Some(installed("0.4.0-beta.1")));
    }
}
