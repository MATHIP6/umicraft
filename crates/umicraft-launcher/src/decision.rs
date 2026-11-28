// SPDX-License-Identifier: MIT OR Apache-2.0

//! Whether a verified manifest gets installed (ADR-0099).
//!
//! Updates are automatic, so these rules are what stands between a replayed old
//! manifest and a silent downgrade:
//!
//! * nothing installed: install;
//! * same channel: install a newer version, keep an equal one, and refuse an older
//!   one ([`UpdateDecision::Stale`]), since a signed old manifest can be served
//!   again by anyone who saved it;
//! * another channel (the user switched): install a newer version, but an older
//!   one is a [`UpdateDecision::Downgrade`] the user must confirm;
//! * an install the running launcher is too old for: [`UpdateDecision::LauncherTooOld`].
//!
//! Versions are compared by semver precedence, which ignores the build metadata
//! (`+g1a2b3c4`): two builds that differ only by commit are the same version.
//! `semver::Version`'s `Ord` does not ignore it, hence `cmp_precedence`.

use std::cmp::Ordering;

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::channel::Channel;
use crate::manifest::ReleaseManifest;

/// A client version installed by the launcher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    /// The channel it was installed from.
    pub channel: Channel,
    /// Its version.
    pub version: Version,
}

/// What the launcher does with a verified manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateDecision {
    /// Download and install the manifest's release.
    Install,
    /// The installed version is the manifest's; launch it.
    UpToDate,
    /// The user switched to a channel whose release is older than the installed
    /// one; install it only after an explicit confirmation.
    Downgrade,
    /// The manifest is older than the installed version of the same channel:
    /// ignore it and launch the installed version.
    Stale,
    /// The release needs a newer launcher; keep the installed version and tell
    /// the user to update the launcher.
    LauncherTooOld {
        /// The `min_launcher` of the manifest.
        required: Version,
    },
}

/// Decides what to do with `manifest`, given the installed client and the version
/// of the running launcher.
///
/// ```
/// use semver::Version;
/// use umicraft_launcher::channel::Channel;
/// use umicraft_launcher::decision::{decide, Installed, UpdateDecision};
/// # use umicraft_launcher::manifest::ReleaseManifest;
/// # let json = br#"{"channel":"stable","version":"0.3.0","commit":"c","date":"d",
/// #   "min_launcher":"0.1.0","notes_url":"https://e/n","platforms":{}}"#;
/// # let manifest = ReleaseManifest::parse(json, Channel::Stable).unwrap();
/// let installed = Installed { channel: Channel::Stable, version: Version::new(0, 3, 1) };
/// let launcher = Version::new(0, 1, 0);
/// assert_eq!(decide(Some(&installed), &manifest, &launcher), UpdateDecision::Stale);
/// ```
#[must_use]
pub fn decide(
    installed: Option<&Installed>,
    manifest: &ReleaseManifest,
    launcher: &Version,
) -> UpdateDecision {
    let decision = match installed {
        None => UpdateDecision::Install,
        Some(installed) => compare(installed, manifest),
    };
    let installs = matches!(
        decision,
        UpdateDecision::Install | UpdateDecision::Downgrade
    );
    if installs && launcher.cmp_precedence(&manifest.min_launcher) == Ordering::Less {
        return UpdateDecision::LauncherTooOld {
            required: manifest.min_launcher.clone(),
        };
    }
    decision
}

fn compare(installed: &Installed, manifest: &ReleaseManifest) -> UpdateDecision {
    let same_channel = installed.channel == manifest.channel;
    match manifest.version.cmp_precedence(&installed.version) {
        Ordering::Greater => UpdateDecision::Install,
        Ordering::Equal => UpdateDecision::UpToDate,
        Ordering::Less if same_channel => UpdateDecision::Stale,
        Ordering::Less => UpdateDecision::Downgrade,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::tests::manifest_json;

    fn manifest(channel: Channel, version: &str) -> ReleaseManifest {
        let json = manifest_json(channel.name(), version);
        ReleaseManifest::parse(json.as_bytes(), channel).unwrap_or_else(|err| panic!("{err}"))
    }

    fn installed(channel: Channel, version: &str) -> Installed {
        let version = Version::parse(version).unwrap_or_else(|err| panic!("{err}"));
        Installed { channel, version }
    }

    fn launcher() -> Version {
        Version::new(0, 1, 0)
    }

    #[test]
    fn installs_when_nothing_is_installed() {
        let decision = decide(None, &manifest(Channel::Stable, "0.3.0"), &launcher());
        assert_eq!(decision, UpdateDecision::Install);
    }

    #[test]
    fn same_channel_installs_newer_keeps_equal_and_refuses_older() {
        let current = installed(Channel::Beta, "0.4.0-beta.2");
        let cases = [
            ("0.4.0-beta.3", UpdateDecision::Install),
            ("0.4.0-beta.2", UpdateDecision::UpToDate),
            ("0.4.0-beta.1", UpdateDecision::Stale),
        ];
        for (version, expected) in cases {
            let decision = decide(
                Some(&current),
                &manifest(Channel::Beta, version),
                &launcher(),
            );
            assert_eq!(decision, expected, "{version}");
        }
    }

    #[test]
    fn beta_numbers_order_numerically_not_lexically() {
        let current = installed(Channel::Beta, "0.4.0-beta.9");
        let decision = decide(
            Some(&current),
            &manifest(Channel::Beta, "0.4.0-beta.10"),
            &launcher(),
        );
        assert_eq!(decision, UpdateDecision::Install);
    }

    #[test]
    fn build_metadata_does_not_make_a_nightly_newer() {
        let current = installed(Channel::Nightly, "0.4.0-nightly.20261128+gaaaaaaa");
        let same_day = manifest(Channel::Nightly, "0.4.0-nightly.20261128+gbbbbbbb");
        assert_eq!(
            decide(Some(&current), &same_day, &launcher()),
            UpdateDecision::UpToDate
        );
    }

    #[test]
    fn switching_channel_installs_newer_and_asks_before_a_downgrade() {
        let on_stable = installed(Channel::Stable, "0.3.0");
        let beta = manifest(Channel::Beta, "0.4.0-beta.1");
        assert_eq!(
            decide(Some(&on_stable), &beta, &launcher()),
            UpdateDecision::Install
        );

        let on_nightly = installed(Channel::Nightly, "0.4.0-nightly.20261128");
        let stable = manifest(Channel::Stable, "0.3.0");
        assert_eq!(
            decide(Some(&on_nightly), &stable, &launcher()),
            UpdateDecision::Downgrade
        );
    }

    #[test]
    fn a_too_old_launcher_never_installs_but_still_launches_an_up_to_date_client() {
        let mut newer = manifest(Channel::Stable, "0.4.0");
        newer.min_launcher = Version::new(0, 2, 0);
        let decision = decide(None, &newer, &launcher());
        assert_eq!(
            decision,
            UpdateDecision::LauncherTooOld {
                required: Version::new(0, 2, 0)
            }
        );

        let current = installed(Channel::Stable, "0.4.0");
        assert_eq!(
            decide(Some(&current), &newer, &launcher()),
            UpdateDecision::UpToDate
        );
    }
}
