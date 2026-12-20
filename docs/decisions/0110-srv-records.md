# 0110. Minecraft SRV records

Status: accepted (owner request, 2026-12-20).

## Context

Many servers publish their address as a `_minecraft._tcp` SRV record (the name
players type has no A record, or the server listens on another port). Umicraft
connected to the typed name only, so these servers could not be joined or pinged.

## Decision

- `Connection::connect` looks up `_minecraft._tcp.<host>` when the port is 25565
  and the host is not an IP literal (MCP `ServerAddress.func_78860_a`). When a record
  answers, the **first** record's target and port replace the typed address for the
  socket and for `Connection::host` / `Connection::port`, which the login and status
  `Handshake` send (`GuiConnecting`, `OldServerPinger`). The target is kept as the
  record names it, trailing dot included, as vanilla sends it.
- No record, an error or 2 s without an answer keep the typed address, as vanilla's
  `getServerAddress` does on any failure. A root target (`.`, "no service") fails
  later as an unknown host, as in vanilla.
- The lookup uses `hickory-resolver` 0.26 (MIT OR Apache-2.0) with the system DNS
  configuration; 0.25 was refused because of open RustSec advisories against
  `hickory-proto` 0.25.

## Consequences

- One more dependency tree in `umicraft-net` (`cargo deny`: no new advisory, licences
  allowed; a few more duplicate-version warnings).
- The status ping now sends the SRV target in its `Handshake`, not the typed host.
- No RFC 2782 priority or weight ordering: vanilla takes the first answer.
