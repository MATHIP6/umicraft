// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Umicraft launcher (ADR-0099).
//!
//! The launcher installs the Umicraft client, keeps it up to date from one of three
//! release channels (stable, beta, nightly), runs the first-run Mojang asset setup
//! of `umicraft-assets`, and starts the client.
//!
//! This crate is built in phases (`docs/tasks/launcher/README.md`).
//!
//! The trust model, without I/O:
//!
//! * [`channel`]: the three channels and which versions belong to each;
//! * [`manifest`]: the per-channel release manifest and its validation;
//! * [`signature`]: the ed25519 check of a manifest against the release key;
//! * [`decision`]: whether a verified manifest is installed, skipped or refused;
//! * [`publish`]: the release side, used by the `umicraft-release` binary in CI
//!   to generate the key pair, write a manifest and sign it.
//!
//! The update itself:
//!
//! * [`update`]: [`update::Updater`], the automatic update run at every start;
//! * [`install`]: the verified download and the atomic extraction of an archive;
//! * [`state`]: `launcher.toml`, the selected channel and the kept versions;
//! * [`dirs`]: the directory layout;
//! * [`transport`]: the network seam, with the reqwest implementation.
//!
//! Then the launch:
//!
//! * [`assets`]: the Mojang asset setup, run when anything is missing;
//! * [`launch`]: starting the installed client;
//! * [`options`]: the launcher's command line.
//!
//! And the window's side, without egui:
//!
//! * [`worker`]: the background thread that runs the update, the assets and the
//!   launch, behind the [`worker::Backend`] seam;
//! * [`view`]: what the window shows, folded from the worker's events;
//! * [`i18n`]: the window's texts in English and French.
//!
//! ```
//! use umicraft_launcher::channel::Channel;
//! use umicraft_launcher::decision::{decide, Installed, UpdateDecision};
//! # use umicraft_launcher::manifest::ReleaseManifest;
//! # let json = br#"{"channel":"stable","version":"0.3.0","commit":"1a2b3c4",
//! #   "date":"2026-11-28","min_launcher":"0.1.0","notes_url":"https://example.org/notes",
//! #   "platforms":{}}"#;
//! # let manifest = ReleaseManifest::parse(json, Channel::Stable).unwrap();
//! let launcher = semver::Version::new(0, 1, 0);
//! assert_eq!(decide(None, &manifest, &launcher), UpdateDecision::Install);
//! ```

pub mod assets;
pub mod channel;
pub mod decision;
mod digest;
pub mod dirs;
pub mod error;
mod hex;
pub mod i18n;
pub mod install;
pub mod launch;
pub mod manifest;
pub mod options;
pub mod publish;
pub mod signature;
pub mod state;
pub mod transport;
pub mod update;
pub mod view;
pub mod worker;

pub use error::{LauncherError, LauncherResult};
