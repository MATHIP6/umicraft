// SPDX-License-Identifier: MIT OR Apache-2.0

//! The launcher's background work, off the window's thread (ADR-0099).
//!
//! The window sends a [`Command`] and the worker answers with [`Event`]s, through
//! two `crossbeam-channel` queues. The worker owns a tokio runtime and runs one
//! command at a time: update the selected channel, wait for the user when that
//! is a downgrade, set up the Mojang assets, then launch on request. Download
//! progress goes through a shared [`Progress`] that the window reads each frame.
//!
//! What the work touches (network, disk, processes) is behind [`Backend`], so the
//! sequence is tested without any of them.

use std::future::Future;
use std::sync::Arc;
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender};
use semver::Version;
use umicraft_assets::cache::AssetCache;
use umicraft_assets::progress::Progress;
use umicraft_assets::setup::SetupStep;

use crate::assets::{ensure_assets, AssetsOutcome};
use crate::channel::Channel;
use crate::decision::Installed;
use crate::error::{LauncherError, LauncherResult};
use crate::launch::launch_client;
use crate::manifest::ReleaseManifest;
use crate::transport::HttpTransport;
use crate::update::{UpdateOutcome, Updater, UpdaterConfig};

/// Where to get a newer launcher when a release requires one: the rolling
/// `launcher` release, which always holds the latest launcher (ADR-0101).
pub const LAUNCHER_URL: &str = "https://github.com/MATHIP6/umicraft/releases/tag/launcher";

/// What the window asks the worker to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Follow `channel`: update the client, then set up the assets.
    Prepare(Channel),
    /// Answer a [`Event::DowngradeOffered`]: install the older release (`true`)
    /// or keep the installed one (`false`).
    ResolveDowngrade(bool),
    /// Start the version the last [`Event::Ready`] announced.
    Play,
}

/// What the worker reports to the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The selected channel currently offers this release.
    Release(ReleaseInfo),
    /// This version is installed and is the one to launch; the asset setup
    /// starts.
    Installed(Installed),
    /// The asset setup entered this phase.
    AssetsStep(SetupStep),
    /// Something went wrong that does not stop the launch.
    Warning(Warning),
    /// The channel offers an older release than the installed one; the worker
    /// waits for [`Command::ResolveDowngrade`].
    DowngradeOffered {
        /// The version installed now.
        installed: Installed,
        /// The older version the channel offers.
        offered: Version,
    },
    /// Everything is in place: Play can start `installed`.
    Ready(Installed),
    /// Nothing can be launched.
    Failed(Failure),
    /// The client started; the launcher can close.
    Launched,
}

/// A problem that does not stop the launch. The window words it in its
/// language ([`crate::i18n`]); the reasons are the library's error texts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Warning {
    /// The update check failed; the installed version is launched.
    UpdateCheckFailed(String),
    /// The Mojang asset setup failed; the client starts on its fallbacks.
    AssetsIncomplete(String),
    /// Installing the older release of a confirmed downgrade failed.
    InstallFailed {
        /// The release that was not installed.
        version: Version,
        /// Why.
        reason: String,
    },
    /// The channel's release needs a newer launcher; the installed version is
    /// launched.
    LauncherTooOld {
        /// The launcher version the release needs.
        required: Version,
    },
}

/// Why nothing can be launched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Nothing is installed and the install failed.
    CannotInstall(String),
    /// Nothing is installed and the release needs a newer launcher.
    LauncherTooOld {
        /// The launcher version the release needs.
        required: Version,
    },
    /// The client process could not be started.
    CannotLaunch(String),
}

/// The parts of a release the window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// The release version.
    pub version: Version,
    /// Its release notes.
    pub notes_url: String,
}

impl ReleaseInfo {
    fn of(manifest: &ReleaseManifest) -> Self {
        Self {
            version: manifest.version.clone(),
            notes_url: manifest.notes_url.clone(),
        }
    }
}

/// The side effects of the worker: the update, the assets and the launch.
///
/// The futures run on the worker's own runtime and need not be `Send`.
pub trait Backend: Send + 'static {
    /// Selects `channel` and installs its release when it is newer, as
    /// [`Updater::update`].
    fn update(&self, channel: Channel, progress: &Progress) -> impl Future<Output = UpdateOutcome>;

    /// Installs `manifest`'s release, as [`Updater::install`].
    fn install(
        &self,
        manifest: &ReleaseManifest,
        progress: &Progress,
    ) -> impl Future<Output = LauncherResult<Installed>>;

    /// Downloads the missing Mojang assets, as [`ensure_assets`], reporting each
    /// phase to `on_step`.
    fn ensure_assets(
        &self,
        progress: &Progress,
        on_step: &mut dyn FnMut(SetupStep),
    ) -> impl Future<Output = LauncherResult<AssetsOutcome>>;

    /// Starts `installed`.
    ///
    /// # Errors
    ///
    /// When the client process cannot be started.
    fn launch(&self, installed: &Installed) -> LauncherResult<()>;
}

/// The real backend: the official channels over HTTPS, the Umicraft asset
/// cache, and the client binaries of the data directory.
#[derive(Debug)]
pub struct OfficialBackend {
    updater: Updater<HttpTransport>,
    cache: Arc<AssetCache>,
    client_args: Vec<std::ffi::OsString>,
}

impl OfficialBackend {
    /// The backend for this machine; `client_args` go to every launched client.
    ///
    /// # Errors
    ///
    /// [`LauncherError::NoDataDir`], [`LauncherError::UnsupportedPlatform`], an
    /// invalid embedded key, a TLS setup error, or an asset cache error.
    pub fn new(client_args: Vec<std::ffi::OsString>) -> LauncherResult<Self> {
        Ok(Self {
            updater: Updater::new(UpdaterConfig::official()?, HttpTransport::new()?),
            cache: Arc::new(AssetCache::in_data_dir()?),
            client_args,
        })
    }

    /// The channel saved by the last run (stable on a fresh machine).
    #[must_use]
    pub fn saved_channel(&self) -> Channel {
        self.updater.state().channel
    }

    /// The client's `options.toml`, which holds the game's language.
    #[must_use]
    pub fn client_options(&self) -> std::path::PathBuf {
        self.updater
            .config()
            .dirs
            .client_working_dir()
            .join("options.toml")
    }
}

impl Backend for OfficialBackend {
    async fn update(&self, channel: Channel, progress: &Progress) -> UpdateOutcome {
        self.updater.update(channel, progress).await
    }

    async fn install(
        &self,
        manifest: &ReleaseManifest,
        progress: &Progress,
    ) -> LauncherResult<Installed> {
        self.updater.install(manifest, progress).await
    }

    async fn ensure_assets(
        &self,
        progress: &Progress,
        on_step: &mut dyn FnMut(SetupStep),
    ) -> LauncherResult<AssetsOutcome> {
        ensure_assets(Arc::clone(&self.cache), progress, on_step).await
    }

    fn launch(&self, installed: &Installed) -> LauncherResult<()> {
        let binary = self.updater.client_binary(installed);
        let working_dir = self.updater.config().dirs.client_working_dir();
        launch_client(&binary, working_dir, &self.client_args).map(drop)
    }
}

/// The window's end of a running worker.
#[derive(Debug)]
pub struct WorkerHandle {
    commands: Sender<Command>,
    events: Receiver<Event>,
    progress: Progress,
    _thread: JoinHandle<()>,
}

impl WorkerHandle {
    /// Starts the worker thread on `backend`. `notify` is called after every
    /// event, from the worker thread, so the window can redraw.
    ///
    /// # Errors
    ///
    /// [`LauncherError::Io`] when the thread or the tokio runtime cannot be
    /// created.
    pub fn spawn<B: Backend>(
        backend: B,
        notify: impl Fn() + Send + 'static,
    ) -> LauncherResult<Self> {
        let io_error = |source| LauncherError::Io {
            path: "<worker thread>".into(),
            source,
        };
        let runtime = tokio::runtime::Runtime::new().map_err(io_error)?;
        let (commands, command_queue) = crossbeam_channel::unbounded();
        let (event_queue, events) = crossbeam_channel::unbounded();
        let progress = Progress::new();
        let mut session = Session {
            backend,
            events: event_queue,
            notify: Box::new(notify),
            progress: progress.clone(),
            pending_downgrade: None,
            ready: None,
        };
        let thread = std::thread::Builder::new()
            .name("launcher-worker".into())
            .spawn(move || {
                // Ends when the window drops its handle.
                for command in command_queue {
                    runtime.block_on(session.run(command));
                }
            })
            .map_err(io_error)?;
        Ok(Self {
            commands,
            events,
            progress,
            _thread: thread,
        })
    }

    /// Queues `command`. A worker that has stopped ignores it.
    pub fn send(&self, command: Command) {
        // The worker only stops when this handle is dropped.
        let _ = self.commands.send(command);
    }

    /// The events received since the last call, oldest first, without waiting.
    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }

    /// Waits for the next event; `None` once the worker is gone.
    #[must_use]
    pub fn next_event(&self) -> Option<Event> {
        self.events.recv().ok()
    }

    /// The progress of the current download.
    #[must_use]
    pub fn progress(&self) -> &Progress {
        &self.progress
    }
}

/// The worker thread's state between commands.
struct Session<B> {
    backend: B,
    events: Sender<Event>,
    notify: Box<dyn Fn() + Send>,
    progress: Progress,
    /// The installed version and the older release awaiting the user's answer.
    pending_downgrade: Option<(Installed, Box<ReleaseManifest>)>,
    /// The version Play starts.
    ready: Option<Installed>,
}

impl<B: Backend> Session<B> {
    async fn run(&mut self, command: Command) {
        match command {
            Command::Prepare(channel) => self.prepare(channel).await,
            Command::ResolveDowngrade(accept) => self.resolve_downgrade(accept).await,
            Command::Play => self.play(),
        }
    }

    fn emit(&self, event: Event) {
        // The window is gone when the send fails: nothing is left to tell.
        if self.events.send(event).is_ok() {
            (self.notify)();
        }
    }

    async fn prepare(&mut self, channel: Channel) {
        self.pending_downgrade = None;
        self.ready = None;
        match self.backend.update(channel, &self.progress).await {
            UpdateOutcome::Ready {
                installed, release, ..
            } => {
                self.emit(Event::Release(ReleaseInfo::of(&release)));
                self.finish(installed).await;
            }
            UpdateOutcome::Offline { installed, reason } => {
                self.emit(Event::Warning(Warning::UpdateCheckFailed(
                    reason.to_string(),
                )));
                self.finish(installed).await;
            }
            UpdateOutcome::NeedsDowngrade {
                installed,
                manifest,
            } => {
                self.emit(Event::Release(ReleaseInfo::of(&manifest)));
                self.emit(Event::DowngradeOffered {
                    installed: installed.clone(),
                    offered: manifest.version.clone(),
                });
                self.pending_downgrade = Some((installed, manifest));
            }
            UpdateOutcome::LauncherTooOld {
                installed,
                required,
            } => match installed {
                Some(installed) => {
                    self.emit(Event::Warning(Warning::LauncherTooOld { required }));
                    self.finish(installed).await;
                }
                None => self.emit(Event::Failed(Failure::LauncherTooOld { required })),
            },
            UpdateOutcome::Unavailable(reason) => {
                self.emit(Event::Failed(Failure::CannotInstall(reason.to_string())));
            }
        }
    }

    async fn resolve_downgrade(&mut self, accept: bool) {
        let Some((installed, manifest)) = self.pending_downgrade.take() else {
            return;
        };
        if !accept {
            return self.finish(installed).await;
        }
        match self.backend.install(&manifest, &self.progress).await {
            Ok(downgraded) => self.finish(downgraded).await,
            Err(reason) => {
                self.emit(Event::Warning(Warning::InstallFailed {
                    version: manifest.version.clone(),
                    reason: reason.to_string(),
                }));
                self.finish(installed).await;
            }
        }
    }

    /// Sets up the assets for `installed`, then reports it ready.
    async fn finish(&mut self, installed: Installed) {
        self.emit(Event::Installed(installed.clone()));
        let events = self.events.clone();
        let notify = &self.notify;
        let mut on_step = |step| {
            if events.send(Event::AssetsStep(step)).is_ok() {
                notify();
            }
        };
        let outcome = self
            .backend
            .ensure_assets(&self.progress, &mut on_step)
            .await;
        if let Err(reason) = outcome {
            // The client runs on its fallbacks without them; the next start retries.
            self.emit(Event::Warning(Warning::AssetsIncomplete(
                reason.to_string(),
            )));
        }
        self.ready = Some(installed.clone());
        self.emit(Event::Ready(installed));
    }

    fn play(&self) {
        let Some(installed) = &self.ready else {
            return;
        };
        match self.backend.launch(installed) {
            Ok(()) => self.emit(Event::Launched),
            Err(reason) => self.emit(Event::Failed(Failure::CannotLaunch(reason.to_string()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::manifest::tests::manifest_json;

    fn installed(channel: Channel, version: &str) -> Installed {
        Installed {
            channel,
            version: Version::parse(version).unwrap_or_else(|e| panic!("{e}")),
        }
    }

    fn release(channel: Channel, version: &str) -> Box<ReleaseManifest> {
        let json = manifest_json(channel.name(), version);
        let manifest = ReleaseManifest::parse(json.as_bytes(), channel);
        Box::new(manifest.unwrap_or_else(|e| panic!("{e}")))
    }

    /// Plays back scripted answers and records what it was asked.
    #[derive(Default)]
    struct Script {
        updates: Mutex<Vec<UpdateOutcome>>,
        install: Mutex<Option<LauncherResult<Installed>>>,
        assets_fail: bool,
        launch_fail: bool,
        launched: Arc<Mutex<Vec<Installed>>>,
    }

    impl Backend for Script {
        async fn update(&self, _: Channel, _: &Progress) -> UpdateOutcome {
            self.updates
                .lock()
                .unwrap_or_else(|e| panic!("{e}"))
                .pop()
                .unwrap_or_else(|| panic!("unexpected update"))
        }

        async fn install(&self, _: &ReleaseManifest, _: &Progress) -> LauncherResult<Installed> {
            self.install
                .lock()
                .unwrap_or_else(|e| panic!("{e}"))
                .take()
                .unwrap_or_else(|| panic!("unexpected install"))
        }

        async fn ensure_assets(
            &self,
            _: &Progress,
            on_step: &mut dyn FnMut(SetupStep),
        ) -> LauncherResult<AssetsOutcome> {
            on_step(SetupStep::DownloadingObjects);
            if self.assets_fail {
                return Err(LauncherError::NoDataDir);
            }
            Ok(AssetsOutcome::AlreadyPresent)
        }

        fn launch(&self, installed: &Installed) -> LauncherResult<()> {
            if self.launch_fail {
                return Err(LauncherError::NoDataDir);
            }
            self.launched
                .lock()
                .unwrap_or_else(|e| panic!("{e}"))
                .push(installed.clone());
            Ok(())
        }
    }

    fn spawn(script: Script) -> WorkerHandle {
        WorkerHandle::spawn(script, || {}).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Collects events until `last` matches, failing if the worker goes quiet.
    fn events_until(worker: &WorkerHandle, last: fn(&Event) -> bool) -> Vec<Event> {
        let mut events = Vec::new();
        while let Some(event) = worker.next_event() {
            let done = last(&event);
            events.push(event);
            if done {
                return events;
            }
        }
        panic!("the worker stopped after {events:?}");
    }

    fn is_ready_or_failed(event: &Event) -> bool {
        matches!(event, Event::Ready(_) | Event::Failed(_))
    }

    #[test]
    fn an_update_reports_the_release_then_the_assets_then_ready() {
        let current = installed(Channel::Beta, "0.4.0-beta.2");
        let offered = release(Channel::Beta, "0.4.0-beta.2");
        let notes_url = offered.notes_url.clone();
        let script = Script {
            updates: Mutex::new(vec![UpdateOutcome::Ready {
                installed: current.clone(),
                updated: true,
                release: offered,
            }]),
            ..Script::default()
        };
        let launched = Arc::clone(&script.launched);
        let worker = spawn(script);
        worker.send(Command::Prepare(Channel::Beta));
        let events = events_until(&worker, is_ready_or_failed);
        assert_eq!(
            events,
            vec![
                Event::Release(ReleaseInfo {
                    version: current.version.clone(),
                    notes_url,
                }),
                Event::Installed(current.clone()),
                Event::AssetsStep(SetupStep::DownloadingObjects),
                Event::Ready(current.clone()),
            ]
        );

        worker.send(Command::Play);
        assert_eq!(worker.next_event(), Some(Event::Launched));
        let launched = launched.lock().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(*launched, vec![current]);
    }

    #[test]
    fn offline_and_asset_failures_warn_but_still_get_ready() {
        let current = installed(Channel::Stable, "0.3.0");
        let script = Script {
            updates: Mutex::new(vec![UpdateOutcome::Offline {
                installed: current.clone(),
                reason: LauncherError::NoDataDir,
            }]),
            assets_fail: true,
            ..Script::default()
        };
        let worker = spawn(script);
        worker.send(Command::Prepare(Channel::Stable));
        let events = events_until(&worker, is_ready_or_failed);
        let warnings = events
            .iter()
            .filter(|event| matches!(event, Event::Warning(_)))
            .count();
        assert_eq!(warnings, 2, "{events:?}");
        assert_eq!(events.last(), Some(&Event::Ready(current)));
    }

    #[test]
    fn nothing_installable_fails_and_play_does_nothing() {
        let current = installed(Channel::Stable, "0.3.0");
        let script = Script {
            updates: Mutex::new(vec![
                UpdateOutcome::Offline {
                    installed: current.clone(),
                    reason: LauncherError::NoDataDir,
                },
                UpdateOutcome::Unavailable(LauncherError::NoDataDir),
            ]),
            ..Script::default()
        };
        let launched = Arc::clone(&script.launched);
        let worker = spawn(script);
        worker.send(Command::Prepare(Channel::Stable));
        let events = events_until(&worker, is_ready_or_failed);
        assert!(
            matches!(events.as_slice(), [Event::Failed(_)]),
            "{events:?}"
        );

        // Play before anything is ready is ignored: the next event comes from
        // the following Prepare.
        worker.send(Command::Play);
        worker.send(Command::Prepare(Channel::Stable));
        assert!(matches!(worker.next_event(), Some(Event::Warning(_))));
        assert!(launched.lock().unwrap_or_else(|e| panic!("{e}")).is_empty());
    }

    #[test]
    fn a_launcher_too_old_keeps_the_installed_client_or_fails_without_one() {
        let current = installed(Channel::Stable, "0.3.0");
        let required = Version::new(9, 0, 0);
        let script = Script {
            updates: Mutex::new(vec![
                UpdateOutcome::LauncherTooOld {
                    installed: None,
                    required: required.clone(),
                },
                UpdateOutcome::LauncherTooOld {
                    installed: Some(current.clone()),
                    required,
                },
            ]),
            ..Script::default()
        };
        let worker = spawn(script);
        worker.send(Command::Prepare(Channel::Stable));
        let events = events_until(&worker, is_ready_or_failed);
        assert!(
            matches!(&events[0], Event::Warning(Warning::LauncherTooOld { .. })),
            "{events:?}"
        );
        assert_eq!(events.last(), Some(&Event::Ready(current)));

        worker.send(Command::Prepare(Channel::Stable));
        let events = events_until(&worker, is_ready_or_failed);
        assert!(
            matches!(
                events.as_slice(),
                [Event::Failed(Failure::LauncherTooOld { required })] if required.major == 9
            ),
            "{events:?}"
        );
    }

    #[test]
    fn a_downgrade_waits_for_the_answer() {
        let nightly = installed(Channel::Nightly, "0.4.0-nightly.20261128");
        let stable = installed(Channel::Stable, "0.3.0");
        let offer = || UpdateOutcome::NeedsDowngrade {
            installed: nightly.clone(),
            manifest: release(Channel::Stable, "0.3.0"),
        };
        let script = Script {
            updates: Mutex::new(vec![offer(), offer()]),
            install: Mutex::new(Some(Ok(stable.clone()))),
            ..Script::default()
        };
        let worker = spawn(script);
        let is_offer = |event: &Event| matches!(event, Event::DowngradeOffered { .. });

        // Refused: the nightly stays.
        worker.send(Command::Prepare(Channel::Stable));
        let events = events_until(&worker, is_offer);
        assert_eq!(
            events.last(),
            Some(&Event::DowngradeOffered {
                installed: nightly.clone(),
                offered: stable.version.clone(),
            })
        );
        worker.send(Command::ResolveDowngrade(false));
        let events = events_until(&worker, is_ready_or_failed);
        assert_eq!(events.last(), Some(&Event::Ready(nightly)));

        // Accepted: the stable is installed.
        worker.send(Command::Prepare(Channel::Stable));
        events_until(&worker, is_offer);
        worker.send(Command::ResolveDowngrade(true));
        let events = events_until(&worker, is_ready_or_failed);
        assert_eq!(events.last(), Some(&Event::Ready(stable)));

        // A second answer has nothing left to resolve.
        worker.send(Command::ResolveDowngrade(true));
        worker.send(Command::Play);
        assert_eq!(worker.next_event(), Some(Event::Launched));
    }

    #[test]
    fn a_failed_launch_is_reported() {
        let current = installed(Channel::Stable, "0.3.0");
        let script = Script {
            updates: Mutex::new(vec![UpdateOutcome::Ready {
                installed: current,
                updated: false,
                release: release(Channel::Stable, "0.3.0"),
            }]),
            launch_fail: true,
            ..Script::default()
        };
        let worker = spawn(script);
        worker.send(Command::Prepare(Channel::Stable));
        events_until(&worker, is_ready_or_failed);
        worker.send(Command::Play);
        assert!(matches!(
            worker.next_event(),
            Some(Event::Failed(Failure::CannotLaunch(_)))
        ));
    }
}
