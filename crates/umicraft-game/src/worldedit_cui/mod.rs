// SPDX-License-Identifier: MIT OR Apache-2.0

//! The WorldEdit selection a server describes on the `WECUI` plugin channel
//! (the WorldEdit CUI mod, ADR-0107): the text messages ([`protocol`]), the
//! selection they build up ([`Selection`]) and its lines ([`lines`]).
//!
//! Pure data: no network, no GPU.

pub mod lines;
pub mod protocol;
mod selection;
#[cfg(test)]
mod tests;

pub use lines::{segments, Part, Segment, MAX_SEGMENTS};
pub use protocol::{parse, CuiError, Message, Shape};
pub use selection::Selection;

/// The plugin channel of the selection messages, both ways.
pub const CHANNEL: &str = "WECUI";

/// The vanilla plugin channel that announces the channels a client listens on;
/// its payload is the channel names separated by `\0`.
pub const REGISTER_CHANNEL: &str = "REGISTER";

/// The first message of the client: its CUI protocol version, 3. A server sends
/// every selector whose own version is not above it in its native messages, and
/// 3 (the convex polyhedron) is the highest (`docs/sources.md`).
pub const HANDSHAKE: &str = "v|3";
