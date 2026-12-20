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

## Install and update

Layout, below the platform data directory (`umicraft_launcher::dirs`):

```text
<data dir>/umicraft/launcher/
  launcher.toml            selected channel, current and previous install
  downloads/<file>.part    archive being downloaded
  versions/<version>/      one extracted client per kept version
```

`Updater::update` runs at every start:

1. Fetch `<channel>.json` (at most 64 KiB) and `<channel>.json.sig` (at most
   1 KiB) over HTTPS only, verify, then decide.
2. Install: stream the archive into `downloads/*.part`, cut off as soon as it
   passes the manifest size, then check size and SHA-256; any failure deletes the
   `.part` file. Extract into `versions/<version>.extracting`, refuse entries that
   escape it (zip slip, `ZipFile::enclosed_name`), require the client executable
   (marked executable on Unix), then rename to `versions/<version>`.
3. Record it as current in `launcher.toml` (written to a temporary file and
   renamed); the old current becomes the previous one; every other version
   directory and leftover download is deleted.

| Outcome | When |
|---|---|
| `Ready` | installed and launchable, just updated or already up to date |
| `Offline` | fetch, verification or install failed, an installed version remains |
| `NeedsDowngrade` | the selected channel's release is older; `Updater::install` after confirmation |
| `LauncherTooOld` | the release needs a newer launcher; the installed client, if any, remains |
| `Unavailable` | nothing installed and nothing could be installed |

The installed tree only changes by renames, so a crash or a cut connection never
leaves a half install. When the current version's executable is missing, the
previous one is launched (`LauncherState::launchable`) and the current one is
installed again on the next successful update. An unreadable `launcher.toml` is
replaced by a fresh state.

## Assets and launch

```text
umicraft-launcher [--channel stable|beta|nightly] [--lang en|fr] [-- <client arguments>]
```

After the update, `assets::ensure_assets` checks without network access whether
the verified 1.8.8 client jar and every object of the 1.8 asset index are here,
in the Umicraft cache or in an official `.minecraft` (`umicraft_assets::setup::
objects_complete`). If anything is missing it runs the existing first-run setup
(`run_setup`, Mojang endpoints, SHA-1 checked, resumable). The client does not
download them itself, so this replaces `umicraft-client --setup-assets`. A
failed setup is a warning: the client starts on its fallbacks and the next start
retries.

On Play the client is spawned with the arguments after `--`, from the Umicraft
data directory (`LauncherDirs::client_working_dir`), and the launcher closes.
`--channel` preselects a channel and is remembered, like a choice in the window.

## Window

A fixed 600 x 380 `eframe` window (wgpu renderer, as the client) drawn to the
launcher design, `docs/tasks/launcher/design-implementation.md`: the logo and
the channel selector, the installed and available versions with a
release-notes link, a note on beta and nightly, a pile of warning and error
boxes, and a footer with the status line, a progress bar, Retry and Play. A
downgrade shows its Install and Keep choice in the pile; the channel menu
describes each channel.

The parts:

* `worker`: a thread with a tokio runtime runs one `Command` at a time
  (`Prepare(channel)`, `ResolveDowngrade(accept)`, `Play`) and reports `Event`s
  through `crossbeam-channel`; the download progress is a shared `Progress` the
  window reads each frame. The network, the asset setup and the process spawn
  are behind the `Backend` trait (`OfficialBackend` in the binary, a script in
  the tests).
* `view`: `LauncherView` folds the events into what is drawn and turns clicks
  into commands; every transition is unit-tested without a display.
* `app` (binary): `theme` holds every colour and size of the design, `assets`
  the embedded fonts and SVGs, `widgets` the hand-drawn controls, `screen` the
  layout at the design's fixed coordinates.

Fonts and images (`crates/umicraft-launcher/assets/SOURCES.md`): `epaint`'s
`default_fonts` is off, as its fonts are under licences `deny.toml` does not
allow. The window uses Inter Regular (added for the launcher) and Inter
SemiBold (the client pack's), both SIL OFL 1.1, and the owner's logo and the
design's icons as SVG, rasterized by `egui_extras` (resvg) at the screen's
scale.

Tests (`src/app/tests.rs`) drive the window off screen with `egui_kittest`:
every state is laid out (the harness fails on a missing glyph), and clicks and
keys give the right commands. `renders_every_state` draws each state with wgpu
at 100 % and 200 %; it needs a GPU and is ignored by default:

```text
UMICRAFT_LAUNCHER_SCREENS=/tmp/screens cargo test -p umicraft-launcher --bin umicraft-launcher -- --ignored
```

Departures from the design:

* Three two-line messages under the nightly note need 166 points where the
  design leaves 124. When the pile would climb over the versions, each message
  keeps one line, cut with `…`, its whole text on hover.
* egui has no OpenType features, so digits are not tabular; the progress
  counter is right-aligned instead, as the design suggests.
* Truncated texts are not written to a log: the launcher has none.

Languages: English and French (`i18n`). The language is chosen at start:
`--lang`, else the game's language in the client's `options.toml`
(`[language] code`), so that the launcher and the game agree, else the system
locale (`sys-locale`), else English. Fixed texts are a `Text` enum and the
others methods of `Language`, so a missing translation does not compile. The
worker sends typed `Warning` and `Failure` values, which the window words in
its language; the technical reason inside them (a network or file error) stays
in English. French uses a no-break space before `:` and `;`, a decimal comma
and `Mo`.

A release build on Windows opens no console. The window's icon is
`assets/app-icon.png`; on Windows, `build.rs` also links `assets/app-icon.ico`
and the version details into `umicraft-launcher.exe`, where Explorer, the Start
menu and shortcuts read them. The application id `io.github.MATHIP6.Umicraft`
is the Wayland app id, the X11 WM_CLASS, the name of
`linux/io.github.MATHIP6.Umicraft.desktop` and of the installed icons, and the
Flatpak id: the desktop finds the icon of a running window by it.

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

* An archive holds exactly `umicraft-client[.exe]`, `LICENSE-MIT`,
  `LICENSE-APACHE` and `OFL-Inter.txt` (the licence of the Inter font the
  client embeds); anything else fails the publication (spec §3 rule 3).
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

### Launcher releases (ADR-0101)

The launcher has its own version (`crates/umicraft-launcher/Cargo.toml`), apart
from the workspace's. To release it, bump that version, add a
`<release version="X.Y.Z" date="…"/>` to
`crates/umicraft-launcher/linux/io.github.MATHIP6.Umicraft.metainfo.xml` (the
Flatpak build fails without it), then push the tag `launcher-vX.Y.Z`. `launcher-release.yml` runs `ci.yml`, builds the launcher on
Linux and Windows, and publishes:

* the release `launcher-vX.Y.Z`, with `umicraft-launcher-X.Y.Z-<platform>.zip`,
  the Windows installer `umicraft-launcher-X.Y.Z-windows-x86_64-setup.exe`, the
  Flatpak bundle `umicraft-launcher-X.Y.Z-linux-x86_64.flatpak` and
  `SHA256SUMS`;
* the rolling release `launcher` (its tag is moved to the commit), with the
  same files under fixed names, so these links always serve the latest
  launcher:
  `https://github.com/MATHIP6/umicraft/releases/download/launcher/umicraft-launcher-windows-x86_64-setup.exe`,
  `…/umicraft-launcher-linux-x86_64.zip` and `…/umicraft-launcher-windows-x86_64.zip`.

The Windows installer is built with Inno Setup 6 (installed on the runner with
Chocolatey) from `crates/umicraft-launcher/windows/umicraft-launcher.iss`. It
installs for the current user, without administrator rights, into
`%LOCALAPPDATA%\Programs\Umicraft launcher`, adds a Start menu shortcut, an
optional desktop shortcut and an uninstaller, and speaks English or French.
Installing a newer version over an older one upgrades it (same `AppId`; never
change it). The uninstaller leaves `%APPDATA%\umicraft` (clients, assets,
options) in place. To build it by hand on Windows:
`ISCC /DVersion=X.Y.Z /DStageDir=<folder with the zip's files> crates\umicraft-launcher\windows\umicraft-launcher.iss`.

Each archive holds exactly the binary, `LICENSE-MIT`, `LICENSE-APACHE` and
`OFL-Inter.txt`, plus, in the Linux one, `install.sh` with the menu entry
`io.github.MATHIP6.Umicraft.desktop` and its icon (PNG and SVG).

`install.sh` (`crates/umicraft-launcher/linux/`) installs for the current user,
without root: the program into `$XDG_DATA_HOME/umicraft-launcher/`, a link
`~/.local/bin/umicraft-launcher`, the menu entry (its `Exec` rewritten to the
absolute path, quoted by the desktop entry specification) and the icon into
`$XDG_DATA_HOME/icons/hicolor/`. Running it again updates in place;
`--uninstall` removes all that and leaves `$XDG_DATA_HOME/umicraft`.
`ci.yml` runs shellcheck on it and `linux/test-install.sh`, which installs,
updates and uninstalls in a throwaway home directory.

The Flatpak bundle is built by `crates/umicraft-launcher/linux/flatpak/build.sh
<version> <output dir>` (also by hand, with `flatpak` and `flatpak-builder`): it
takes `git archive HEAD`, vendors the crates (`cargo vendor`, as the Flatpak
build has no network), builds the manifest `io.github.MATHIP6.Umicraft.yml` on
the freedesktop 26.08 runtime and exports a bundle whose runtime repository is
Flathub, so `flatpak install` fetches the runtime by itself. Only the launcher
is in it: the client it installs lives in `~/.var/app/io.github.MATHIP6.Umicraft/`
and runs in the same sandbox (network, Wayland/X11, GPU, PulseAudio, and
`~/.minecraft` read-only for an official installation's assets). A bundle is
not a repository: `flatpak update` does not update it, installing the newer
file does. Flathub would give updates; the manifest is ready for it, apart from
`cargo-sources.json`, which Flathub requires instead of `cargo vendor`.

On Arch Linux, `crates/umicraft-launcher/linux/arch/PKGBUILD` packages the
versioned Linux zip as `umicraft-launcher-bin` (`makepkg -si` in that folder):
the program in `/usr/bin`, the menu entry unchanged (its `Exec` finds
`/usr/bin` in `PATH`), the icons under `/usr/share/icons/hicolor/` and the
licences under `/usr/share/licenses/`. A system install is safe because the
launcher never replaces its own binary; the game stays per user in
`$XDG_DATA_HOME/umicraft`. Besides what the binary links, it depends on what
winit and wgpu open at run time (X11, Wayland, xkbcommon, Vulkan) and on
`alsa-lib` for the client. On a new launcher release, bump `pkgver`, reset
`pkgrel` and run `updpkgsums`; nothing builds it in CI. Neither release takes GitHub's "latest" badge, which stays on
the client's stable releases. The launcher's "needs a newer launcher" message
links to the `launcher` release page. `ci.yml` also runs clippy and the
launcher's tests on Windows on every push.

### Owner setup (once)

1. `cargo run -p umicraft-launcher --bin umicraft-release -- keygen release.key crates/umicraft-launcher/release-key.pub`
2. Store the content of `release.key` as the repository secret
   `UMICRAFT_RELEASE_SIGNING_KEY`, keep an offline backup, delete the file.
3. Commit `crates/umicraft-launcher/release-key.pub`.
4. Repository settings → Pages → deploy from the `gh-pages` branch (it is
   created by the first publication).
