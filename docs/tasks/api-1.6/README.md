# API 1.6 — the handshake address

Status: **done** (2026-12-15). Design: ADR-0109. Base: API 1.5 (ADR-0098).

| # | Phase | Acceptance | State |
|---|---|---|---|
| 1.6.1 | ADR-0109 and this plan | ADR accepted | done |
| 1.6.2 | `umicraft-modapi-sys`: event 17 and `UmiHandshake`, `UMI_API_VERSION = 1.6`, header | layout tests; a 1.6 mod is refused by a 1.5 host | done |
| 1.6.3 | `umicraft-modhost`: the `Handshake` event, its `event_set_text` rule, the permission | append-only and length tests; `DENIED` without `network_packets` | done |
| 1.6.4 | Client: the event on the network thread before login, its address in the `Handshake` | the address a mod appended reaches the login | done |
| 1.6.5 | `umicraft-modapi` view (`Handshake`), docs, template on 1.6 | fmt, clippy `-D warnings`, workspace tests | done |

## Frozen interface (spec §14 rule 11)

### Version

`UMI_API_VERSION = UmiVersion { major: 1, minor: 6 }`.

### Event (`events.rs`)

`UmiEventId::HANDSHAKE = 17`, network thread, not cancellable, mutable (intercept
only); subscribing without `network_packets` answers `DENIED`.

```rust
#[repr(C)]
pub struct UmiHandshake {
    pub header: UmiEventHeader, //  0, 12 bytes
    pub port: u16,              // 12  the port the client connected to
    pub reserved: [u8; 2],      // 14
    pub host: UmiStr,           // 16  the host the client connected to
    pub address: UmiStr,        // 32  what the Handshake will carry; replaceable
}                               // size 48 (align 8)
```

### `event_set_text` on `HANDSHAKE`

Replaces `address`. `INVALID_ARGUMENT`, address unchanged, unless the new text starts
with the address the host built the event with and is at most 255 UTF-16 units.

### Rust view (`umicraft-modapi`)

`Handshake` with `host()`, `port()`, `address()` and `set_address(&str)`.
