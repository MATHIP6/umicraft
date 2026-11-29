#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Installs the Umicraft launcher for the current user, from the unzipped
# release archive (ADR-0101). No root needed; run it again to update.
#
#   ./install.sh               install or update
#   ./install.sh --uninstall   remove the launcher, its menu entry and its icon
#
# Installed:
#   $XDG_DATA_HOME/umicraft-launcher/      the program and its licences
#   ~/.local/bin/umicraft-launcher         a link to it, for the terminal
#   $XDG_DATA_HOME/applications/           the menu entry
#   $XDG_DATA_HOME/icons/hicolor/          the icon
# ($XDG_DATA_HOME defaults to ~/.local/share.)
#
# Never touched: $XDG_DATA_HOME/umicraft, where the launcher keeps the game,
# the Mojang assets and the options. Delete it by hand to remove those too.

set -euo pipefail

readonly APP_ID="io.github.MATHIP6.Umicraft"
readonly BINARY="umicraft-launcher"
readonly FILES=("$BINARY" LICENSE-MIT LICENSE-APACHE OFL-Inter.txt)

data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
readonly APP_DIR="$data_home/umicraft-launcher"
readonly BIN_LINK="$HOME/.local/bin/$BINARY"
readonly DESKTOP_FILE="$data_home/applications/$APP_ID.desktop"
readonly ICONS="$data_home/icons/hicolor"
readonly ICON_PNG="$ICONS/256x256/apps/$APP_ID.png"
readonly ICON_SVG="$ICONS/scalable/apps/$APP_ID.svg"

say() { printf '%s\n' "$*"; }
fail() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }

# The menu and icon caches are optional: refresh them when the tools exist.
refresh_caches() {
    if command -v update-desktop-database > /dev/null; then
        update-desktop-database -q "$data_home/applications" || true
    fi
    if command -v gtk-update-icon-cache > /dev/null && [ -f "$ICONS/index.theme" ]; then
        gtk-update-icon-cache -q -t "$ICONS" || true
    fi
}

# A path inside a quoted Exec argument, by the desktop entry specification:
# a backslash becomes four, ", ` and $ get two before them (the string escape
# applies before the quoting one), and % is doubled (field codes).
desktop_quote() {
    printf '%s' "$1" | sed -e 's/\\/\\\\\\\\/g' -e 's/["`$]/\\\\&/g' -e 's/%/%%/g'
}

install_launcher() {
    local source_dir="$1"
    local file
    for file in "${FILES[@]}" "$APP_ID.desktop" "$APP_ID.png" "$APP_ID.svg"; do
        [ -f "$source_dir/$file" ] || fail "$file is missing next to install.sh: run it from the unzipped archive"
    done

    mkdir -p "$APP_DIR" "$(dirname "$BIN_LINK")" "$(dirname "$DESKTOP_FILE")" \
        "$(dirname "$ICON_PNG")" "$(dirname "$ICON_SVG")"
    for file in "${FILES[@]}"; do
        # Through a temporary file and a rename: a running launcher keeps its
        # old binary, and an interrupted copy leaves no half-written program.
        install -m 644 "$source_dir/$file" "$APP_DIR/.$file.new"
        mv -f "$APP_DIR/.$file.new" "$APP_DIR/$file"
    done
    chmod 755 "$APP_DIR/$BINARY"
    ln -sfn "$APP_DIR/$BINARY" "$BIN_LINK"

    # Absolute Exec: graphical sessions often lack ~/.local/bin in PATH.
    local exec_line line found=0
    exec_line="Exec=\"$(desktop_quote "$APP_DIR/$BINARY")\""
    while IFS= read -r line || [ -n "$line" ]; do
        if [ "$line" = "Exec=$BINARY" ]; then
            printf '%s\n' "$exec_line"
            found=1
        else
            printf '%s\n' "$line"
        fi
    done < "$source_dir/$APP_ID.desktop" > "$DESKTOP_FILE.new"
    [ "$found" -eq 1 ] || fail "$APP_ID.desktop has no Exec=$BINARY line"
    mv -f "$DESKTOP_FILE.new" "$DESKTOP_FILE"

    install -m 644 "$source_dir/$APP_ID.png" "$ICON_PNG"
    install -m 644 "$source_dir/$APP_ID.svg" "$ICON_SVG"
    refresh_caches

    say "Umicraft launcher installed in $APP_DIR."
    say "Start it from your applications menu (Umicraft), or run: $BINARY"
    case ":$PATH:" in
        *":$(dirname "$BIN_LINK"):"*) ;;
        *) say "Note: $(dirname "$BIN_LINK") is not in your PATH; the menu entry works anyway." ;;
    esac
}

uninstall_launcher() {
    # The link only when it points to this launcher: never another program.
    if [ -L "$BIN_LINK" ] && [ "$(readlink "$BIN_LINK")" = "$APP_DIR/$BINARY" ]; then
        rm -f "$BIN_LINK"
    fi
    rm -f "$DESKTOP_FILE" "$ICON_PNG" "$ICON_SVG"
    rm -rf "$APP_DIR"
    refresh_caches
    say "Umicraft launcher removed."
    say "Your game data is still in $data_home/umicraft; delete it by hand to remove it."
}

main() {
    [ "$(id -u)" -ne 0 ] || fail "run it as your user, not as root: it installs in your home directory"
    case "${1:-}" in
        "") install_launcher "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)" ;;
        --uninstall) uninstall_launcher ;;
        -h | --help) sed -n '4,18p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' ;;
        *) fail "unknown option $1 (use --uninstall or --help)" ;;
    esac
}

main "$@"
