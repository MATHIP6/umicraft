// SPDX-License-Identifier: MIT OR Apache-2.0

//! The ed25519 check of a release manifest (ADR-0099).
//!
//! The release CI signs the exact manifest bytes it publishes and writes the
//! 64-byte signature as 128 hex digits in `<channel>.json.sig`. The launcher holds
//! the matching public key and refuses any manifest whose bytes do not verify,
//! before it even parses them.
//!
//! Verification uses `verify_strict`, which also rejects the weak public keys and
//! non-canonical signatures that plain RFC 8032 verification lets through.

use ed25519_dalek::{Signature, VerifyingKey};

use crate::channel::Channel;
use crate::error::{LauncherError, LauncherResult};
use crate::hex;
use crate::manifest::ReleaseManifest;

/// The public half of the release signing key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleaseKey(VerifyingKey);

impl ReleaseKey {
    /// Parses a public key written as 64 hex digits.
    ///
    /// # Errors
    ///
    /// [`LauncherError::InvalidHex`] for a malformed text and
    /// [`LauncherError::InvalidPublicKey`] when the bytes are not a curve point.
    pub fn from_hex(text: &str) -> LauncherResult<Self> {
        let bytes = hex::decode_fixed::<32>(text, "public key")?;
        VerifyingKey::from_bytes(&bytes)
            .map(Self)
            .map_err(|_| LauncherError::InvalidPublicKey)
    }

    /// Checks `signature_hex` (128 hex digits) over `message`.
    ///
    /// # Errors
    ///
    /// [`LauncherError::InvalidHex`] for a malformed signature text and
    /// [`LauncherError::BadSignature`] when it does not verify.
    pub fn verify(&self, message: &[u8], signature_hex: &str) -> LauncherResult<()> {
        let bytes = hex::decode_fixed::<64>(signature_hex, "signature")?;
        self.0
            .verify_strict(message, &Signature::from_bytes(&bytes))
            .map_err(|_| LauncherError::BadSignature)
    }

    /// Verifies a fetched manifest, then parses and validates it for `channel`.
    ///
    /// This is the only path by which remote manifest bytes become a
    /// [`ReleaseManifest`] in the launcher.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::verify`], then those of [`ReleaseManifest::parse`].
    pub fn verify_manifest(
        &self,
        bytes: &[u8],
        signature_hex: &str,
        channel: Channel,
    ) -> LauncherResult<ReleaseManifest> {
        self.verify(bytes, signature_hex)?;
        ReleaseManifest::parse(bytes, channel)
    }
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;
    use crate::manifest::tests::manifest_json;

    fn signing_key() -> SigningKey {
        SigningKey::from_bytes(&[7; 32])
    }

    fn release_key() -> ReleaseKey {
        let public = hex::encode(&signing_key().verifying_key().to_bytes());
        ReleaseKey::from_hex(&public).unwrap_or_else(|err| panic!("{err}"))
    }

    fn sign(message: &[u8]) -> String {
        hex::encode(&signing_key().sign(message).to_bytes())
    }

    #[test]
    fn accepts_a_correctly_signed_manifest() {
        let json = manifest_json("stable", "0.3.0");
        let signature = format!("{}\n", sign(json.as_bytes()));
        let manifest = release_key().verify_manifest(json.as_bytes(), &signature, Channel::Stable);
        assert!(manifest.is_ok(), "{manifest:?}");
    }

    #[test]
    fn refuses_a_manifest_changed_after_signing() {
        let json = manifest_json("stable", "0.3.0");
        let signature = sign(json.as_bytes());
        let tampered = json.replace("\"size\": 10", "\"size\": 12");
        let result =
            release_key().verify_manifest(tampered.as_bytes(), &signature, Channel::Stable);
        assert!(matches!(result, Err(LauncherError::BadSignature)));
    }

    #[test]
    fn refuses_a_signature_from_another_key() {
        let json = manifest_json("stable", "0.3.0");
        let other = SigningKey::from_bytes(&[9; 32]);
        let signature = hex::encode(&other.sign(json.as_bytes()).to_bytes());
        let result = release_key().verify(json.as_bytes(), &signature);
        assert!(matches!(result, Err(LauncherError::BadSignature)));
    }

    #[test]
    fn a_valid_signature_does_not_bypass_the_channel_check() {
        let json = manifest_json("nightly", "0.4.0-nightly.20261128");
        let signature = sign(json.as_bytes());
        let result = release_key().verify_manifest(json.as_bytes(), &signature, Channel::Stable);
        assert!(matches!(result, Err(LauncherError::WrongChannel { .. })));
    }

    #[test]
    fn refuses_malformed_keys_and_signatures() {
        assert!(matches!(
            ReleaseKey::from_hex("abcd"),
            Err(LauncherError::InvalidHex { .. })
        ));
        let result = release_key().verify(b"x", "00");
        assert!(matches!(result, Err(LauncherError::InvalidHex { .. })));
    }
}
