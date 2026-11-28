// SPDX-License-Identifier: MIT OR Apache-2.0

//! The release side of the update channels (ADR-0099), used by the
//! `umicraft-release` binary in CI.
//!
//! * [`SigningSecret`] generates the key pair once (by the project owner) and
//!   signs manifests in CI, where the secret comes from the
//!   `UMICRAFT_RELEASE_SIGNING_KEY` GitHub secret;
//! * [`archive_entry`] hashes a built archive;
//! * [`build_manifest`] assembles and validates the manifest of a release, with
//!   the same rules the launcher applies when it reads it back;
//! * [`manifest_bytes`] is the exact text that is published and signed.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use ed25519_dalek::{Signer, SigningKey};
use semver::Version;
use sha2::{Digest, Sha256};

use crate::channel::Channel;
use crate::error::{LauncherError, LauncherResult};
use crate::hex;
use crate::manifest::{Platform, PlatformArchive, ReleaseManifest, Sha256Digest};

/// The private release signing key.
///
/// It deliberately implements neither `Debug` nor `Display` (spec §14 rule 4):
/// the only way to see it is [`Self::to_hex`], called by `keygen` to write the
/// key file.
pub struct SigningSecret(SigningKey);

impl SigningSecret {
    /// Generates a new key from the operating system's random source.
    ///
    /// # Errors
    ///
    /// [`LauncherError::Randomness`] when the system cannot provide random bytes.
    pub fn generate() -> LauncherResult<Self> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(LauncherError::Randomness)?;
        Ok(Self(SigningKey::from_bytes(&seed)))
    }

    /// Parses a secret key written as 64 hex digits.
    ///
    /// # Errors
    ///
    /// [`LauncherError::InvalidHex`] when `text` is not 64 hex digits.
    pub fn from_hex(text: &str) -> LauncherResult<Self> {
        hex::decode_fixed::<32>(text, "signing key").map(|seed| Self(SigningKey::from_bytes(&seed)))
    }

    /// The secret key as 64 hex digits, for the key file only.
    #[must_use]
    pub fn to_hex(&self) -> String {
        hex::encode(&self.0.to_bytes())
    }

    /// The matching public key as 64 hex digits, as `ReleaseKey::from_hex` reads it.
    #[must_use]
    pub fn public_hex(&self) -> String {
        hex::encode(&self.0.verifying_key().to_bytes())
    }

    /// Signs `message` and returns the signature as 128 hex digits, the content of
    /// a `.sig` file.
    #[must_use]
    pub fn sign_hex(&self, message: &[u8]) -> String {
        hex::encode(&self.0.sign(message).to_bytes())
    }
}

/// Hashes the archive at `path` and describes it for the manifest, downloadable
/// from `url`.
///
/// # Errors
///
/// [`LauncherError::Io`] when the file cannot be read.
pub fn archive_entry(path: &Path, url: String) -> LauncherResult<PlatformArchive> {
    let io_error = |source| LauncherError::Io {
        path: path.to_owned(),
        source,
    };
    let mut file = File::open(path).map_err(io_error)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer).map_err(io_error)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok(PlatformArchive {
        url,
        sha256: Sha256Digest(hasher.finalize().into()),
        size,
    })
}

/// Everything a release provides to [`build_manifest`].
#[derive(Debug, Clone)]
pub struct ManifestInput {
    /// The client version; its form selects the channel.
    pub version: Version,
    /// The git commit of the build.
    pub commit: String,
    /// The build date, `YYYY-MM-DD`.
    pub date: String,
    /// The oldest launcher able to install the release.
    pub min_launcher: Version,
    /// HTTPS release notes page.
    pub notes_url: String,
    /// Archives keyed by [`Platform::key`].
    pub archives: BTreeMap<String, PlatformArchive>,
}

/// Builds the manifest of a release, with the channel derived from the version.
///
/// The result passes the launcher's own validation, so CI fails instead of
/// publishing a manifest every launcher would refuse.
///
/// # Errors
///
/// * [`LauncherError::NoChannel`] when the version has no channel form;
/// * [`LauncherError::UnknownPlatform`] for an archive key that is not a
///   [`Platform`];
/// * [`LauncherError::InsecureUrl`] when a URL is not HTTPS.
pub fn build_manifest(input: ManifestInput) -> LauncherResult<ReleaseManifest> {
    let channel = Channel::of(&input.version)
        .ok_or_else(|| LauncherError::NoChannel(input.version.clone()))?;
    if let Some(unknown) = input
        .archives
        .keys()
        .find(|key| Platform::from_key(key).is_none())
    {
        return Err(LauncherError::UnknownPlatform(unknown.clone()));
    }
    let manifest = ReleaseManifest {
        channel,
        version: input.version,
        commit: input.commit,
        date: input.date,
        min_launcher: input.min_launcher,
        notes_url: input.notes_url,
        platforms: input.archives,
    };
    manifest.validate(channel)?;
    Ok(manifest)
}

/// The published text of `manifest`: pretty JSON with a final newline. These are
/// the bytes that are signed, so they must be written to disk unchanged.
///
/// # Errors
///
/// [`LauncherError::MalformedManifest`] if serialisation fails, which only a
/// serde bug could cause.
pub fn manifest_bytes(manifest: &ReleaseManifest) -> LauncherResult<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(manifest)?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signature::ReleaseKey;

    fn secret() -> SigningSecret {
        SigningSecret::from_hex(&"07".repeat(32)).unwrap_or_else(|err| panic!("{err}"))
    }

    fn archive(url: &str) -> PlatformArchive {
        PlatformArchive {
            url: url.to_owned(),
            sha256: Sha256Digest([1; 32]),
            size: 3,
        }
    }

    fn input(version: &str) -> ManifestInput {
        ManifestInput {
            version: Version::parse(version).unwrap_or_else(|err| panic!("{err}")),
            commit: "1a2b3c4".to_owned(),
            date: "2026-11-28".to_owned(),
            min_launcher: Version::new(0, 1, 0),
            notes_url: "https://github.com/MATHIP6/umicraft/releases".to_owned(),
            archives: BTreeMap::from([(
                "linux-x86_64".to_owned(),
                archive("https://example.org/l.zip"),
            )]),
        }
    }

    #[test]
    fn a_signed_manifest_round_trips_through_the_launcher_check() {
        let manifest = build_manifest(input("0.4.0-beta.2")).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(manifest.channel, Channel::Beta);
        let bytes = manifest_bytes(&manifest).unwrap_or_else(|err| panic!("{err}"));
        let signature = secret().sign_hex(&bytes);

        let key =
            ReleaseKey::from_hex(&secret().public_hex()).unwrap_or_else(|err| panic!("{err}"));
        let read_back = key.verify_manifest(&bytes, &signature, Channel::Beta);
        assert_eq!(read_back.ok(), Some(manifest));
    }

    #[test]
    fn the_secret_survives_its_hex_form_and_generated_keys_differ() {
        let again =
            SigningSecret::from_hex(&secret().to_hex()).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(again.public_hex(), secret().public_hex());

        let first = SigningSecret::generate().unwrap_or_else(|err| panic!("{err}"));
        let second = SigningSecret::generate().unwrap_or_else(|err| panic!("{err}"));
        assert_ne!(first.public_hex(), second.public_hex());
    }

    #[test]
    fn refuses_a_version_of_no_channel_and_an_unknown_platform() {
        let result = build_manifest(input("0.4.0-alpha.1"));
        assert!(matches!(result, Err(LauncherError::NoChannel(_))));

        let mut with_mac = input("0.3.0");
        with_mac.archives.insert(
            "macos-aarch64".to_owned(),
            archive("https://example.org/m.zip"),
        );
        let result = build_manifest(with_mac);
        assert!(
            matches!(result, Err(LauncherError::UnknownPlatform(key)) if key == "macos-aarch64")
        );
    }

    #[test]
    fn refuses_an_http_archive_url() {
        let mut insecure = input("0.3.0");
        insecure.archives.insert(
            "windows-x86_64".to_owned(),
            archive("http://example.org/w.zip"),
        );
        assert!(matches!(
            build_manifest(insecure),
            Err(LauncherError::InsecureUrl(_))
        ));
    }

    #[test]
    fn hashes_an_archive_file() {
        let dir = std::env::temp_dir().join(format!("umicraft-launcher-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|err| panic!("{err}"));
        let path = dir.join("test.zip");
        std::fs::write(&path, b"test").unwrap_or_else(|err| panic!("{err}"));

        let entry = archive_entry(&path, "https://example.org/t.zip".to_owned());
        let _ = std::fs::remove_dir_all(&dir);
        let entry = entry.unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(entry.size, 4);
        // SHA-256("test"), from `printf test | sha256sum`.
        assert_eq!(
            entry.sha256.to_string(),
            "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
        );
    }

    #[test]
    fn a_missing_archive_is_an_io_error_naming_the_file() {
        let result = archive_entry(Path::new("/nonexistent/umicraft.zip"), String::new());
        assert!(
            matches!(result, Err(LauncherError::Io { path, .. }) if path.ends_with("umicraft.zip"))
        );
    }
}
