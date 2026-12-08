// SPDX-License-Identifier: MIT OR Apache-2.0

//! Streaming SHA-256 and size of an archive, shared by the release tool (which
//! writes them into the manifest) and the installer (which checks a download
//! against them as the bytes arrive).

use sha2::{Digest, Sha256};

use crate::manifest::Sha256Digest;

/// Accumulates the SHA-256 and the byte count of a stream.
#[derive(Debug, Default, Clone)]
pub(crate) struct ArchiveHasher {
    hasher: Sha256,
    size: u64,
}

impl ArchiveHasher {
    /// Adds `bytes` to the stream.
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        self.hasher.update(bytes);
        self.size += bytes.len() as u64;
    }

    /// The number of bytes seen so far.
    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    /// The digest and the size of the whole stream.
    pub(crate) fn finish(self) -> (Sha256Digest, u64) {
        (Sha256Digest(self.hasher.finalize().into()), self.size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunked_input_hashes_like_one_block() {
        let mut chunked = ArchiveHasher::default();
        chunked.update(b"te");
        chunked.update(b"");
        chunked.update(b"st");
        assert_eq!(chunked.size(), 4);
        let (digest, size) = chunked.finish();
        assert_eq!(size, 4);
        // SHA-256("test"), from `printf test | sha256sum`.
        assert_eq!(
            digest.to_string(),
            "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
        );
    }
}
