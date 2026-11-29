#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Tests install.sh in a throwaway home directory: install, update, uninstall.
# Run by ci.yml; locally: crates/umicraft-launcher/linux/test-install.sh
#
# The home directory has a space and a `$` in its name, to test the quoting of
# the menu entry's Exec line.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
crate="$(dirname "$here")"
root="$(dirname "$(dirname "$crate")")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

readonly APP_ID="io.github.MATHIP6.Umicraft"
stage="$work/stage"
home="$work/my \$home"
data="$home/.local/share"

fail() { printf 'test-install.sh: %s\n' "$*" >&2; exit 1; }
expect_file() { [ -f "$1" ] || fail "missing $1"; }
expect_none() { [ ! -e "$1" ] && [ ! -L "$1" ] || fail "left behind: $1"; }

# The archive's files, as launcher-release.yml stages them, with a stand-in
# program that prints its version.
stage_archive() {
    local version="$1"
    mkdir -p "$stage"
    printf '#!/bin/sh\necho %s\n' "$version" > "$stage/umicraft-launcher"
    chmod 755 "$stage/umicraft-launcher"
    cp "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$stage/"
    cp "$crate/assets/fonts/OFL.txt" "$stage/OFL-Inter.txt"
    cp "$here/install.sh" "$here/$APP_ID.desktop" "$stage/"
    cp "$crate/assets/app-icon.png" "$stage/$APP_ID.png"
    cp "$crate/assets/app-icon.svg" "$stage/$APP_ID.svg"
}

run_install() {
    env -i HOME="$home" PATH="/usr/bin:/bin" bash "$stage/install.sh" "$@"
}

stage_archive 0.1.0
run_install > /dev/null

app="$data/umicraft-launcher"
desktop="$data/applications/$APP_ID.desktop"
for file in umicraft-launcher LICENSE-MIT LICENSE-APACHE OFL-Inter.txt; do
    expect_file "$app/$file"
done
expect_file "$desktop"
expect_file "$data/icons/hicolor/256x256/apps/$APP_ID.png"
expect_file "$data/icons/hicolor/scalable/apps/$APP_ID.svg"
[ "$("$home/.local/bin/umicraft-launcher")" = 0.1.0 ] || fail "the link does not run the launcher"

# The Exec line, quoted by the specification: `$` takes two backslashes.
grep -qxF "Exec=\"$work/my \\\\\$home/.local/share/umicraft-launcher/umicraft-launcher\"" "$desktop" \
    || fail "unexpected Exec line: $(grep '^Exec=' "$desktop")"
if command -v desktop-file-validate > /dev/null; then
    desktop-file-validate "$desktop"
fi

# Running it again updates in place.
stage_archive 0.2.0
run_install > /dev/null
[ "$("$app/umicraft-launcher")" = 0.2.0 ] || fail "the update did not replace the program"

# The game data survives the uninstall.
mkdir -p "$data/umicraft" && touch "$data/umicraft/options.toml"
run_install --uninstall > /dev/null
expect_none "$app"
expect_none "$desktop"
expect_none "$home/.local/bin/umicraft-launcher"
expect_none "$data/icons/hicolor/256x256/apps/$APP_ID.png"
expect_none "$data/icons/hicolor/scalable/apps/$APP_ID.svg"
expect_file "$data/umicraft/options.toml"

# An archive with a file missing is refused before anything is written.
rm -rf "$home" "$stage"
stage_archive 0.1.0
rm "$stage/OFL-Inter.txt"
if run_install > /dev/null 2>&1; then
    fail "installed from an incomplete archive"
fi
expect_none "$app"

echo "install.sh: ok"
