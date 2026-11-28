// SPDX-License-Identifier: MIT OR Apache-2.0

//! The build version shown to the player (ADR-0099).
//!
//! The release workflows build with `UMICRAFT_BUILD_VERSION` set to the full
//! release version (`0.4.0-beta.1`, `0.4.0-nightly.20261128+g1a2b3c4`), which the
//! crate version cannot carry for every channel. A local build shows the crate
//! version.

use std::sync::OnceLock;

/// The version of this build.
pub(crate) const BUILD_VERSION: &str = match option_env!("UMICRAFT_BUILD_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// `Umicraft <version>`: the window title and the title screen's version line.
pub(crate) fn version_line() -> &'static str {
    static LINE: OnceLock<String> = OnceLock::new();
    LINE.get_or_init(|| format!("Umicraft {BUILD_VERSION}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regression: the window title used to be the stale milestone label
    /// "Umicraft M3".
    #[test]
    fn the_version_line_is_the_product_name_and_the_build_version() {
        assert_eq!(version_line(), format!("Umicraft {BUILD_VERSION}"));
        assert!(!version_line().contains("M3"));
        if option_env!("UMICRAFT_BUILD_VERSION").is_none() {
            assert_eq!(BUILD_VERSION, env!("CARGO_PKG_VERSION"));
        }
    }
}
