# ADR-0109 — Modding API 1.6: the handshake address

Status: accepted (2026-12-15)

## Context

Some server networks recognise a client by a marker appended to the server address
of the 1.8 `Handshake` packet, before any play packet is exchanged. AZ Launcher
servers look for `\0PAC` + five hex digits + `\0` (the protocol version of their
`PLSP` plugin channel) and send nothing on that channel to a client without it;
Forge used `\0FML\0` the same way. The address is the only field of the handshake
the server reads for this, and a mod cannot reach it: packet events start in the
play state, and the `--handshake-host` argument only applies to a server given on
the command line (and an argument cannot hold a NUL).

A mod implementing such a channel (`plsp-umicraft`) needs to append its marker to
every login. The owner accepted the design below (2026-12-15).

## Decision

API **1.6**, append-only as in ADR-0087. The exact types are frozen in
`docs/tasks/api-1.6/README.md`.

### Event `HANDSHAKE` (id 17)

Network thread, once per login, after the socket is open and before the
`Handshake` packet is written. Not cancellable. It carries the host and port the
client connected to and the address the `Handshake` will carry: the `--handshake-host`
value when one applies, else the host.

An **intercepting** handler may replace the address with `event_set_text`, under one
rule: the new address must **start with the address the event was built with** and
be at most 255 UTF-16 units long (the 1.8 server's limit). A mod can therefore append
a marker, and several mods can each append theirs in priority order, but none can
change the host the server sees (a proxy routes by it) or remove what another mod
appended before it. Anything else answers `INVALID_ARGUMENT` and leaves the address as
it was. An observer gets a copy, as for every event.

Server list pings do not fire the event: a ping only reads the status.

### Permission

The event changes what is written to the network, so subscribing to it needs
`network_packets`, like the packet events (`DENIED` otherwise). Server-compatible
mode therefore holds such a mod off, and the event then carries the client's own
address.

## Consequences

- A 1.6 mod is refused by a 1.5 host; 1.0 to 1.5 mods load unchanged. A mod that
  wants to run on a 1.5 host as well subscribes to `HANDSHAKE` only when the host
  accepts it (a 1.5 host answers `INVALID_ARGUMENT` for the unknown id).
- The marker reaches every server the player joins while the mod is on. Servers that
  do not know it ignore the part after the host, as vanilla and Spigot do with the
  Forge marker; a server behind a BungeeCord IP-forwarding proxy never sees the
  client's own handshake.
- One more intercept on the network thread per login, within the usual 1 ms budget;
  nothing per packet.
