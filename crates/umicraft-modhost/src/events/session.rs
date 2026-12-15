// SPDX-License-Identifier: MIT OR Apache-2.0

//! Connection events: `Connected` and `Disconnected` on the render thread, emitted by
//! the session control, and `Handshake` on the network thread before each login.

use umicraft_modapi_sys::{UmiEventHeader, UmiEventId, UmiHandshake};

use super::{header_for, host_event, text_event, umi_str, EventThread, HostEvent};

text_event! {
    /// The client joined a server.
    Connected(UmiConnected.address) = CONNECTED on Render
}
text_event! {
    /// The client left a server or was kicked; the reason is empty when the
    /// player left.
    Disconnected(UmiDisconnected.reason) = DISCONNECTED on Render
}

/// The longest handshake address a 1.8 server reads, in UTF-16 units.
pub const MAX_HANDSHAKE_ADDRESS_UNITS: usize = 255;

/// The client is about to write the login `Handshake` (API 1.6, ADR-0109).
///
/// An intercepting handler may append to the address; it can never change the part
/// the event was built with.
#[repr(C)]
#[derive(Debug)]
pub struct Handshake {
    pub(crate) raw: UmiHandshake,
    host: String,
    address: String,
    /// The address the event was built with: every replacement must start with it.
    original: String,
}

impl Handshake {
    /// Builds the event for a login to `host:port` whose `Handshake` would carry
    /// `address`.
    pub fn new(host: &str, port: u16, address: &str) -> Self {
        Self::with_original(host, port, address, address)
    }

    fn with_original(host: &str, port: u16, address: &str, original: &str) -> Self {
        let host = host.to_owned();
        let address = address.to_owned();
        Self {
            raw: UmiHandshake {
                header: header_for::<UmiHandshake>(UmiEventId::HANDSHAKE),
                port,
                reserved: [0; 2],
                host: umi_str(&host),
                address: umi_str(&address),
            },
            host,
            address,
            original: original.to_owned(),
        }
    }

    /// The host the client connected to.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port the client connected to.
    pub fn port(&self) -> u16 {
        self.raw.port
    }

    /// The address the `Handshake` will carry, with what handlers appended.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Replaces the address if `address` starts with the one the event was built
    /// with and fits the server's limit; returns whether it did.
    pub fn set_address(&mut self, address: &str) -> bool {
        let fits = address.encode_utf16().count() <= MAX_HANDSHAKE_ADDRESS_UNITS;
        if !fits || !address.starts_with(&self.original) {
            return false;
        }
        self.address = address.to_owned();
        self.raw.address = umi_str(&self.address);
        true
    }
}

// Not derived: a derived clone would keep pointing at the original's buffers.
impl Clone for Handshake {
    fn clone(&self) -> Self {
        Self::with_original(&self.host, self.raw.port, &self.address, &self.original)
    }
}

host_event!(Handshake, HANDSHAKE, Network, cancellable: false, mutable: true);
