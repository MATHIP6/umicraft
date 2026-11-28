// SPDX-License-Identifier: MIT OR Apache-2.0

//! The per-channel release manifest (ADR-0099).
//!
//! One manifest per channel is published at a fixed URL, next to a detached
//! signature. Its JSON form:
//!
//! ```json
//! {
//!   "channel": "beta",
//!   "version": "0.4.0-beta.1",
//!   "commit": "1a2b3c4",
//!   "date": "2026-11-28",
//!   "min_launcher": "0.1.0",
//!   "notes_url": "https://github.com/MATHIP6/umicraft/releases/tag/v0.4.0-beta.1",
//!   "platforms": {
//!     "linux-x86_64": { "url": "https://…", "sha256": "…64 hex…", "size": 12345678 }
//!   }
//! }
//! ```
//!
//! Unknown top-level fields and unknown platform keys are ignored, so that a
//! newer release tool can add fields or platforms without breaking older
//! launchers. A manifest is only trusted once [`crate::signature`] has verified
//! its bytes.

use std::collections::BTreeMap;
use std::fmt;

use semver::Version;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::channel::Channel;
use crate::error::{LauncherError, LauncherResult};
use crate::hex;

/// A platform the launcher installs builds for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// 64-bit x86 Linux.
    LinuxX86_64,
    /// 64-bit x86 Windows.
    WindowsX86_64,
}

impl Platform {
    /// Every platform Umicraft publishes builds for.
    pub const ALL: [Self; 2] = [Self::LinuxX86_64, Self::WindowsX86_64];

    /// The platform of a manifest key, or `None` for a key this launcher does not
    /// know.
    ///
    /// ```
    /// use umicraft_launcher::manifest::Platform;
    /// assert_eq!(Platform::from_key("linux-x86_64"), Some(Platform::LinuxX86_64));
    /// assert_eq!(Platform::from_key("macos-aarch64"), None);
    /// ```
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|platform| platform.key() == key)
    }

    /// The key of this platform in the manifest's `platforms` map.
    ///
    /// ```
    /// use umicraft_launcher::manifest::Platform;
    /// assert_eq!(Platform::WindowsX86_64.key(), "windows-x86_64");
    /// ```
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::LinuxX86_64 => "linux-x86_64",
            Self::WindowsX86_64 => "windows-x86_64",
        }
    }

    /// The file name of the client executable inside this platform's archive.
    ///
    /// ```
    /// use umicraft_launcher::manifest::Platform;
    /// assert_eq!(Platform::LinuxX86_64.client_binary(), "umicraft-client");
    /// ```
    #[must_use]
    pub const fn client_binary(self) -> &'static str {
        match self {
            Self::LinuxX86_64 => "umicraft-client",
            Self::WindowsX86_64 => "umicraft-client.exe",
        }
    }

    /// The platform this launcher was built for, or `None` when Umicraft does not
    /// publish builds for it (macOS, ARM: out of scope for v1).
    #[must_use]
    pub const fn current() -> Option<Self> {
        if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Self::LinuxX86_64)
        } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Some(Self::WindowsX86_64)
        } else {
            None
        }
    }
}

/// A SHA-256 digest, written as 64 hex digits in the manifest.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sha256Digest(pub [u8; 32]);

impl Sha256Digest {
    /// Parses 64 hex digits.
    ///
    /// # Errors
    ///
    /// [`LauncherError::InvalidHex`] when `text` is not 64 hex digits.
    pub fn from_hex(text: &str) -> LauncherResult<Self> {
        hex::decode_fixed(text, "sha256").map(Self)
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(&self.0))
    }
}

impl fmt::Debug for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sha256Digest({self})")
    }
}

impl Serialize for Sha256Digest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Sha256Digest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_hex(&text).map_err(serde::de::Error::custom)
    }
}

/// The client archive of one platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformArchive {
    /// HTTPS download URL of the zip archive.
    pub url: String,
    /// SHA-256 of the whole archive.
    pub sha256: Sha256Digest,
    /// Size of the archive in bytes.
    pub size: u64,
}

/// The latest release of one channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseManifest {
    /// The channel this manifest was published for.
    pub channel: Channel,
    /// The client version; its pre-release matches [`Self::channel`].
    pub version: Version,
    /// The git commit the build was made from.
    pub commit: String,
    /// The build date (`YYYY-MM-DD`), for display only.
    pub date: String,
    /// The oldest launcher able to install this release.
    pub min_launcher: Version,
    /// HTTPS page of the release notes.
    pub notes_url: String,
    /// Archives keyed by [`Platform::key`]; unknown keys are kept and ignored.
    pub platforms: BTreeMap<String, PlatformArchive>,
}

impl ReleaseManifest {
    /// Parses and validates a manifest fetched for the `expected` channel.
    ///
    /// Call it on bytes whose signature has been verified; [`crate::signature`]
    /// does both in one step.
    ///
    /// # Errors
    ///
    /// * [`LauncherError::MalformedManifest`] for invalid JSON or a missing field;
    /// * [`LauncherError::WrongChannel`] when the manifest names another channel;
    /// * [`LauncherError::VersionOutsideChannel`] when the version has the wrong
    ///   pre-release form;
    /// * [`LauncherError::InsecureUrl`] when a URL is not `https://`.
    pub fn parse(bytes: &[u8], expected: Channel) -> LauncherResult<Self> {
        let manifest: Self = serde_json::from_slice(bytes)?;
        manifest.validate(expected)?;
        Ok(manifest)
    }

    /// The archive for `platform`, if this release has one.
    #[must_use]
    pub fn archive(&self, platform: Platform) -> Option<&PlatformArchive> {
        self.platforms.get(platform.key())
    }

    /// Checks the channel, the version form and the URLs.
    pub(crate) fn validate(&self, expected: Channel) -> LauncherResult<()> {
        if self.channel != expected {
            return Err(LauncherError::WrongChannel {
                expected,
                found: self.channel,
            });
        }
        if !self.channel.accepts(&self.version) {
            return Err(LauncherError::VersionOutsideChannel {
                channel: self.channel,
                version: self.version.clone(),
            });
        }
        let urls = std::iter::once(&self.notes_url).chain(self.platforms.values().map(|a| &a.url));
        for url in urls {
            require_https(url)?;
        }
        Ok(())
    }
}

/// Plain HTTP would let anyone on the path swap the archive before the hash
/// check, or watch who downloads what; release URLs are always HTTPS.
fn require_https(url: &str) -> LauncherResult<()> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err(LauncherError::InsecureUrl(url.to_owned()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const DIGEST: &str =
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    /// A valid manifest for `channel` and `version`, as JSON text.
    pub(crate) fn manifest_json(channel: &str, version: &str) -> String {
        format!(
            r#"{{
  "channel": "{channel}",
  "version": "{version}",
  "commit": "1a2b3c4",
  "date": "2026-11-28",
  "min_launcher": "0.1.0",
  "notes_url": "https://github.com/MATHIP6/umicraft/releases",
  "platforms": {{
    "linux-x86_64": {{ "url": "https://example.org/l.zip", "sha256": "{DIGEST}", "size": 10 }},
    "windows-x86_64": {{ "url": "https://example.org/w.zip", "sha256": "{DIGEST}", "size": 11 }}
  }}
}}"#
        )
    }

    fn parse(json: &str, channel: Channel) -> LauncherResult<ReleaseManifest> {
        ReleaseManifest::parse(json.as_bytes(), channel)
    }

    #[test]
    fn parses_a_valid_beta_manifest() {
        let manifest = parse(&manifest_json("beta", "0.4.0-beta.1"), Channel::Beta);
        let manifest = manifest.unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(manifest.version, Version::parse("0.4.0-beta.1").unwrap());
        let linux = manifest.archive(Platform::LinuxX86_64).map(|a| a.size);
        assert_eq!(linux, Some(10));
        let digest = manifest
            .archive(Platform::WindowsX86_64)
            .map(|a| a.sha256.to_string());
        assert_eq!(digest.as_deref(), Some(DIGEST));
    }

    #[test]
    fn refuses_a_manifest_of_another_channel() {
        let result = parse(
            &manifest_json("nightly", "0.4.0-nightly.20261128"),
            Channel::Stable,
        );
        assert!(matches!(
            result,
            Err(LauncherError::WrongChannel {
                expected: Channel::Stable,
                found: Channel::Nightly
            })
        ));
    }

    #[test]
    fn refuses_a_version_outside_its_channel() {
        let result = parse(
            &manifest_json("stable", "0.4.0-nightly.20261128"),
            Channel::Stable,
        );
        assert!(matches!(
            result,
            Err(LauncherError::VersionOutsideChannel { .. })
        ));
    }

    #[test]
    fn refuses_plain_http_urls() {
        let json = manifest_json("stable", "0.3.0").replace("https://example.org/w", "http://x/w");
        assert!(matches!(
            parse(&json, Channel::Stable),
            Err(LauncherError::InsecureUrl(_))
        ));
        let json =
            manifest_json("stable", "0.3.0").replace("https://github.com", "http://github.com");
        assert!(matches!(
            parse(&json, Channel::Stable),
            Err(LauncherError::InsecureUrl(_))
        ));
    }

    #[test]
    fn refuses_a_malformed_digest_or_missing_field() {
        let json = manifest_json("stable", "0.3.0").replacen(DIGEST, "abcd", 1);
        assert!(matches!(
            parse(&json, Channel::Stable),
            Err(LauncherError::MalformedManifest(_))
        ));
        let json = manifest_json("stable", "0.3.0").replace("\"min_launcher\": \"0.1.0\",", "");
        assert!(matches!(
            parse(&json, Channel::Stable),
            Err(LauncherError::MalformedManifest(_))
        ));
    }

    #[test]
    fn ignores_unknown_fields_and_platforms() {
        let json = manifest_json("stable", "0.3.0")
            .replace("\"commit\"", "\"future_field\": 1, \"commit\"")
            .replace(
                "\"linux-x86_64\"",
                &format!(
                    r#""macos-aarch64": {{ "url": "https://example.org/m.zip", "sha256": "{DIGEST}", "size": 1 }}, "linux-x86_64""#
                ),
            );
        let manifest = parse(&json, Channel::Stable).unwrap_or_else(|err| panic!("{err}"));
        assert!(manifest.archive(Platform::LinuxX86_64).is_some());
    }

    #[test]
    fn round_trips_through_serde() {
        let manifest = parse(&manifest_json("stable", "0.3.0"), Channel::Stable)
            .unwrap_or_else(|err| panic!("{err}"));
        let json = serde_json::to_vec(&manifest).unwrap_or_else(|err| panic!("{err}"));
        let again = ReleaseManifest::parse(&json, Channel::Stable).ok();
        assert_eq!(again, Some(manifest));
    }
}
