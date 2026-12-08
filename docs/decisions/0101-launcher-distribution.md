# ADR-0101: Launcher version and distribution

Status: accepted (2026-11-28)
Deciders: project owner
Related: ADR-0099 (launcher and channels), ADR-0100 (languages)

## Context

The launcher was built but published nowhere: the release workflows packaged
only the client. Its version was the workspace's, so every client release
would have changed it, and `min_launcher` (a release "needs launcher X or
newer") would have compared two numbers that move together. The owner chose to
keep the launcher in this repository: it shares `umicraft-assets` and the
manifest format with the client's release tooling.

## Decision

* **Own version.** `crates/umicraft-launcher/Cargo.toml` sets its version
  (`0.1.0`) instead of `version.workspace = true`. It changes only when the
  launcher does.
* **Own tags.** `launcher-vX.Y.Z` (X.Y.Z equal to that version) starts
  `launcher-release.yml`: `ci.yml`, then a dist build on Linux and Windows, then
  a release `launcher-vX.Y.Z` with versioned archives and `SHA256SUMS`.
* **Fixed download links.** The rolling release `launcher` holds the same
  archives under fixed names (`umicraft-launcher-<platform>.zip`), so the README
  and the launcher's "needs a newer launcher" message link to it once and for
  all. GitHub's `releases/latest` is not used: in a repository that also
  publishes the client, "latest" is the client's stable release.
* **Licences in every archive.** The launcher and the client embed the Inter
  font; SIL OFL 1.1 requires its licence with it. Both archives now hold
  `OFL-Inter.txt` beside `LICENSE-MIT` and `LICENSE-APACHE`, and the workflows
  fail on any other file.
* **Icon.** `assets/app-icon.svg`: the logo, white, on a rounded tile of the
  launcher's accent colour (`#7C3AED`), so that it reads on light and dark
  taskbars. It is rasterized to `app-icon.png` (256 px, the window icon) and
  `app-icon.ico` (16 to 256 px), which `build.rs` links into the Windows
  executable with `winresource` (MIT), with the version details.
* **Windows installer.** Inno Setup 6 builds
  `umicraft-launcher-X.Y.Z-windows-x86_64-setup.exe` from
  `windows/umicraft-launcher.iss`, published beside the zip archives. Per-user
  install (no administrator rights, no UAC prompt), Start menu shortcut,
  optional desktop shortcut, uninstaller, English and French. The uninstaller
  keeps the data folder, so a reinstall does not download the assets again.
* **Linux install script.** The Linux archive also holds `install.sh`, the
  menu entry and the icon. The script installs for the current user under the
  XDG directories, without root, updates in place when run again, and
  uninstalls with `--uninstall`, keeping the game data. The application id
  `io.github.MATHIP6.Umicraft` names the menu entry and the icons, and is the
  window's Wayland app id and X11 class, so the desktop shows the icon on the
  running window. It is the id Flathub would require.
* **Flatpak bundle, no repository yet.** `linux/flatpak/build.sh` builds a
  `.flatpak` bundle of the launcher (freedesktop 26.08 runtime, vendored
  crates) published with each launcher release. A bundle has no automatic
  updates; hosting an OSTree repository (GPG key, pruning, size limits of
  GitHub Pages) is not worth it while Flathub remains possible, and the owner
  chose the bundle for now.
* **Windows in CI.** `ci.yml` runs clippy and the launcher's tests on
  `windows-latest` on every push.
* **No signature for the launcher itself.** It is downloaded by hand over
  HTTPS from GitHub, like any release; `SHA256SUMS` lets a user check it. The
  ed25519 manifests remain the trust path for what the launcher installs.

## Alternatives

* Flathub: updates and discoverability, but a public submission and review;
  the owner keeps it for later.
* Our own Flatpak repository on GitHub Pages: see the decision above.
* An MSI (WiX, `cargo-wix`): what companies deploy with group policies, but
  per-user MSI installs are awkward and WiX needs more to maintain. Inno Setup
  is free for any use and builds one `.exe` from a short script.
* No installer, only the zip: the player has to choose a folder and make the
  shortcut themselves.

* A separate repository: independent versions, but `umicraft-assets` and the
  manifest format would need publishing and syncing across repositories.
* Bundling the launcher in the client's archives: it would not be the first
  thing a player downloads, and it would ride the client's version again.

## Consequences

* Releasing the launcher is: bump its version, add its `<release>` to the
  metainfo file, push `launcher-vX.Y.Z`.
* Raising `UMICRAFT_MIN_LAUNCHER` is meaningful: it names a launcher release.
* Windows builds and the installer are still unsigned: SmartScreen warns on
  first start until a code-signing certificate signs both.
