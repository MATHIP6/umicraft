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

## Publishing

Workflows: `release.yml` (tags), `nightly.yml` (cron), both calling
`publish.yml`, which builds, packages, signs and publishes. `release.yml` also
runs `ci.yml` first; `ci.yml` itself runs on branch pushes and pull requests only.

| Channel | How |
|---|---|
| stable | push tag `vX.Y.Z`, X.Y.Z equal to the workspace version |
| beta | push tag `vX.Y.Z-beta.N` |
| nightly | automatic at 03:00 UTC when `main` moved and its CI run succeeded; can be started by hand (`workflow_dispatch`) |

Rules the workflows enforce:

* An archive holds exactly `umicraft-client[.exe]`, `LICENSE-MIT` and
  `LICENSE-APACHE`; anything else fails the publication (spec §3 rule 3).
* The client is built with `UMICRAFT_BUILD_VERSION` set to the full release
  version, shown in the window title and on the title screen.
* The manifest is verified against `crates/umicraft-launcher/release-key.pub`
  before it is published, so a secret that does not match the launcher's key
  fails in CI.
* After a stable tag, bump the workspace version before the next nightly:
  `0.3.0-nightly.*` would order below the released `0.3.0`. The nightly workflow
  fails until it is bumped.
* Two nightlies on the same UTC day share a version; launchers that already
  have the first one keep it until the next day.
* `min_launcher` comes from the repository variable `UMICRAFT_MIN_LAUNCHER`
  (default `0.1.0`); raise it when a release needs a newer launcher.

Nightly files carry the version in their name, are uploaded before the
manifest moves, and the previous ones are deleted only afterwards, so a launcher
never reads a manifest whose archive is gone.

### Owner setup (once)

1. `cargo run -p umicraft-launcher --bin umicraft-release -- keygen release.key crates/umicraft-launcher/release-key.pub`
2. Store the content of `release.key` as the repository secret
   `UMICRAFT_RELEASE_SIGNING_KEY`, keep an offline backup, delete the file.
3. Commit `crates/umicraft-launcher/release-key.pub`.
4. Repository settings → Pages → deploy from the `gh-pages` branch (it is
   created by the first publication).
