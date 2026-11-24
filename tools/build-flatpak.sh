#!/bin/sh
# Builds Multicorder as a Flatpak bundle – one file that installs on any distribution.
#
#   tools/build-flatpak.sh                                 →  dist/multicorder.flatpak
#   flatpak install --user dist/multicorder.flatpak        install it (or open the file)
#   flatpak run com.syborgstudios.multicorder --selftest   try it
#
# Needs flatpak and flatpak-builder. The first run fetches the runtime and its SDK from Flathub
# into your own Flatpak installation (about 5 GB) and compiles for a quarter of an hour.
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
STATE="${XDG_CACHE_HOME:-$HOME/.cache}/multicorder-flatpak"
ID=com.syborgstudios.multicorder
FLATHUB=https://dl.flathub.org/repo/flathub.flatpakrepo

for tool in flatpak flatpak-builder; do
    command -v "$tool" > /dev/null 2>&1 || { echo "build-flatpak: $tool is needed" >&2; exit 1; }
done
mkdir -p "$STATE" "$ROOT/dist"
flatpak remote-add --user --if-not-exists flathub "$FLATHUB"
flatpak-builder --user --force-clean --install-deps-from=flathub \
    --state-dir="$STATE/state" --repo="$STATE/repo" "$STATE/build" "$ROOT/packaging/flatpak/$ID.yml"
flatpak build-bundle "$STATE/repo" "$ROOT/dist/multicorder.flatpak" "$ID" --runtime-repo="$FLATHUB"
echo
echo "dist/multicorder.flatpak is built. Install it with: flatpak install --user dist/multicorder.flatpak"
