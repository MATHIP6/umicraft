# ADR-0099: A separate launcher with signed update channels

Status: accepted (2026-11-28)
Deciders: project owner
Related: spec §3 rules 3 and 4, AST-1/2/3, §9; ADR-0014 (first-run setup)

## Context

Players must today build or download `umicraft-client` by hand and run
`--setup-assets` or let the client fetch the Mojang assets on first start. The
owner wants a launcher that installs the client, keeps it up to date without
asking, and lets testers run unfinished builds because the client is not done.

The Mojang side already exists: `umicraft_assets::setup::run_setup` downloads
the version manifest, the 1.8.8 version JSON, the client jar, the asset index and
the objects from Mojang's endpoints with SHA-1 checks and resume, and
`find_existing_jar` reuses a `.minecraft` install when one is there. No
`.minecraft` is required. What is missing is the distribution of Umicraft
itself: there is no release workflow and no update path.

## Decision

**Crate.** A new workspace crate `umicraft-launcher` builds the binary
`umicraft-launcher`. It depends on `umicraft-assets` for the Mojang setup and
on nothing of the game stack (render, game, world).

**Interface.** A minimal window in `egui` through `eframe`: channel selector,
installed and available versions, one progress bar for both the client update
and the asset setup, a Play button and a release-notes link. A nightly channel
shows a warning. Accounts stay in the client. The network work runs on a tokio
runtime in a worker thread and reports to the window through a
`crossbeam-channel`. `egui` is chosen over `umicraft-ui` because the launcher
must stay a crate apart from the render stack, and `umicraft-ui` has no renderer
outside `umicraft-render`, which pulls `game`, `world` and `mesh`.

**Channels.** Three channels, alpha being merged into nightly:

| Channel | Source | Version |
|---|---|---|
| stable | tag `vX.Y.Z`, a normal GitHub release | `0.3.0` |
| beta | tag `vX.Y.Z-beta.N`, a GitHub pre-release | `0.4.0-beta.1` |
| nightly | CI cron on `main`, only when `main` moved and CI is green; one rolling release `nightly` whose files are replaced | `0.4.0-nightly.YYYYMMDD+g<sha>` |

**Hosting.** Binaries are GitHub release assets (the repository is public).
Each channel has one manifest at a fixed URL on GitHub Pages,
`https://mathip6.github.io/umicraft/channels/<channel>.json`, plus a detached
`.sig`. Pages rather than the GitHub API: the URL never changes and there is no
60 requests per hour limit for anonymous clients.

**Manifest.** `channel`, `version` (semver), `commit`, `date`, `min_launcher`,
`notes_url`, and per platform (`linux-x86_64`, `windows-x86_64`) the archive
`url`, `sha256` and `size`. The archive is a zip on both platforms.

**Signature.** The manifest bytes are signed with ed25519. The private key is
the GitHub secret `UMICRAFT_RELEASE_SIGNING_KEY`; the public key is a constant
in the launcher. The launcher rejects a manifest whose signature fails, whose
`channel` is not the one it asked for (a nightly cannot pose as a stable), or
whose archive hash or size differs. A second binary of the crate,
`umicraft-release`, generates the key pair, writes and signs the manifest in
CI, so no external signing tool is needed.

**Updates.** Automatic: on every start the launcher reads the manifest of the
selected channel and, when its version is newer than the installed one,
downloads to a `.part` file, checks the hash, extracts to
`<data>/launcher/versions/<version>/`, then switches `current` in
`launcher.toml` with an atomic rename. The previous version is kept for
rollback; older ones are deleted. Within a channel the launcher never installs
an older version than the installed one (replay of an old signed manifest).
Moving to a channel with an older version is an explicit downgrade the user
confirms. Offline, or when the server fails, it launches the installed version.

**Shared data.** The Mojang asset cache, the accounts and the client config are
shared by every channel and version: the 1.8.8 assets are the same everywhere.

**Launch.** The launcher runs the asset setup when `find_existing_jar` finds
nothing, spawns `versions/<version>/umicraft-client`, and closes.

## Alternatives

* `umicraft-ui` with `winit` and `wgpu`: the same look as the client, but it
  needs a standalone UI renderer extracted from `umicraft-render`. Rejected by
  the owner: the launcher should be a crate apart.
* The GitHub releases API as the update source: no extra hosting, but an
  anonymous client is limited to 60 requests per hour and there is no "latest
  pre-release" endpoint for beta.
* No signature, HTTPS only: whoever controls the release or Pages content could
  push code to every player.
* Four channels (alpha and nightly apart): two channels with the same audience.

## Consequences

* Spec §3 rules 3 and 4 hold: the launcher downloads the Mojang files on the
  user's machine from Mojang's endpoints, and releases contain only Umicraft
  binaries. The CI guard against Mojang assets also scans the release archives.
* `epaint`'s `default_fonts` feature ships fonts under the OFL and the Ubuntu
  Font Licence, which `deny.toml` does not allow for crates; the launcher turns
  it off and loads the client pack's brand font (Inter SemiBold, SIL OFL 1.1),
  the asset the client already ships with its licence text.
* Owner steps before the first release: generate the key pair with
  `umicraft-release keygen`, store the private key as the secret, enable GitHub
  Pages on the `gh-pages` branch.
* The launcher does not update itself in v1: when `min_launcher` is above its
  own version it tells the user to download the new launcher. macOS is out of
  scope.
