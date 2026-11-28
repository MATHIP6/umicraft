// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Umicraft launcher (ADR-0099).
//!
//! The launcher installs the Umicraft client, keeps it up to date from one of three
//! release channels (stable, beta, nightly), runs the first-run Mojang asset setup
//! of `umicraft-assets`, and starts the client.
//!
//! This crate is built in phases (`docs/tasks/launcher/README.md`). The current
//! modules hold the trust model, which has no I/O:
//!
//! * [`channel`]: the three channels and which versions belong to each;
//! * [`manifest`]: the per-channel release manifest and its validation;
//! * [`signature`]: the ed25519 check of a manifest against the release key;
//! * [`decision`]: whether a verified manifest is installed, skipped or refused;
//! * [`publish`]: the release side, used by the `umicraft-release` binary in CI
//!   to generate the key pair, write a manifest and sign it.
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

pub mod channel;
pub mod decision;
pub mod error;
mod hex;
pub mod manifest;
pub mod publish;
pub mod signature;

pub use error::{LauncherError, LauncherResult};
