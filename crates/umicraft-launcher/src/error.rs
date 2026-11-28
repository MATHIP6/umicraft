// SPDX-License-Identifier: MIT OR Apache-2.0

//! The launcher's error type.

use std::path::PathBuf;

use thiserror::Error;

use crate::channel::Channel;

/// Result alias for launcher operations.
pub type LauncherResult<T> = Result<T, LauncherError>;

/// Everything that can make the launcher refuse a release or fail an operation.
///
/// Every variant that comes from remote data (manifest, signature) means the
/// release is not trusted and must not be installed.
#[derive(Debug, Error)]
pub enum LauncherError {
    /// The manifest is not valid JSON or does not match the manifest schema.
    #[error("malformed release manifest: {0}")]
    MalformedManifest(#[from] serde_json::Error),

    /// The manifest was fetched for one channel but names another.
    #[error("manifest is for the {found} channel, expected {expected}")]
    WrongChannel {
        /// The channel the launcher asked for.
        expected: Channel,
        /// The channel written in the manifest.
        found: Channel,
    },

    /// The version does not have the pre-release form of its channel.
    #[error("version {version} does not belong to the {channel} channel")]
    VersionOutsideChannel {
        /// The channel of the manifest.
        channel: Channel,
        /// The offending version.
        version: semver::Version,
    },

    /// A URL in the manifest is not HTTPS.
    #[error("insecure URL in release manifest: {0}")]
    InsecureUrl(String),

    /// A hexadecimal field has the wrong length or a non-hex character.
    #[error("invalid hexadecimal {what}: expected {expected_len} hex digits")]
    InvalidHex {
        /// Which field failed (for example "sha256" or "signature").
        what: &'static str,
        /// The expected number of hex digits.
        expected_len: usize,
    },

    /// The release public key is not a valid ed25519 point.
    #[error("invalid release public key")]
    InvalidPublicKey,

    /// The manifest bytes do not match the detached signature.
    #[error("release manifest signature does not verify")]
    BadSignature,

    /// A release version has the pre-release form of no channel.
    #[error("version {0} belongs to no release channel")]
    NoChannel(semver::Version),

    /// A release archive names a platform the launcher does not know.
    #[error("unknown platform {0:?}")]
    UnknownPlatform(String),

    /// The operating system could not provide random bytes for a new key.
    #[error("no system randomness for key generation: {0}")]
    Randomness(getrandom::Error),

    /// The platform data directory is unknown (no `HOME`, `XDG_DATA_HOME` or
    /// `APPDATA`).
    #[error("no data directory for the launcher on this system")]
    NoDataDir,

    /// Umicraft publishes no build for the platform the launcher runs on.
    #[error("Umicraft has no build for this platform")]
    UnsupportedPlatform,

    /// The release has no archive for this platform.
    #[error("release {version} has no build for {platform}")]
    NoArchiveForPlatform {
        /// The release version.
        version: semver::Version,
        /// The platform key.
        platform: &'static str,
    },

    /// The state file could not be decoded or encoded.
    #[error("launcher state {}: {message}", path.display())]
    State {
        /// The state file.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },

    /// The HTTP request failed (connection, TLS, timeout or broken body).
    #[error("download of {url} failed: {source}")]
    Http {
        /// The requested URL.
        url: String,
        /// The transport error.
        source: reqwest::Error,
    },

    /// The server answered with a non-success status.
    #[error("{url} answered HTTP {status}")]
    HttpStatus {
        /// The requested URL.
        url: String,
        /// The status code.
        status: u16,
    },

    /// A response body is larger than allowed; the download was stopped.
    #[error("{url} is larger than {limit} bytes")]
    TooLarge {
        /// The requested URL.
        url: String,
        /// The byte limit.
        limit: u64,
    },

    /// A downloaded archive does not have the size the manifest announces.
    #[error("{url}: expected {expected} bytes, received {actual}")]
    SizeMismatch {
        /// The archive URL.
        url: String,
        /// The size in the manifest.
        expected: u64,
        /// The size received.
        actual: u64,
    },

    /// A downloaded archive does not have the SHA-256 the manifest announces.
    #[error("{url}: SHA-256 does not match the manifest")]
    HashMismatch {
        /// The archive URL.
        url: String,
    },

    /// The archive is not a readable zip.
    #[error("unreadable release archive: {0}")]
    Archive(#[from] zip::result::ZipError),

    /// An archive entry would be written outside the version directory.
    #[error("release archive entry {0:?} escapes its directory")]
    UnsafeArchivePath(String),

    /// The extracted archive has no client executable.
    #[error("release archive has no {0}")]
    MissingClientBinary(&'static str),

    /// The Mojang asset setup failed.
    #[error("asset setup failed: {0}")]
    Assets(#[from] umicraft_assets::AssetsError),

    /// The client process could not be started.
    #[error("cannot start {}: {source}", path.display())]
    Launch {
        /// The client executable.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },

    /// A file could not be read or written.
    #[error("{}: {source}", path.display())]
    Io {
        /// The file involved.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
}
