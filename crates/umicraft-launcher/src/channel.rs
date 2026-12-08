// SPDX-License-Identifier: MIT OR Apache-2.0

//! The three release channels (ADR-0099) and the version form of each.
//!
//! A channel is recognised from the semver pre-release of its versions:
//!
//! | Channel | Version form | Example |
//! |---|---|---|
//! | stable | no pre-release | `0.3.0` |
//! | beta | `beta.N` | `0.4.0-beta.1` |
//! | nightly | `nightly.YYYYMMDD` | `0.4.0-nightly.20261128+g1a2b3c4` |
//!
//! Checking the form as well as the `channel` field means a signed beta manifest
//! that somehow names a nightly version is refused instead of installed.

use std::fmt;

use semver::{Prerelease, Version};
use serde::{Deserialize, Serialize};

/// A release channel the launcher can follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Validated releases, tagged `vX.Y.Z`.
    Stable,
    /// Pre-releases of the next stable, tagged `vX.Y.Z-beta.N`.
    Beta,
    /// Automatic builds of `main`, at most one per night.
    Nightly,
}

impl Channel {
    /// Every channel, from the safest to the least tested.
    pub const ALL: [Self; 3] = [Self::Stable, Self::Beta, Self::Nightly];

    /// The lowercase name used in manifests and URLs.
    ///
    /// ```
    /// use umicraft_launcher::channel::Channel;
    /// assert_eq!(Channel::Nightly.name(), "nightly");
    /// ```
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
            Self::Nightly => "nightly",
        }
    }

    /// The channel named `name` (`stable`, `beta` or `nightly`).
    ///
    /// ```
    /// use umicraft_launcher::channel::Channel;
    /// assert_eq!(Channel::from_name("beta"), Some(Channel::Beta));
    /// assert_eq!(Channel::from_name("alpha"), None);
    /// ```
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|channel| channel.name() == name)
    }

    /// The channel whose version form `version` has, or `None` for a pre-release
    /// of no channel (such as `-alpha.1`).
    ///
    /// The release CI derives the channel of a tag from it.
    ///
    /// ```
    /// use semver::Version;
    /// use umicraft_launcher::channel::Channel;
    /// let nightly = Version::parse("0.4.0-nightly.20261128").unwrap();
    /// assert_eq!(Channel::of(&nightly), Some(Channel::Nightly));
    /// ```
    #[must_use]
    pub fn of(version: &Version) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|channel| channel.accepts(version))
    }

    /// Whether `version` has the pre-release form of this channel.
    ///
    /// The part after `beta.` or `nightly.` must be a single numeric identifier
    /// (semver already forbids leading zeros there), and a nightly number must be 8
    /// digits (a `YYYYMMDD` date), so that versions of a channel always order by
    /// their semver precedence.
    ///
    /// ```
    /// use semver::Version;
    /// use umicraft_launcher::channel::Channel;
    /// let beta = Version::parse("0.4.0-beta.2").unwrap();
    /// assert!(Channel::Beta.accepts(&beta));
    /// assert!(!Channel::Stable.accepts(&beta));
    /// ```
    #[must_use]
    pub fn accepts(self, version: &Version) -> bool {
        match self {
            Self::Stable => version.pre.is_empty(),
            Self::Beta => numbered(&version.pre, "beta").is_some(),
            Self::Nightly => numbered(&version.pre, "nightly").is_some_and(|n| n.len() == 8),
        }
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The number of a `<label>.<digits>` pre-release, or `None` for any other form.
fn numbered<'a>(pre: &'a Prerelease, label: &str) -> Option<&'a str> {
    let number = pre.as_str().strip_prefix(label)?.strip_prefix('.')?;
    let is_number = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    is_number.then_some(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap_or_else(|err| panic!("{text}: {err}"))
    }

    #[test]
    fn each_channel_accepts_only_its_own_form() {
        let stable = version("0.3.0");
        let beta = version("0.4.0-beta.1");
        let nightly = version("0.4.0-nightly.20261128+g1a2b3c4");
        let cases = [
            (Channel::Stable, [true, false, false]),
            (Channel::Beta, [false, true, false]),
            (Channel::Nightly, [false, false, true]),
        ];
        for (channel, expected) in cases {
            let got = [&stable, &beta, &nightly].map(|v| channel.accepts(v));
            assert_eq!(got, expected, "{channel}");
        }
    }

    #[test]
    fn of_finds_the_one_channel_of_a_version() {
        assert_eq!(Channel::of(&version("0.3.0")), Some(Channel::Stable));
        assert_eq!(Channel::of(&version("0.4.0-beta.3")), Some(Channel::Beta));
        assert_eq!(Channel::of(&version("0.4.0-alpha.1")), None);
    }

    #[test]
    fn rejects_malformed_pre_releases() {
        for text in [
            "0.4.0-beta",
            "0.4.0-beta.x",
            "0.4.0-beta.1.2",
            "0.4.0-betas.1",
            "0.4.0-alpha.1",
        ] {
            assert!(!Channel::Beta.accepts(&version(text)), "{text}");
        }
        for text in ["0.4.0-nightly.2026112", "0.4.0-nightly.202611280"] {
            assert!(!Channel::Nightly.accepts(&version(text)), "{text}");
        }
    }

    #[test]
    fn names_round_trip_through_serde() {
        for channel in Channel::ALL {
            let json = format!("\"{channel}\"");
            assert_eq!(serde_json::from_str::<Channel>(&json).ok(), Some(channel));
        }
        assert!(serde_json::from_str::<Channel>("\"alpha\"").is_err());
    }
}
