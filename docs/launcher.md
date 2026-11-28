# Launcher

`umicraft-launcher` installs the Umicraft client, updates it automatically from a
release channel and runs the first-run Mojang asset setup before starting it.
Decision: [ADR-0099](decisions/0099-launcher-update-channels.md). Plan and phase
status: [`docs/tasks/launcher/README.md`](tasks/launcher/README.md).

## Channels

| Channel | Published from | Version form |
|---|---|---|
| stable | tag `vX.Y.Z` | `0.3.0` |
| beta | tag `vX.Y.Z-beta.N` (GitHub pre-release) | `0.4.0-beta.1` |
| nightly | nightly CI build of `main` | `0.4.0-nightly.YYYYMMDD+g<sha>` |

A version is only accepted on the channel whose form it has
(`umicraft_launcher::channel::Channel::accepts`).

## Manifest

One JSON manifest per channel at
`https://mathip6.github.io/umicraft/channels/<channel>.json`, with the ed25519
signature of its exact bytes as 128 hex digits in `<channel>.json.sig`.

| Field | Meaning |
|---|---|
| `channel` | `stable`, `beta` or `nightly`; must be the channel that was fetched |
| `version` | semver version of the client, in the channel's form |
| `commit`, `date` | build provenance, display only |
| `min_launcher` | oldest launcher that may install this release |
| `notes_url` | HTTPS release notes page |
| `platforms` | map from `linux-x86_64` / `windows-x86_64` to `{ url, sha256, size }` of the zip archive; every URL is HTTPS |

Unknown fields and platform keys are ignored, so newer manifests stay readable by
older launchers.

## Trust and update rules

1. Verify the signature over the raw bytes (`ReleaseKey::verify_manifest`), with
   `verify_strict`; nothing is parsed before.
2. Parse and validate: channel, version form, HTTPS URLs.
3. Decide (`decision::decide`), comparing by semver precedence (build metadata
   ignored):

| Situation | Decision |
|---|---|
| nothing installed | install |
| same channel, newer / equal / older | install / up to date / stale (ignored) |
| other channel, newer / older | install / downgrade after confirmation |
| install needed but launcher older than `min_launcher` | keep the installed client, ask for a new launcher |
