#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Builds the launcher's Flatpak bundle (ADR-0101) from the committed HEAD.
#
#   crates/umicraft-launcher/linux/flatpak/build.sh <version> <output dir>
#
# Writes <output dir>/umicraft-launcher-<version>-linux-x86_64.flatpak.
# Needs flatpak and flatpak-builder; the runtime, the SDK and its Rust
# extension are installed for the user from Flathub when missing.
#
# Uncommitted changes are not built: the sources are `git archive HEAD`, with
# the crates vendored next to them, since a Flatpak build has no network.

set -euo pipefail

readonly APP_ID="io.github.MATHIP6.Umicraft"
readonly FLATHUB="https://dl.flathub.org/repo/flathub.flatpakrepo"

fail() { printf 'build.sh: %s\n' "$*" >&2; exit 1; }

[ "$#" -eq 2 ] || fail "usage: build.sh <version> <output dir>"
version="$1"
mkdir -p "$2"
out="$(cd "$2" && pwd)"
root="$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)"

crate_version="$(sed -n '/^\[package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$root/crates/umicraft-launcher/Cargo.toml")"
[ "$version" = "$crate_version" ] || fail "version $version is not the launcher's ($crate_version)"
grep -q "<release version=\"$version\"" "$root/crates/umicraft-launcher/linux/$APP_ID.metainfo.xml" \
    || fail "add <release version=\"$version\" .../> to linux/$APP_ID.metainfo.xml"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
src="$work/src"
mkdir -p "$src"
git -C "$root" archive HEAD | tar -x -C "$src"

# Vendored crates, and the cargo configuration that points the build at them.
mkdir -p "$src/.cargo"
(cd "$src" && cargo vendor --locked vendor) > "$src/.cargo/config.toml"

flatpak remote-add --user --if-not-exists flathub "$FLATHUB"
cd "$work"
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse \
    --force-clean --repo="$work/repo" "$work/build" \
    "$src/crates/umicraft-launcher/linux/flatpak/$APP_ID.yml"

# The runtime repository lets `flatpak install` fetch the runtime from
# Flathub by itself.
bundle="$out/umicraft-launcher-$version-linux-x86_64.flatpak"
flatpak build-bundle --runtime-repo="$FLATHUB" "$work/repo" "$bundle" "$APP_ID"
echo "$bundle"
