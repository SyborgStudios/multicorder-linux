#!/bin/sh
# Install a built Multicorder: binary, desktop entry, icons, metadata and licence notices.
#
#   cargo build --release
#   sudo ./tools/install.sh                  # into /usr/local
#   PREFIX="$HOME/.local" ./tools/install.sh # for the current user only, no root needed
#   DESTDIR=pkg PREFIX=/usr ./tools/install.sh   # for packaging
#   ./tools/install.sh --uninstall           # remove again (same PREFIX)
set -eu

PREFIX="${PREFIX:-/usr/local}"
DESTDIR="${DESTDIR:-}"
ID=com.syborgstudios.multicorder
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${MULTICORDER_BINARY:-$ROOT/target/release/multicorder}"
DEST="$DESTDIR$PREFIX"

# The icon cache of a folder is refreshed if it has one. A new one is not created: a cache that
# nobody keeps up to date hides icons that are installed later.
refresh() {
    [ -z "$DESTDIR" ] || return 0
    if [ -e "$DEST/share/icons/hicolor/icon-theme.cache" ] && command -v gtk-update-icon-cache > /dev/null 2>&1; then
        gtk-update-icon-cache -q -t -f "$DEST/share/icons/hicolor" 2> /dev/null || true
    fi
}

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$DEST/bin/multicorder" \
          "$DEST/share/applications/$ID.desktop" \
          "$DEST/share/metainfo/$ID.metainfo.xml"
    for size in 16 32 64 128 256 512; do
        rm -f "$DEST/share/icons/hicolor/${size}x${size}/apps/$ID.png"
    done
    rm -rf "$DEST/share/licenses/multicorder"
    refresh
    # Folders that were made for it and are empty now (others stay: rmdir only takes empty ones)
    for size in 16 32 64 128 256 512; do
        rmdir -p "$DEST/share/icons/hicolor/${size}x${size}/apps" 2> /dev/null || true
    done
    rmdir -p "$DEST/share/applications" "$DEST/share/metainfo" "$DEST/share/licenses" "$DEST/bin" 2> /dev/null || true
    echo "Removed Multicorder from $DEST"
    exit 0
fi

if [ ! -x "$BIN" ]; then
    echo "No binary at $BIN – build first: cargo build --release" >&2
    exit 1
fi

install -Dm755 "$BIN" "$DEST/bin/multicorder"
# The launcher entry names the program by its full path: the desktop's PATH is not the terminal's,
# and ~/.local/bin is often missing from it.
mkdir -p "$DEST/share/applications"
sed "s|^Exec=multicorder|Exec=$PREFIX/bin/multicorder|" "$ROOT/packaging/$ID.desktop" > "$DEST/share/applications/$ID.desktop"
chmod 644 "$DEST/share/applications/$ID.desktop"
install -Dm644 "$ROOT/packaging/$ID.metainfo.xml" "$DEST/share/metainfo/$ID.metainfo.xml"
for size in 16 32 64 128 256 512; do
    install -Dm644 "$ROOT/packaging/icons/$size.png" "$DEST/share/icons/hicolor/${size}x${size}/apps/$ID.png"
done
# The licence, and the notices of what others wrote that is built into the program
install -Dm644 "$ROOT/LICENSE" "$DEST/share/licenses/multicorder/LICENSE"
install -Dm644 "$ROOT/THIRD-PARTY.md" "$DEST/share/licenses/multicorder/THIRD-PARTY.md"
install -Dm644 "$ROOT/crates/engine/models/NOTICE.md" "$DEST/share/licenses/multicorder/models/NOTICE.md"
install -Dm644 "$ROOT/crates/engine/models/LICENSE-Apache-2.0.txt" "$DEST/share/licenses/multicorder/models/LICENSE-Apache-2.0.txt"

refresh
echo "Installed Multicorder into $DEST"
