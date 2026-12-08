// SPDX-License-Identifier: MIT OR Apache-2.0

//! What the launcher window shows, folded from the worker's events (ADR-0099).
//!
//! The window draws a [`LauncherView`] and turns clicks into its methods, which
//! return the [`Command`] to send. Keeping this apart from egui lets every
//! transition be tested without a display.

use semver::Version;
use umicraft_assets::setup::SetupStep;

use crate::channel::Channel;
use crate::decision::Installed;
use crate::worker::{Command, Event, Failure, ReleaseInfo, Warning};

/// Where the launcher is in its sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// Checking the channel and installing its release.
    Updating,
    /// Setting up the Mojang assets, in this phase.
    Assets(SetupStep),
    /// The channel offers `offered`, older than the installed version: the user
    /// chooses.
    Downgrade {
        /// The older version on offer.
        offered: Version,
    },
    /// Play is available.
    Ready,
    /// The client is being started.
    Launching,
    /// The client started; the window closes.
    Launched,
    /// Nothing can be launched.
    Failed(Failure),
}

/// The state of the launcher window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherView {
    channel: Channel,
    installed: Option<Installed>,
    release: Option<ReleaseInfo>,
    stage: Stage,
    warnings: Vec<Warning>,
}

impl LauncherView {
    /// The view of a launcher starting on `channel`, with the command that
    /// starts its update.
    #[must_use]
    pub fn start(channel: Channel) -> (Self, Command) {
        let view = Self {
            channel,
            installed: None,
            release: None,
            stage: Stage::Updating,
            warnings: Vec::new(),
        };
        (view, Command::Prepare(channel))
    }

    /// The selected channel.
    #[must_use]
    pub fn channel(&self) -> Channel {
        self.channel
    }

    /// The version that will be launched, once known.
    #[must_use]
    pub fn installed(&self) -> Option<&Installed> {
        self.installed.as_ref()
    }

    /// The release the channel offers, once known.
    #[must_use]
    pub fn release(&self) -> Option<&ReleaseInfo> {
        self.release.as_ref()
    }

    /// The current stage.
    #[must_use]
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// The problems met since the channel was selected, oldest first.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// Whether the worker is busy, so the channel cannot change and progress
    /// should be redrawn.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(
            self.stage,
            Stage::Updating | Stage::Assets(_) | Stage::Launching
        )
    }

    /// Whether the selected channel is one of unfinished builds.
    #[must_use]
    pub fn is_unstable(&self) -> bool {
        self.channel != Channel::Stable
    }

    /// Whether Play can be pressed.
    #[must_use]
    pub fn can_play(&self) -> bool {
        self.stage == Stage::Ready
    }

    /// Updates the view with a worker event.
    pub fn apply(&mut self, event: Event) {
        match event {
            Event::Release(release) => self.release = Some(release),
            Event::Installed(installed) => {
                self.installed = Some(installed);
                self.stage = Stage::Assets(SetupStep::CheckingCache);
            }
            Event::AssetsStep(step) => self.stage = Stage::Assets(step),
            Event::Warning(warning) => self.warnings.push(warning),
            Event::DowngradeOffered { installed, offered } => {
                self.installed = Some(installed);
                self.stage = Stage::Downgrade { offered };
            }
            Event::Ready(installed) => {
                self.installed = Some(installed);
                self.stage = Stage::Ready;
            }
            Event::Failed(reason) => self.stage = Stage::Failed(reason),
            Event::Launched => self.stage = Stage::Launched,
        }
    }

    /// Selects `channel`, or retries the current one after a failure. `None`
    /// while busy or when nothing changes.
    pub fn select(&mut self, channel: Channel) -> Option<Command> {
        let retry = matches!(self.stage, Stage::Failed(_));
        if self.is_busy() || (channel == self.channel && !retry) {
            return None;
        }
        let (view, command) = Self::start(channel);
        // The installed version stays shown until the worker reports the new one.
        *self = Self {
            installed: self.installed.take(),
            ..view
        };
        Some(command)
    }

    /// Answers a downgrade offer; `None` when there is none.
    pub fn resolve_downgrade(&mut self, accept: bool) -> Option<Command> {
        if !matches!(self.stage, Stage::Downgrade { .. }) {
            return None;
        }
        self.stage = Stage::Updating;
        Some(Command::ResolveDowngrade(accept))
    }

    /// Presses Play; `None` when Play is not available.
    pub fn play(&mut self) -> Option<Command> {
        if !self.can_play() {
            return None;
        }
        self.stage = Stage::Launching;
        Some(Command::Play)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(channel: Channel, version: &str) -> Installed {
        Installed {
            channel,
            version: Version::parse(version).unwrap_or_else(|e| panic!("{e}")),
        }
    }

    #[test]
    fn a_normal_start_goes_from_updating_to_ready_to_launched() {
        let (mut view, command) = LauncherView::start(Channel::Stable);
        assert_eq!(command, Command::Prepare(Channel::Stable));
        assert!(view.is_busy() && !view.can_play());
        assert_eq!(view.select(Channel::Beta), None, "busy");

        let current = installed(Channel::Stable, "0.3.0");
        let release = ReleaseInfo {
            version: current.version.clone(),
            notes_url: "https://example.org/notes".into(),
        };
        view.apply(Event::Release(release.clone()));
        view.apply(Event::Installed(current.clone()));
        assert_eq!(view.stage(), &Stage::Assets(SetupStep::CheckingCache));
        view.apply(Event::AssetsStep(SetupStep::DownloadingObjects));
        assert_eq!(view.stage(), &Stage::Assets(SetupStep::DownloadingObjects));
        view.apply(Event::Ready(current.clone()));
        assert_eq!(view.release(), Some(&release));
        assert_eq!(view.installed(), Some(&current));
        assert!(view.can_play() && !view.is_busy());

        assert_eq!(view.play(), Some(Command::Play));
        assert_eq!(view.play(), None, "pressed twice");
        assert!(view.is_busy());
        view.apply(Event::Launched);
        assert_eq!(view.stage(), &Stage::Launched);
    }

    #[test]
    fn switching_channel_restarts_and_keeps_the_installed_version_shown() {
        let (mut view, _) = LauncherView::start(Channel::Stable);
        let current = installed(Channel::Stable, "0.3.0");
        view.apply(Event::Warning(Warning::UpdateCheckFailed("offline".into())));
        view.apply(Event::Ready(current.clone()));
        assert!(!view.is_unstable());

        assert_eq!(view.select(Channel::Stable), None, "same channel");
        assert_eq!(
            view.select(Channel::Nightly),
            Some(Command::Prepare(Channel::Nightly))
        );
        assert_eq!(view.channel(), Channel::Nightly);
        assert!(view.is_unstable());
        assert_eq!(view.stage(), &Stage::Updating);
        assert_eq!(view.installed(), Some(&current));
        assert!(view.warnings().is_empty());
        assert_eq!(view.release(), None);
    }

    #[test]
    fn a_downgrade_offer_is_answered_once() {
        let (mut view, _) = LauncherView::start(Channel::Stable);
        assert_eq!(view.resolve_downgrade(true), None, "no offer yet");
        let nightly = installed(Channel::Nightly, "0.4.0-nightly.20261128");
        view.apply(Event::DowngradeOffered {
            installed: nightly.clone(),
            offered: Version::new(0, 3, 0),
        });
        assert_eq!(
            view.stage(),
            &Stage::Downgrade {
                offered: Version::new(0, 3, 0)
            }
        );
        assert_eq!(view.installed(), Some(&nightly));
        assert!(!view.is_busy() && !view.can_play());

        assert_eq!(
            view.resolve_downgrade(false),
            Some(Command::ResolveDowngrade(false))
        );
        assert_eq!(view.resolve_downgrade(true), None);
        assert!(view.is_busy());
    }

    #[test]
    fn a_failure_can_be_retried_on_the_same_channel() {
        let (mut view, _) = LauncherView::start(Channel::Beta);
        view.apply(Event::Failed(Failure::CannotInstall("offline".into())));
        assert!(!view.can_play() && !view.is_busy());
        assert_eq!(view.play(), None);
        assert_eq!(
            view.select(Channel::Beta),
            Some(Command::Prepare(Channel::Beta))
        );
        assert_eq!(view.stage(), &Stage::Updating);
    }
}
